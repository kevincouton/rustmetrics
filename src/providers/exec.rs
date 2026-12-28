use crate::config::CargoConfig;
use crate::providers::{sanitize_nested_coverage_env, MetricError};
use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Shared `[cargo]` + CLI `--offline`/`--frozen` options applied to cargo child processes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CargoOptions {
    pub offline: bool,
    pub frozen: bool,
    pub extra_args: Vec<String>,
}

impl CargoOptions {
    /// Effective rule: `frozen` supersedes `offline`; TOML `offline + frozen` is valid.
    pub fn from_config_and_cli(cfg: &CargoConfig, cli_offline: bool, cli_frozen: bool) -> Self {
        let frozen = cli_frozen || cfg.frozen;
        let offline = !frozen && (cli_offline || cfg.offline);
        Self {
            offline,
            frozen,
            extra_args: cfg.extra_args.clone(),
        }
    }

    /// Returns `--frozen` when frozen, else `--offline` when offline, else empty.
    pub fn network_flags(&self) -> Vec<&'static str> {
        if self.frozen {
            vec!["--frozen"]
        } else if self.offline {
            vec!["--offline"]
        } else {
            Vec::new()
        }
    }

    pub fn offline_env_active(&self) -> bool {
        self.offline || self.frozen
    }

    pub fn apply_offline_env(&self, cmd: &mut Command) {
        if self.offline_env_active() {
            cmd.env("CARGO_NET_OFFLINE", "true");
        }
    }
}

/// Insert a flag before any positional `--` separator, unless already present.
pub fn push_unique_flag(args: &mut Vec<String>, flag: &str) {
    if !args.iter().any(|a| a == flag) {
        push_before_separator(args, [flag.to_string()]);
    }
}

/// Append discrete argv items before any positional `--` separator (never shell-split).
pub fn push_extra_args(args: &mut Vec<String>, extra: &[String]) {
    if !extra.is_empty() {
        push_before_separator(args, extra.iter().cloned());
    }
}

fn push_before_separator(args: &mut Vec<String>, items: impl IntoIterator<Item = String>) {
    let pos = args.iter().position(|a| a == "--").unwrap_or(args.len());
    args.splice(pos..pos, items);
}

fn map_spawn_error(label: &str, err: std::io::Error) -> MetricError {
    if err.kind() == std::io::ErrorKind::NotFound {
        MetricError::ToolNotFound {
            tool: label.to_string(),
        }
    } else {
        MetricError::CommandFailed {
            command: label.to_string(),
            source: err,
        }
    }
}

fn configure_process_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                // SAFETY: runs after fork before exec; setsid is async-signal-safe and does not touch Rust heap state.
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
}

fn terminate_child_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        // SAFETY: kill is a libc syscall wrapper; negative pid targets the child's process group.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn spawn_reader<R: Read + Send + 'static>(mut reader: R) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = reader.read_to_end(&mut buf);
        buf
    })
}

fn wait_for_status(
    child: &mut Child,
    label: &str,
    provider: &str,
    timeout_secs: u64,
) -> Result<ExitStatus, MetricError> {
    let deadline = (timeout_secs > 0).then(|| Instant::now() + Duration::from_secs(timeout_secs));
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(source) => {
                terminate_child_tree(child);
                return Err(MetricError::CommandFailed {
                    command: label.to_string(),
                    source,
                });
            }
        }
        if let Some(end) = deadline {
            if Instant::now() >= end {
                terminate_child_tree(child);
                return Err(MetricError::Timeout {
                    provider: provider.to_string(),
                    timeout_secs,
                });
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Spawn a child (process-group leader on Unix), drain stdout/stderr concurrently on
/// background threads (avoiding pipe buffer deadlock), and enforce `timeout_secs`
/// (`0` = unlimited). Always sanitizes nested `cargo llvm-cov` wrapper env first.
pub fn run_command_with_timeout(
    cmd: &mut Command,
    label: &str,
    provider: &str,
    timeout_secs: u64,
) -> Result<std::process::Output, MetricError> {
    sanitize_nested_coverage_env(cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(cmd);

    let mut child = cmd.spawn().map_err(|e| map_spawn_error(label, e))?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_handle = stdout_pipe.map(spawn_reader);
    let stderr_handle = stderr_pipe.map(spawn_reader);

    let status_result = wait_for_status(&mut child, label, provider, timeout_secs);
    let stdout = join_reader(stdout_handle);
    let stderr = join_reader(stderr_handle);
    let status = status_result?;

    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn join_reader(handle: Option<JoinHandle<Vec<u8>>>) -> Vec<u8> {
    handle.and_then(|h| h.join().ok()).unwrap_or_default()
}

#[cfg(test)]
pub(crate) fn sanitize_with_explicit_env(cmd: &mut Command, in_cov: bool, wrapper: Option<&str>) {
    if crate::providers::needs_llvm_cov_sanitize(in_cov, wrapper) {
        for key in [
            "RUSTC_WRAPPER",
            "RUSTC_WORKSPACE_WRAPPER",
            "CARGO_LLVM_COV",
            "CARGO_LLVM_COV_TARGET_DIR",
            "LLVM_PROFILE_FILE",
        ] {
            cmd.env_remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_options_resolution_and_flags() {
        let cfg = CargoConfig {
            offline: true,
            frozen: false,
            extra_args: vec!["--locked".into()],
        };
        let opts = CargoOptions::from_config_and_cli(&cfg, false, false);
        assert_eq!(opts.network_flags(), vec!["--offline"]);
        assert!(opts.offline_env_active());

        let frozen = CargoOptions::from_config_and_cli(&cfg, true, true);
        assert!(frozen.frozen && !frozen.offline);
        assert_eq!(frozen.network_flags(), vec!["--frozen"]);

        let mut cmd = Command::new("cargo");
        frozen.apply_offline_env(&mut cmd);
        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(envs
            .iter()
            .any(|(k, v)| *k == "CARGO_NET_OFFLINE" && *v == Some(std::ffi::OsStr::new("true"))));
    }

    #[test]
    fn flags_and_extra_args_never_follow_double_dash() {
        let mut args = vec![
            "test".to_string(),
            "--".to_string(),
            "--nocapture".to_string(),
        ];
        push_unique_flag(&mut args, "--offline");
        push_extra_args(&mut args, &["--locked".to_string()]);
        assert_eq!(
            args,
            vec!["test", "--offline", "--locked", "--", "--nocapture"]
        );
        push_unique_flag(&mut args, "--offline");
        assert_eq!(args.iter().filter(|a| *a == "--offline").count(), 1);
    }

    #[cfg(unix)]
    fn write_script(dir: &std::path::Path, name: &str, body: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[cfg(unix)]
    #[test]
    fn pipe_draining_handles_multi_megabyte_stdout_and_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let script = write_script(
            dir.path(),
            "big.sh",
            "#!/bin/sh\ndd if=/dev/zero bs=3000000 count=1 2>/dev/null | tr '\\0' 'x' >&2\ndd if=/dev/zero bs=3000000 count=1 2>/dev/null | tr '\\0' 'y'\n",
        );
        let start = Instant::now();
        let out = run_command_with_timeout(&mut Command::new(&script), &script, "big-output", 30)
            .unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), 3_000_000);
        assert_eq!(out.stderr.len(), 3_000_000);
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    #[cfg(unix)]
    #[test]
    fn explicit_env_sanitize_removes_wrapper_vars_in_child() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args([
            "-c",
            "printf '%s' \"${CARGO_LLVM_COV:-unset}|${LLVM_PROFILE_FILE:-unset}\"; env",
        ])
        .env("CARGO_LLVM_COV", "1")
        .env("LLVM_PROFILE_FILE", "/tmp/should-not-leak.profraw")
        .env("KEEP_ME", "yes");
        sanitize_with_explicit_env(&mut cmd, true, None);
        let out = run_command_with_timeout(&mut cmd, "sh", "env-test", 5).unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.starts_with("unset|unset"), "{stdout}");
        assert!(stdout.contains("KEEP_ME=yes"));
        assert!(!stdout.contains("should-not-leak.profraw"));
    }
}
