//! Hermetic tests for `scripts/ci/install-action-binary.sh` using stubbed `curl`,
//! `cargo`, and (for macOS mode) `shasum` on PATH — no network access required.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/scripts/ci/install-action-binary.sh"
);

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

fn write_exec(path: &Path, content: &str) {
    std::fs::write(path, content).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn make_fixture_tarball(root: &Path) -> PathBuf {
    let pkg = root.join("pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    write_exec(&pkg.join("rustmetrics"), "#!/bin/sh\nexit 0\n");
    let tar_path = root.join("fixture.tar.gz");
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&tar_path)
        .arg("-C")
        .arg(&pkg)
        .arg("rustmetrics")
        .status()
        .unwrap();
    assert!(status.success(), "tar fixture creation failed");
    tar_path
}

const CURL_STUB: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$CURL_LOG"
url=""
out=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o) shift; out="$1" ;;
    http*) url="$1" ;;
  esac
  shift
done
case "$url" in
  *.tar.gz.sha256)
    if [ "${CURL_SCENARIO:-ok}" = "sha404" ]; then
      exit 22
    fi
    base="$(basename "$out")"
    sum_name="${base%.sha256}"
    if [ "${CURL_SCENARIO:-ok}" = "badsum" ]; then
      printf '%s  %s\n' "0000000000000000000000000000000000000000000000000000000000000000" "$sum_name" > "$out"
      exit 0
    fi
    if [ -n "${REAL_SHA256SUM:-}" ]; then
      hash="$("$REAL_SHA256SUM" "$STUB_TAR" | cut -d' ' -f1)"
    else
      hash="$("$REAL_SHASUM" -a 256 "$STUB_TAR" | cut -d' ' -f1)"
    fi
    printf '%s  %s\n' "$hash" "$sum_name" > "$out"
    exit 0
    ;;
  *.tar.gz)
    if [ "${CURL_SCENARIO:-ok}" = "tar404" ]; then
      exit 22
    fi
    cp "$STUB_TAR" "$out"
    exit 0
    ;;
esac
exit 22
"#;

const CARGO_STUB: &str = r#"#!/bin/sh
if [ -n "${CARGO_LOG:-}" ]; then
  printf '%s\n' "$*" >> "$CARGO_LOG"
fi
make_bin() {
  mkdir -p "$(dirname "$1")"
  printf '#!/bin/sh\nexit 0\n' > "$1"
  chmod +x "$1"
}
if [ "${1:-}" = "install" ]; then
  shift
  root=""
  while [ $# -gt 0 ]; do
    if [ "$1" = "--root" ]; then
      shift
      root="$1"
    fi
    shift
  done
  make_bin "$root/bin/rustmetrics"
elif [ "${1:-}" = "build" ]; then
  make_bin "${CARGO_TARGET_DIR:?}/release/rustmetrics"
fi
exit 0
"#;

const SHASUM_STUB: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$SHASUM_LOG"
if [ -n "${REAL_SHASUM:-}" ]; then
  exec "$REAL_SHASUM" "$@"
fi
if [ "${1:-}" = "-a" ] && [ "${2:-}" = "256" ]; then
  shift 2
fi
exec sha256sum "$@"
"#;

struct InstallEnv {
    _dir: tempfile::TempDir,
    root: PathBuf,
    stub_bin: PathBuf,
    runner_temp: PathBuf,
}

impl InstallEnv {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let stub_bin = root.join("stub-bin");
        std::fs::create_dir_all(&stub_bin).unwrap();
        write_exec(&stub_bin.join("curl"), CURL_STUB);
        write_exec(&stub_bin.join("cargo"), CARGO_STUB);
        write_exec(&stub_bin.join("shasum"), SHASUM_STUB);
        let runner_temp = root.join("runner-temp");
        std::fs::create_dir_all(&runner_temp).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        let action_dir = root.join("action-src");
        std::fs::create_dir_all(&action_dir).unwrap();
        std::fs::write(action_dir.join("Cargo.toml"), "[package]\n").unwrap();
        let tar = make_fixture_tarball(&root);
        std::fs::write(root.join("tar-path"), tar.to_str().unwrap()).unwrap();
        Self {
            _dir: dir,
            root: root.clone(),
            stub_bin,
            runner_temp,
        }
    }

    fn tar(&self) -> PathBuf {
        PathBuf::from(
            std::fs::read_to_string(self.root.join("tar-path"))
                .unwrap()
                .trim(),
        )
    }

    fn run(&self, extra_env: &[(&str, &str)]) -> Output {
        let orig_path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
        let sha256sum = find_tool("sha256sum")
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let shasum = find_tool("shasum")
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut cmd = Command::new("bash");
        cmd.arg(SCRIPT)
            .current_dir(&self.root)
            .env("PATH", format!("{}:{orig_path}", self.stub_bin.display()))
            .env("HOME", self.root.join("home"))
            .env("RUNNER_TEMP", &self.runner_temp)
            .env("GITHUB_PATH", self.root.join("github-path"))
            .env("RM_ACTION_PATH", self.root.join("action-src"))
            .env("RM_VERSION", "v0.2.1")
            .env("RM_REQUIRE_CHECKSUM", "true")
            .env("RM_COMMIT_SHA", "")
            .env("RM_INSTALL_LLVM_COV", "false")
            .env("RM_INSTALL_MACHETE", "false")
            .env("CURL_LOG", self.root.join("curl.log"))
            .env("CARGO_LOG", self.root.join("cargo.log"))
            .env("SHASUM_LOG", self.root.join("shasum.log"))
            .env("STUB_TAR", self.tar())
            .env("REAL_SHA256SUM", sha256sum)
            .env("REAL_SHASUM", shasum)
            .env_remove("GITHUB_ACTION_PATH")
            .env_remove("RUNNER_OS");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    }

    fn bin_installed(&self) -> bool {
        self.runner_temp
            .join("rustmetrics-tool/bin/rustmetrics")
            .exists()
    }

    fn cargo_log(&self) -> String {
        std::fs::read_to_string(self.root.join("cargo.log")).unwrap_or_default()
    }

    fn curl_log(&self) -> String {
        std::fs::read_to_string(self.root.join("curl.log")).unwrap_or_default()
    }
}

fn stderr_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn install_script_is_executable_and_bash_syntax_clean() {
    let mode = std::fs::metadata(SCRIPT).unwrap().permissions().mode();
    assert_ne!(mode & 0o111, 0, "install script must have executable bit");
    let out = Command::new("bash").args(["-n", SCRIPT]).output().unwrap();
    assert!(out.status.success(), "bash -n failed: {}", stderr_of(&out));
}

#[test]
fn verified_prebuilt_installs_without_cargo_fallback() {
    let env = InstallEnv::new();
    let out = env.run(&[]);
    assert!(out.status.success(), "stderr: {}", stderr_of(&out));
    assert!(env.bin_installed(), "rustmetrics binary must be installed");
    assert_eq!(env.cargo_log(), "", "no cargo fallback expected");
    assert!(stderr_of(&out).contains("sha256 checksum verified"));
}

#[test]
fn missing_checksum_fails_closed_only_when_required() {
    let env_strict = InstallEnv::new();
    let out = env_strict.run(&[("CURL_SCENARIO", "sha404"), ("RM_REQUIRE_CHECKSUM", "true")]);
    assert!(!out.status.success(), "missing checksum must abort install");
    assert!(stderr_of(&out).contains("refusing unverified binary"));
    assert!(!env_strict.bin_installed());
    assert_eq!(env_strict.cargo_log(), "", "must not fall back to cargo");

    let env_open = InstallEnv::new();
    let out2 = env_open.run(&[
        ("CURL_SCENARIO", "sha404"),
        ("RM_REQUIRE_CHECKSUM", "false"),
    ]);
    assert!(out2.status.success(), "stderr: {}", stderr_of(&out2));
    assert!(env_open.bin_installed());
    assert_eq!(env_open.cargo_log(), "");
}

#[test]
fn checksum_mismatch_aborts_without_cargo_fallback() {
    let env = InstallEnv::new();
    let out = env.run(&[("CURL_SCENARIO", "badsum")]);
    assert!(!out.status.success());
    assert!(stderr_of(&out).contains("checksum mismatch"));
    assert!(!env.bin_installed());
    assert_eq!(env.cargo_log(), "");
}

#[test]
fn macos_mode_uses_shasum_a_256_check() {
    let env = InstallEnv::new();
    let out = env.run(&[("RUNNER_OS", "macOS")]);
    assert!(out.status.success(), "stderr: {}", stderr_of(&out));
    assert!(env.bin_installed());
    let log = std::fs::read_to_string(env.root.join("shasum.log")).unwrap();
    assert!(
        log.lines().any(|l| l.starts_with("-a 256 -c ")),
        "expected shasum -a 256 -c invocation, got: {log}"
    );
}

#[test]
fn tarball_download_failure_uses_git_rev_or_tag() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let env_rev = InstallEnv::new();
    let out = env_rev.run(&[("CURL_SCENARIO", "tar404"), ("RM_COMMIT_SHA", sha)]);
    assert!(out.status.success(), "stderr: {}", stderr_of(&out));
    assert!(env_rev.bin_installed());
    let log = env_rev.cargo_log();
    assert!(log.contains("--rev"), "expected --rev in {log}");
    assert!(log.contains(sha));
    assert!(
        !log.contains("--tag"),
        "tag must not appear with --rev: {log}"
    );

    let env_tag = InstallEnv::new();
    let out_tag = env_tag.run(&[("CURL_SCENARIO", "tar404")]);
    assert!(out_tag.status.success(), "stderr: {}", stderr_of(&out_tag));
    let log_tag = env_tag.cargo_log();
    assert!(
        log_tag.contains("--tag v0.2.1"),
        "expected --tag: {log_tag}"
    );
    assert!(!log_tag.contains("--rev"));
}

#[test]
fn invalid_commit_sha_and_require_checksum_fail_before_network() {
    for bad_sha in ["abc", "0123456789abcdef0123456789abcdef012345678"] {
        let env = InstallEnv::new();
        let out = env.run(&[("RM_COMMIT_SHA", bad_sha)]);
        assert!(!out.status.success(), "bad sha {bad_sha} must fail");
        assert_eq!(env.curl_log(), "", "curl must not run for invalid input");
    }
    let env = InstallEnv::new();
    let out = env.run(&[("RM_REQUIRE_CHECKSUM", "yes")]);
    assert!(!out.status.success());
    assert_eq!(env.curl_log(), "");
}

#[test]
fn version_source_builds_with_cargo_locked_release() {
    let env = InstallEnv::new();
    let out = env.run(&[("RM_VERSION", "source")]);
    assert!(out.status.success(), "stderr: {}", stderr_of(&out));
    assert!(env.bin_installed());
    assert_eq!(env.curl_log(), "", "source build must not curl tarballs");
    let log = env.cargo_log();
    assert!(
        log.contains("build --release --locked"),
        "expected locked release build, got: {log}"
    );
}
