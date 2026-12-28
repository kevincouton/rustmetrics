#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}

const STUB_BODY: &str = r#"#!/usr/bin/env bash
set -u
count_file="$STUB_COUNTER"
n=0
if [ -f "$count_file" ]; then n=$(cat "$count_file"); fi
n=$((n + 1))
printf '%s\n' "$n" > "$count_file"
if [ -n "${STUB_ARGS_LOG:-}" ]; then
  printf '%s\n' "$*" >> "$STUB_ARGS_LOG"
fi
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "--output" ]; then out="$a"; fi
  prev="$a"
done
rc=$(printf '%s\n' "$STUB_SEQ" | tr ',' '\n' | sed -n "${n}p")
if [ -z "$rc" ]; then
  rc=$(printf '%s\n' "$STUB_SEQ" | tr ',' '\n' | tail -n 1)
fi
if [ "$rc" = "0" ] || [ "$rc" = "1" ]; then
  if [ -n "$out" ]; then
    printf '# RUSTMETRICS RESULT: stub (rc=%s)\n' "$rc" > "$out"
  fi
else
  printf 'stub simulated failure on exit %s\n' "$rc" >&2
fi
printf 'stub stdout noise %s\n' "$n"
exit "$rc"
"#;

struct LoopCase {
    counter_file: PathBuf,
    report_file: PathBuf,
    output: Output,
}

fn run_loop(tmp: &Path, seq: &str, max_iterations: Option<&str>) -> LoopCase {
    run_loop_with_fixer(tmp, seq, max_iterations, None)
}

fn run_loop_with_fixer(
    tmp: &Path,
    seq: &str,
    max_iterations: Option<&str>,
    fixer: Option<&str>,
) -> LoopCase {
    let stub_path = tmp.join("rustmetrics-stub.sh");
    fs::write(&stub_path, STUB_BODY).unwrap();
    make_executable(&stub_path);

    let counter_file = tmp.join("counter.txt");
    let report_file = tmp.join("report.llm.md");
    let args_log = tmp.join("args.log");
    let loop_script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agent-loop.sh");

    let mut cmd = Command::new("bash");
    cmd.arg(&loop_script)
        .current_dir(tmp)
        .env("RUSTMETRICS_BIN", &stub_path)
        .env("STUB_COUNTER", &counter_file)
        .env("STUB_ARGS_LOG", &args_log)
        .env("STUB_SEQ", seq)
        .env("REPORT_FILE", &report_file)
        .env("DIFF_BASE", "origin/main")
        .env_remove("AGENT_FIX_CMD");
    if let Some(f) = fixer {
        cmd.env("AGENT_FIX_CMD", f);
    }
    if let Some(max) = max_iterations {
        cmd.env("MAX_ITERATIONS", max);
    } else {
        cmd.env_remove("MAX_ITERATIONS");
    }
    let output = cmd.output().expect("run agent-loop.sh");
    LoopCase {
        counter_file,
        report_file,
        output,
    }
}

fn attempts(case: &LoopCase) -> u32 {
    fs::read_to_string(&case.counter_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

fn status_line(case: &LoopCase) -> String {
    let stdout = String::from_utf8(case.output.stdout.clone()).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines.len(),
        1,
        "expected exactly one status line on stdout, got: {stdout:?} stderr={:?}",
        String::from_utf8_lossy(&case.output.stderr)
    );
    assert!(lines[0].starts_with("rustmetrics_loop "), "{stdout}");
    lines[0].to_string()
}

#[test]
fn agent_loop_passes_immediately_on_zero() {
    let tmp = tempfile::tempdir().unwrap();
    let case = run_loop(tmp.path(), "0,1,1", None);
    assert!(case.output.status.success(), "{:?}", case.output.stderr);
    assert_eq!(attempts(&case), 1);
    assert!(case.report_file.exists());
    let line = status_line(&case);
    assert!(
        line.contains("status=pass attempt=1 max_iterations=3 exit_code=0"),
        "{line}"
    );

    let args = fs::read_to_string(tmp.path().join("args.log")).unwrap();
    assert!(args.contains("--format agent"), "{args}");
    assert!(args.contains("--diff-base origin/main"), "{args}");
    assert!(args.contains("report.llm.md"), "{args}");
}

#[test]
fn agent_loop_retries_twice_on_exit_1_then_passes() {
    let tmp = tempfile::tempdir().unwrap();
    let case = run_loop(tmp.path(), "1,1,0", None);
    assert!(case.output.status.success());
    assert_eq!(attempts(&case), 3);
    let line = status_line(&case);
    assert!(
        line.contains("status=pass attempt=3 max_iterations=3 exit_code=0"),
        "{line}"
    );
}

#[test]
fn agent_loop_enforces_iteration_cap_without_infinite_loop() {
    let tmp = tempfile::tempdir().unwrap();
    let case = run_loop(tmp.path(), "1", None);
    assert_eq!(case.output.status.code(), Some(1));
    assert_eq!(attempts(&case), 3);
    let line = status_line(&case);
    assert!(
        line.contains("status=exhausted attempt=3 max_iterations=3 exit_code=1"),
        "{line}"
    );

    let tmp2 = tempfile::tempdir().unwrap();
    let case2 = run_loop(tmp2.path(), "1", Some("5"));
    assert_eq!(case2.output.status.code(), Some(1));
    assert_eq!(attempts(&case2), 5);
    let line2 = status_line(&case2);
    assert!(line2.contains("max_iterations=5 exit_code=1"), "{line2}");
}

#[test]
fn agent_loop_fails_fast_on_2_3_and_4() {
    for (seq, expected_rc, expected_status) in [
        ("2", 2, "status=config_error"),
        ("3", 3, "status=tool_error"),
        ("4", 4, "status=timeout"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let marker = tmp.path().join("fixer_ran.txt");
        let fixer_cmd = format!("touch '{}'", marker.display());
        let case = run_loop_with_fixer(tmp.path(), seq, Some("10"), Some(&fixer_cmd));
        assert_eq!(case.output.status.code(), Some(expected_rc));
        assert_eq!(attempts(&case), 1, "exit {seq} must not be retried");
        let line = status_line(&case);
        assert!(
            line.contains(expected_status) && line.contains(&format!("exit_code={expected_rc}")),
            "{line}"
        );
        assert!(
            !marker.exists(),
            "fail-fast on exit {seq} must never invoke AGENT_FIX_CMD"
        );
        let stderr = String::from_utf8_lossy(&case.output.stderr);
        assert!(stderr.contains("agent-loop.sh:"), "{stderr}");
    }
}

#[test]
fn agent_loop_stdout_is_pure_with_noisy_binary_and_fixer() {
    let tmp = tempfile::tempdir().unwrap();
    let fixer = r#"printf 'fixer noise 1\n'; printf 'fixer noise 2\n'"#;
    let case = run_loop_with_fixer(tmp.path(), "1,1,0", None, Some(fixer));
    assert!(case.output.status.success(), "{:?}", case.output.stderr);
    assert_eq!(attempts(&case), 3);
    let line = status_line(&case);
    assert!(
        line.contains("status=pass attempt=3 max_iterations=3 exit_code=0"),
        "{line}"
    );
    let stderr = String::from_utf8_lossy(&case.output.stderr);
    for expected in ["stub stdout noise 1", "fixer noise 1", "fixer noise 2"] {
        assert!(
            stderr.contains(expected),
            "expected {expected:?} on stderr: {stderr}"
        );
    }
}

#[test]
fn agent_loop_quotes_report_path_with_spaces_in_status() {
    let tmp = tempfile::tempdir().unwrap();
    let stub_path = tmp.path().join("rustmetrics-stub.sh");
    fs::write(&stub_path, STUB_BODY).unwrap();
    make_executable(&stub_path);
    let loop_script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agent-loop.sh");
    let report = tmp.path().join("my report=1.llm.md");
    let out = Command::new("bash")
        .arg(&loop_script)
        .current_dir(tmp.path())
        .env("RUSTMETRICS_BIN", &stub_path)
        .env("STUB_COUNTER", tmp.path().join("counter.txt"))
        .env("STUB_SEQ", "0")
        .env("REPORT_FILE", &report)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    assert!(
        !stdout.contains("my report=1"),
        "space must be shell-escaped: {stdout}"
    );
    assert!(
        stdout.contains("my\\ report"),
        "expected %q backslash-escaped space: {stdout}"
    );
}

#[test]
fn agent_loop_runs_fix_command_between_retries() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = tmp.path().join("fixed.txt");
    let stub_path = tmp.path().join("rustmetrics-stub.sh");
    fs::write(&stub_path, STUB_BODY).unwrap();
    make_executable(&stub_path);

    // Stub writes exit 1 first, then 0. Fix command records that report path was passed.
    let loop_script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agent-loop.sh");
    let out = Command::new("bash")
        .arg(&loop_script)
        .current_dir(tmp.path())
        .env("RUSTMETRICS_BIN", &stub_path)
        .env("STUB_COUNTER", tmp.path().join("counter.txt"))
        .env("STUB_SEQ", "1,0")
        .env(
            "AGENT_FIX_CMD",
            format!("echo fixed > '{}'", marker.display()),
        )
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        marker.exists(),
        "AGENT_FIX_CMD should run after first exit 1"
    );
}
