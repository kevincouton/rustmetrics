use crate::config::CargoConfig;
use crate::providers::{sanitize_nested_coverage_env, MetricError};
use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Bounded grace window for pipe readers to observe EOF after child exit/timeout.
const READER_DRAIN_GRACE: Duration = Duration::from_millis(500);

/// Hard ceiling on buffered pipe output per stream (belt-and-suspenders memory bound).
const MAX_BUFFERED_BYTES: usize = 64 * 1024 * 1024;

/// Singleton flags owned by rustmetrics; user `extra_args` must not duplicate them.
const RUSTMETRICS_SINGLETON_FLAGS: &[&str] = &[
    "--json",
    "--summary-only",
    "--branch",
    "--lcov",
    "--workspace",
    "--all-targets",
    "--message-format=json",
    "--offline",
    "--frozen",
];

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

/// Returns true when `args` contains an explicit cargo jobs flag (`-j`, `-jN`,
/// `-j=N`, `--jobs`, or `--jobs=N`). Used so `--jobs` from rustmetrics never
/// overrides an explicit user `-j`/`--jobs` in `command_argv` or `extra_args`.
pub fn has_explicit_jobs(args: &[String]) -> bool {
    for arg in args {
        let short_num = arg
            .strip_prefix("-j")
            .filter(|rest| !rest.is_empty())
            .map(|rest| rest.strip_prefix('=').unwrap_or(rest))
            .is_some_and(|num| !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()));
        if arg == "-j" || arg == "--jobs" || arg.starts_with("--jobs=") || short_num {
            return true;
        }
    }
    false
}

/// Set `CARGO_BUILD_JOBS` on `cmd` from `jobs` unless `jobs` is `None`, an explicit
/// `-j`/`--jobs` flag is already in the command argv, or the command builder already
/// set `CARGO_BUILD_JOBS` explicitly. Never mutates ambient process environment.
pub fn apply_jobs_env(cmd: &mut Command, jobs: Option<usize>) {
    let Some(jobs) = jobs else {
        return;
    };
    let args: Vec<String> = cmd
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if has_explicit_jobs(&args) {
        return;
    }
    let already_set = cmd
        .get_envs()
        .any(|(key, value)| key == "CARGO_BUILD_JOBS" && value.is_some());
    if !already_set {
        cmd.env("CARGO_BUILD_JOBS", jobs.to_string());
    }
}

/// Insert a flag before any positional `--` separator, unless already present before it.
pub fn push_unique_flag(args: &mut Vec<String>, flag: &str) {
    if !has_flag_before_separator(args, flag) {
        push_before_separator(args, [flag.to_string()]);
    }
}

/// Append discrete argv items before any positional `--` separator (never shell-split).
/// Rustmetrics-owned singleton flags already present before `--` are skipped; value-bearing
/// repeatable flags (`--features`, `--exclude`, etc.) are never deduplicated.
///
/// If `extra` contains a literal `"--"`, items before the first `"--"` follow the rule above,
/// while ALL items after the first `"--"` are appended verbatim at the very end of `args`
/// (no singleton dedup, no reordering). A single `--` separator is added at the boundary
/// only if `args` does not already contain one.
pub fn push_extra_args(args: &mut Vec<String>, extra: &[String]) {
    let dd_pos = extra.iter().position(|item| item == "--");
    let pre_end = dd_pos.unwrap_or(extra.len());
    for item in &extra[..pre_end] {
        let dup_singleton = RUSTMETRICS_SINGLETON_FLAGS.contains(&item.as_str())
            && has_flag_before_separator(args, item);
        if !dup_singleton {
            push_before_separator(args, [item.clone()]);
        }
    }
    if let Some(pos) = dd_pos {
        if !args.iter().any(|item| item == "--") {
            args.push("--".to_string());
        }
        args.extend(extra[pos + 1..].iter().cloned());
    }
}

fn has_flag_before_separator(args: &[String], flag: &str) -> bool {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    args[..end].iter().any(|a| a == flag)
}

#[cfg(test)]
mod extra_args_tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn extra_args_literal_double_dash_appends_runner_args_verbatim() {
        let mut args = strings(&["llvm-cov", "--json"]);
        push_extra_args(
            &mut args,
            &strings(&["--features", "foo", "--", "--nocapture", "--test-threads=1"]),
        );
        assert_eq!(
            args,
            strings(&[
                "llvm-cov",
                "--json",
                "--features",
                "foo",
                "--",
                "--nocapture",
                "--test-threads=1",
            ])
        );
    }

    #[test]
    fn extra_args_after_double_dash_bypass_singleton_dedup_and_preserve_existing_dd() {
        let mut args = strings(&["llvm-cov", "--json", "--", "--test-threads=2"]);
        push_extra_args(
            &mut args,
            &strings(&["--json", "--", "--json", "--nocapture"]),
        );
        assert_eq!(
            args,
            strings(&[
                "llvm-cov",
                "--json",
                "--",
                "--test-threads=2",
                "--json",
                "--nocapture",
            ])
        );

        let mut pre = strings(&["llvm-cov", "--json"]);
        push_extra_args(&mut pre, &strings(&["--", "--json"]));
        assert_eq!(pre, strings(&["llvm-cov", "--json", "--", "--json"]));
    }
}

fn push_before_separator(args: &mut Vec<String>, items: impl IntoIterator<Item = String>) {
    let pos = args.iter().position(|a| a == "--").unwrap_or(args.len());
    args.splice(pos..pos, items);
}

fn map_spawn_error(program: &str, label: &str, err: std::io::Error) -> MetricError {
    if err.kind() == std::io::ErrorKind::NotFound {
        MetricError::ToolNotFound {
            tool: program.to_string(),
        }
    } else {
        MetricError::CommandFailed {
            command: label.to_string(),
            source: err,
        }
    }
}

/// Retry transient `ETXTBSY` (`ExecutableFileBusy`) on script spawn: under parallel
/// test processes or CI shells another process may briefly hold an inherited write fd.
fn spawn_with_etxtbsy_retry(
    cmd: &mut Command,
    program: &str,
    label: &str,
) -> Result<std::process::Child, MetricError> {
    let mut attempt = 0u32;
    loop {
        match cmd.spawn() {
            Ok(child) => return Ok(child),
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempt < 10 => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(map_spawn_error(program, label, e)),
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

struct ReaderPipe {
    rx: Receiver<std::io::Result<()>>,
    buf: Arc<Mutex<Vec<u8>>>,
    stop_append: Arc<AtomicBool>,
}

fn spawn_reader<R: Read + Send + 'static>(mut reader: R) -> ReaderPipe {
    let (tx, rx) = mpsc::channel();
    let buf = Arc::new(Mutex::new(Vec::new()));
    let thread_buf = Arc::clone(&buf);
    let stop_append = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop_append);
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => {
                    let _ = tx.send(Ok(()));
                    return;
                }
                Ok(n) => {
                    // After grace-timeout detach, keep draining into scratch buffer so
                    // surviving pipe holders never block on backpressure, but never append.
                    if thread_stop.load(Ordering::Relaxed) {
                        continue;
                    }
                    match thread_buf.lock() {
                        Ok(mut guard) => {
                            if guard.len().saturating_add(n) <= MAX_BUFFERED_BYTES {
                                guard.extend_from_slice(&chunk[..n]);
                            }
                        }
                        Err(_) => {
                            let _ = tx.send(Err(std::io::Error::other("reader buffer poisoned")));
                            return;
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            }
        }
    });
    ReaderPipe {
        rx,
        buf,
        stop_append,
    }
}

fn wait_for_status(
    child: &mut Child,
    label: &str,
    provider: &str,
    timeout_secs: u64,
) -> Result<ExitStatus, MetricError> {
    // checked_add: huge timeout_secs (e.g. u64::MAX) means no overflow panics; None = no deadline.
    let deadline = if timeout_secs == 0 {
        None
    } else {
        Instant::now().checked_add(Duration::from_secs(timeout_secs))
    };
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
                // Group kill runs before child.wait(): child is still unreaped, so pgid
                // cannot have been recycled.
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

enum DrainOutcome {
    Completed(Result<(), std::io::Error>),
    GraceTimedOut,
}

fn drain_pipe(pipe: &ReaderPipe, timeout: Duration) -> DrainOutcome {
    match pipe.rx.recv_timeout(timeout) {
        Ok(result) => DrainOutcome::Completed(result),
        Err(RecvTimeoutError::Timeout) => DrainOutcome::GraceTimedOut,
        Err(RecvTimeoutError::Disconnected) => DrainOutcome::Completed(Err(std::io::Error::other(
            "pipe reader thread terminated without completing (panic)",
        ))),
    }
}

/// Move out the buffer only when the reader thread has finished (`Completed`).
fn take_reader_buf(pipe: &ReaderPipe) -> Vec<u8> {
    pipe.buf
        .lock()
        .map(|mut guard| std::mem::take(&mut *guard))
        .unwrap_or_default()
}

/// Copy (never move out) a buffer whose reader thread may still be running, with stop flag set.
fn detach_reader_buf(pipe: &ReaderPipe) -> Vec<u8> {
    pipe.stop_append.store(true, Ordering::Relaxed);
    pipe.buf
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

fn collect_one_reader(
    pipe: &ReaderPipe,
    deadline: Option<Instant>,
    label: &str,
    suppress_errors: bool,
) -> Result<Vec<u8>, MetricError> {
    let remaining = deadline.map_or(READER_DRAIN_GRACE, |end| {
        end.saturating_duration_since(Instant::now())
    });
    match drain_pipe(pipe, remaining) {
        DrainOutcome::Completed(Ok(())) => Ok(take_reader_buf(pipe)),
        // Grace window elapsed with a surviving pipe holder (e.g. setsid grandchild):
        // return bytes captured so far and detach the reader (it discards further reads).
        DrainOutcome::GraceTimedOut => Ok(detach_reader_buf(pipe)),
        DrainOutcome::Completed(Err(_)) if suppress_errors => Ok(detach_reader_buf(pipe)),
        DrainOutcome::Completed(Err(source)) => Err(MetricError::CommandFailed {
            command: label.to_string(),
            source,
        }),
    }
}

fn collect_readers(
    stdout: Option<&ReaderPipe>,
    stderr: Option<&ReaderPipe>,
    label: &str,
    suppress_errors: bool,
) -> Result<(Vec<u8>, Vec<u8>), MetricError> {
    let deadline = Instant::now().checked_add(READER_DRAIN_GRACE);
    let out = match stdout {
        Some(pipe) => collect_one_reader(pipe, deadline, label, suppress_errors)?,
        None => Vec::new(),
    };
    let err = match stderr {
        Some(pipe) => collect_one_reader(pipe, deadline, label, suppress_errors)?,
        None => Vec::new(),
    };
    Ok((out, err))
}

/// Spawn a child (process-group leader on Unix), drain stdout/stderr concurrently on
/// background threads (avoiding pipe buffer deadlock), and enforce `timeout_secs`
/// (`0` = unlimited). Pipe-reader collection is bounded by a short shared grace window
/// after child exit/timeout so escaped pipe holders cannot hang the caller. Always
/// sanitizes nested `cargo llvm-cov` wrapper env first.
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

    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = spawn_with_etxtbsy_retry(cmd, &program, label)?;
    let stdout_pipe = child.stdout.take().map(spawn_reader);
    let stderr_pipe = child.stderr.take().map(spawn_reader);

    let status_result = wait_for_status(&mut child, label, provider, timeout_secs);
    let suppress_errors = status_result.is_err();
    let (stdout, stderr) = collect_readers(
        stdout_pipe.as_ref(),
        stderr_pipe.as_ref(),
        label,
        suppress_errors,
    )?;
    let status = status_result?;

    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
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
    fn spawn_retries_transient_executable_file_busy() {
        let dir = tempfile::tempdir().unwrap();
        let script = write_script(dir.path(), "busy.sh", "#!/bin/sh\nexit 0\n");
        let writer = std::fs::OpenOptions::new()
            .write(true)
            .open(&script)
            .unwrap();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            drop(writer);
        });
        let out = run_command_with_timeout(&mut Command::new(&script), &script, "busy-test", 5)
            .expect("spawn should retry ETXTBSY until writer closes");
        handle.join().unwrap();
        assert!(out.status.success());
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

    #[test]
    fn extra_args_skip_duplicate_singletons_without_touching_repeatable_or_post_dd() {
        let mut args = vec![
            "llvm-cov".to_string(),
            "--json".to_string(),
            "--".to_string(),
            "--json".to_string(),
        ];
        push_extra_args(
            &mut args,
            &[
                "--json".into(),
                "--offline".into(),
                "--offline".into(),
                "--features".into(),
                "a".into(),
                "--features".into(),
                "b".into(),
            ],
        );
        let dd = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(
            &args[..dd],
            &[
                "llvm-cov",
                "--json",
                "--offline",
                "--features",
                "a",
                "--features",
                "b"
            ]
        );
        assert_eq!(args[dd..], ["--", "--json"]);
        assert_eq!(args.iter().filter(|a| *a == "--offline").count(), 1);

        let mut offline_args = vec!["check".to_string(), "--offline".to_string()];
        push_extra_args(&mut offline_args, &["--offline".into(), "--json".into()]);
        assert_eq!(offline_args, ["check", "--offline", "--json"]);
    }

    #[cfg(unix)]
    #[test]
    fn huge_timeout_u64_max_does_not_overflow_or_panic() {
        let start = Instant::now();
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "exit 0"]);
        let out = run_command_with_timeout(&mut cmd, "true", "test", u64::MAX)
            .expect("u64::MAX timeout must run /bin/sh cleanly");
        assert!(out.status.success());
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn exec_helper_session_pipe_holder() {
        // Only active when spawned as a child helper by the regression test below.
        let Ok(pid_file) = std::env::var("RM_EXEC_HELPER_PID_FILE") else {
            return;
        };
        // SAFETY: child process before any further threads spawn work; detaches from
        // the parent's session/process group so group SIGKILL cannot reach it.
        assert!(unsafe { libc::setsid() } >= 0, "setsid failed");
        std::fs::write(&pid_file, std::process::id().to_string()).unwrap();
        std::thread::sleep(Duration::from_secs(8));
        std::process::exit(0);
    }

    #[cfg(unix)]
    struct PidFileGuard {
        path: std::path::PathBuf,
        pid: Option<i32>,
    }

    #[cfg(unix)]
    impl PidFileGuard {
        fn kill_now(&mut self) {
            if let Some(pid) = self.pid.take() {
                // SAFETY: best-effort cleanup of the test-spawned pipe-holder PID.
                unsafe {
                    libc::kill(pid, libc::SIGKILL);
                }
            }
        }
    }

    #[cfg(unix)]
    impl Drop for PidFileGuard {
        fn drop(&mut self) {
            if self.pid.is_none() {
                if let Ok(text) = std::fs::read_to_string(&self.path) {
                    self.pid = text.trim().parse::<i32>().ok();
                }
            }
            self.kill_now();
        }
    }

    #[cfg(unix)]
    #[test]
    fn escaped_grandchild_pipe_holder_cannot_defeat_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("grandchild.pid");
        let exe = std::env::current_exe().unwrap();
        let script = write_script(
            dir.path(),
            "escaped-holder.sh",
            &format!(
                "#!/bin/sh\n\"{}\" exec_helper_session_pipe_holder --nocapture &\ni=0\nwhile [ ! -s \"{}\" ] && [ \"$i\" -lt 100 ]; do sleep 0.05; i=$((i + 1)); done\nsleep 30\n",
                exe.display(),
                pid_file.display()
            ),
        );

        let mut guard = PidFileGuard {
            path: pid_file.clone(),
            pid: None,
        };
        let mut cmd = Command::new(&script);
        // Helper inherits the script's stdout/stderr pipes and holds them open.
        cmd.env("RM_EXEC_HELPER_PID_FILE", &pid_file);
        let start = Instant::now();
        let err = run_command_with_timeout(&mut cmd, &script, "coverage", 1)
            .expect_err("escaped pipe holder must still time out");
        let elapsed = start.elapsed();
        eprintln!("C-1(a) timeout with setsid pipe holder returned in {elapsed:.3?}");
        assert!(
            matches!(
                err,
                MetricError::Timeout {
                    ref provider,
                    timeout_secs: 1
                } if provider == "coverage"
            ),
            "unexpected error: {err:?}"
        );
        assert!(
            elapsed < Duration::from_secs(4),
            "timeout defeated by pipe holder: took {elapsed:?}"
        );
        guard.pid = std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|s| s.trim().parse().ok());
        assert!(guard.pid.is_some(), "grandchild PID was recorded");
        guard.kill_now();
    }

    #[test]
    fn detached_reader_stops_appending_after_grace_timeout() {
        use std::sync::atomic::AtomicUsize;
        struct EndlessReader {
            reads: Arc<AtomicUsize>,
            done: Arc<AtomicBool>,
        }
        impl Read for EndlessReader {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.done.load(Ordering::Relaxed) {
                    return Ok(0);
                }
                std::thread::sleep(Duration::from_millis(1));
                let n = buf.len().min(4096);
                buf[..n].fill(b'x');
                self.reads.fetch_add(1, Ordering::Relaxed);
                Ok(n)
            }
        }

        let reads = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let pipe = spawn_reader(EndlessReader {
            reads: Arc::clone(&reads),
            done: Arc::clone(&done),
        });
        let deadline = Instant::now().checked_add(Duration::from_millis(80));
        let returned = collect_one_reader(&pipe, deadline, "test", true)
            .expect("grace timeout must return buffered bytes, not error");
        assert!(pipe.stop_append.load(Ordering::Relaxed));
        let len_at_return = pipe.buf.lock().unwrap().len();
        assert!(!returned.is_empty());
        assert_eq!(len_at_return, returned.len());
        std::thread::sleep(Duration::from_millis(300));
        let len_after_sleep = pipe.buf.lock().unwrap().len();
        assert_eq!(
            len_after_sleep, len_at_return,
            "detached reader buffer grew after return: {len_at_return} -> {len_after_sleep}"
        );
        assert!(len_after_sleep <= MAX_BUFFERED_BYTES);
        assert!(reads.load(Ordering::Relaxed) > 0);
        done.store(true, Ordering::Relaxed);
        let _ = pipe.rx.recv_timeout(Duration::from_secs(2));

        // Normal EOF completion still moves the buffer out via Completed.
        let eof_pipe = spawn_reader(std::io::Cursor::new(b"complete-output".to_vec()));
        let got = collect_one_reader(
            &eof_pipe,
            Instant::now().checked_add(Duration::from_secs(2)),
            "test",
            false,
        )
        .unwrap();
        assert_eq!(got, b"complete-output");
        assert!(eof_pipe.buf.lock().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn normal_child_exit_with_lingering_pipe_holder_returns_promptly() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("holder.pid");
        let script = write_script(
            dir.path(),
            "normal-holder.sh",
            &format!(
                "#!/bin/sh\nprintf 'ready-bytes'\nsleep 6 &\necho $! > '{}'\nexit 0\n",
                pid_file.display()
            ),
        );

        let mut guard = PidFileGuard {
            path: pid_file.clone(),
            pid: None,
        };
        let start = Instant::now();
        let out = run_command_with_timeout(&mut Command::new(&script), &script, "coverage", 5)
            .expect("normal exit with lingering pipe holder must return Ok");
        let elapsed = start.elapsed();
        eprintln!("C-1(b) normal exit with pipe holder returned in {elapsed:.3?}");
        assert!(out.status.success(), "status: {}", out.status);
        assert_eq!(out.stdout, b"ready-bytes");
        assert!(
            elapsed < Duration::from_secs(2),
            "pipe holder delayed normal return: took {elapsed:?}"
        );
        guard.pid = std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|s| s.trim().parse().ok());
        assert!(guard.pid.is_some(), "pipe-holder PID was recorded");
        guard.kill_now();
    }
}
