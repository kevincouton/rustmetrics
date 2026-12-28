use assert_cmd::Command;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

fn bin_in(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
    cmd.current_dir(dir);
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GITHUB_BASE_REF",
        "RUSTC_WRAPPER",
        "CARGO_LLVM_COV",
    ] {
        cmd.env_remove(key);
    }
    cmd
}

/// Self-contained tiny crate with no external deps (offline cargo runs).
fn write_tiny_crate(dir: &Path) -> PathBuf {
    let crate_dir = dir.join("tiny");
    std::fs::create_dir_all(crate_dir.join("src")).unwrap();
    std::fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = \"tiny-rm-test\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n",
    )
    .unwrap();
    std::fs::write(
        crate_dir.join("src/lib.rs"),
        "pub fn big_math(x: u64) -> u64 {\n    let a = x + 1;\n    let b = a * 2;\n    let c = b + x;\n    let d = c ^ 3;\n    let e = d.wrapping_mul(7);\n    e\n}\n\npub fn never_branch(x: bool) -> u64 {\n    if x { big_math(3) } else { 0 }\n}\n",
    )
    .unwrap();
    crate_dir
}

fn write_config(dir: &Path, body: &str) -> PathBuf {
    let p = dir.join("gate.toml");
    std::fs::write(&p, body).unwrap();
    p
}

#[test]
fn agent_exits_1_on_violations_with_pure_report_stdout_and_zero_exit_on_pass() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = write_tiny_crate(dir.path());
    let fail_cfg = write_config(
        dir.path(),
        "[thresholds]\nmax_function_lines = 3\nmin_line_coverage = 0.80\n",
    );
    let out = bin_in(dir.path())
        .arg(&crate_dir)
        .args([
            "--config",
            fail_cfg.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--format",
            "agent",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "violations must exit 1");
    let stdout = String::from_utf8(out.stdout.clone()).unwrap();
    assert!(
        stdout.starts_with("# RUSTMETRICS RESULT: FAIL (exit 1 = threshold violations only)\n"),
        "{stdout}"
    );
    assert!(stdout.contains("## Violations to fix ("));
    assert!(stdout.contains("src/lib.rs"));
    assert!(stdout.contains("## Re-verify loop"));
    assert!(stdout.contains("Never to make this pass:"));

    // Byte-identical across repeated runs and across aliases (case-insensitive).
    let run_fmt = |fmt: &str| -> (Option<i32>, Vec<u8>) {
        let o = bin_in(dir.path())
            .arg(&crate_dir)
            .args([
                "--config",
                fail_cfg.to_str().unwrap(),
                "--no-coverage",
                "--no-dead-code",
                "--format",
                fmt,
            ])
            .output()
            .unwrap();
        (o.status.code(), o.stdout)
    };
    assert_eq!(run_fmt("agent"), (Some(1), out.stdout.clone()));
    assert_eq!(run_fmt("llm").0, Some(1));
    assert_eq!(run_fmt("llm").1, out.stdout);
    assert_eq!(run_fmt("LLM").1, out.stdout);

    // Passing gate -> exit 0 with PASS report on stdout.
    let pass_cfg = write_config(
        dir.path(),
        "[thresholds]\nmax_function_lines = 100\nmin_line_coverage = 0.80\n",
    );
    bin_in(dir.path())
        .arg(&crate_dir)
        .args([
            "--config",
            pass_cfg.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--format",
            "agent",
        ])
        .assert()
        .code(0)
        .stdout(predicates::str::starts_with("# RUSTMETRICS RESULT: PASS"));
}

#[test]
fn agent_flags_defaults_overrides_output_file_and_invalid_values() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = write_tiny_crate(dir.path());
    let cfg = write_config(
        dir.path(),
        "[thresholds]\nmax_function_lines = 3\nmin_line_coverage = 0.80\n",
    );
    let run_custom = |extra: &[&str]| -> std::process::Output {
        let mut base = vec![
            crate_dir.to_str().unwrap().to_string(),
            "--config".to_string(),
            cfg.to_str().unwrap().to_string(),
            "--no-coverage".to_string(),
            "--no-dead-code".to_string(),
        ];
        base.extend(extra.iter().map(|s| (*s).to_string()));
        bin_in(dir.path()).args(base).output().unwrap()
    };

    // Custom rerun command + no remediation + alias byte identity in lib path.
    let o = run_custom(&[
        "--format",
        "agent",
        "--no-remediation",
        "--rerun-command=cargo nextest run && rustmetrics .",
    ]);
    assert_eq!(o.status.code(), Some(1));
    let text = String::from_utf8(o.stdout.clone()).unwrap();
    assert!(text.contains("2. Run: cargo nextest run && rustmetrics ."));
    assert!(!text.contains("   Fix:"));

    // --rerun-command without value auto-derives deterministic command using actual crate root.
    let o_auto = run_custom(&["--format", "agent", "--rerun-command"]);
    let auto_text = String::from_utf8(o_auto.stdout).unwrap();
    let expected_auto = format!("2. Run: rustmetrics {} --format agent", crate_dir.display());
    assert!(auto_text.contains(&expected_auto), "{auto_text}");

    // -o writes file and leaves stdout clean/empty.
    let out_file = dir.path().join("agent-out.md");
    let o_file = run_custom(&["--format", "agent", "-o", out_file.to_str().unwrap()]);
    assert_eq!(o_file.status.code(), Some(1));
    assert!(
        o_file.stdout.is_empty(),
        "-o must leave stdout empty: {:?}",
        o_file.stdout
    );
    let file_body = std::fs::read_to_string(&out_file).unwrap();
    assert!(file_body.starts_with("# RUSTMETRICS RESULT: FAIL"));

    // Invalid format still exits 2, invalid numeric flag exits 2.
    bin_in(dir.path())
        .arg(&crate_dir)
        .args([
            "--format",
            "xml",
            "--no-coverage",
            "--no-dead-code",
            "--config",
            cfg.to_str().unwrap(),
        ])
        .assert()
        .code(2);
    bin_in(dir.path())
        .arg(&crate_dir)
        .args([
            "--format",
            "agent",
            "--max-findings",
            "nope",
            "--no-coverage",
        ])
        .assert()
        .code(2);
    // Mutually exclusive remediation flags rejected by clap (exit 2).
    bin_in(dir.path())
        .args(["--with-remediation", "--no-remediation"])
        .assert()
        .code(2);
}

#[test]
fn tool_error_on_diff_exits_3_with_empty_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = write_tiny_crate(dir.path());
    bin_in(dir.path())
        .arg(&crate_dir)
        .args([
            "--format",
            "agent",
            "--no-coverage",
            "--no-dead-code",
            "--diff-base",
            "definitely-missing-ref-xyz",
        ])
        .assert()
        .code(3)
        .stdout(predicates::str::is_empty())
        .stderr(predicates::str::contains("remediation:"));
}

#[test]
fn json_default_omits_file_coverage_flags_opt_in_and_single_llvm_cov_pass() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = write_tiny_crate(dir.path());
    // Tiny unit tests so llvm-cov succeeds quickly.
    std::fs::write(
        crate_dir.join("src/lib.rs"),
        r#"pub fn half(x: u64) -> u64 {
    if x % 2 == 0 {
        x / 2
    } else {
        x + 100
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn t_even() { assert_eq!(half(4), 2); }
}
"#,
    )
    .unwrap();
    let cfg = write_config(
        dir.path(),
        "[providers.coverage]\nenabled = true\nbranch = false\n\n[thresholds]\nmin_line_coverage = 0.0\n",
    );

    // 1. Default json: summary-only behavior, no file_coverage key, exit 0.
    let base_json = bin_in(dir.path())
        .arg(&crate_dir)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        base_json.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&base_json.stderr)
    );
    let base_val: Value = serde_json::from_slice(&base_json.stdout).unwrap();
    assert!(base_val.get("file_coverage").is_none());
    assert_eq!(base_val["coverage"]["branch_rate"], Value::Null);

    // 2. --per-file-coverage: file_coverage present WITHOUT uncovered_lines.
    let per_file_only = bin_in(dir.path())
        .arg(&crate_dir)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            "--per-file-coverage",
        ])
        .output()
        .unwrap();
    assert_eq!(per_file_only.status.code(), Some(0));
    let pf_val: Value = serde_json::from_slice(&per_file_only.stdout).unwrap();
    let files = pf_val["file_coverage"].as_array().unwrap();
    assert!(!files.is_empty());
    for f in files {
        let p = f["file"].as_str().unwrap();
        assert!(
            p.starts_with("src/") && !p.starts_with('/'),
            "repo-relative posix path: {p}"
        );
        assert!(
            f.get("uncovered_lines").is_none(),
            "summary mode omits uncovered_lines: {f}"
        );
    }
    assert!(
        (pf_val["coverage"]["line_rate"].as_f64().unwrap()
            - base_val["coverage"]["line_rate"].as_f64().unwrap())
        .abs()
            < f64::EPSILON
    );
    assert_eq!(
        pf_val["coverage"]["lines_covered"],
        base_val["coverage"]["lines_covered"]
    );
    assert_eq!(
        pf_val["coverage"]["lines_total"],
        base_val["coverage"]["lines_total"]
    );

    // 3. --uncovered-lines auto-enables per-file and includes sorted unique uncovered lines.
    let uncov = bin_in(dir.path())
        .arg(&crate_dir)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            "--uncovered-lines",
        ])
        .output()
        .unwrap();
    assert_eq!(uncov.status.code(), Some(0));
    let u_val: Value = serde_json::from_slice(&uncov.stdout).unwrap();
    let u_files = u_val["file_coverage"].as_array().unwrap();
    assert!(
        u_files.iter().any(|f| f.get("uncovered_lines").is_some()),
        "expected uncovered lines: {u_files:?}"
    );
    for f in u_files {
        if let Some(arr) = f.get("uncovered_lines").and_then(Value::as_array) {
            let nums: Vec<u64> = arr.iter().map(|v| v.as_u64().unwrap()).collect();
            let mut sorted = nums.clone();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(nums, sorted, "uncovered_lines sorted unique");
        }
    }

    // 4. --file-filter only filters reported file_coverage display list, gate unchanged.
    let filtered = bin_in(dir.path())
        .arg(&crate_dir)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            "--per-file-coverage",
            "--file-filter",
            "src/nonexistent/**",
        ])
        .output()
        .unwrap();
    assert_eq!(filtered.status.code(), Some(0));
    let f_val: Value = serde_json::from_slice(&filtered.stdout).unwrap();
    assert!(
        f_val.get("file_coverage").is_none(),
        "all filtered out -> omitted empty vec"
    );
    assert_eq!(
        f_val["coverage"]["line_rate"],
        base_val["coverage"]["line_rate"]
    );
}

#[cfg(unix)]
#[test]
fn single_llvm_cov_invocation_and_sanitized_env_for_per_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = write_tiny_crate(dir.path());
    let counter = dir.path().join("count.txt");
    let env_dump = dir.path().join("env.txt");
    let wrapper = dir.path().join("fake-cargo-llvm-cov.sh");
    let script = format!(
        "#!/bin/sh\nprintf '1\\n' >> '{counter}'\nprintf 'RUSTC_WRAPPER=%s CARGO_LLVM_COV=%s' \"${{RUSTC_WRAPPER-unset}}\" \"${{CARGO_LLVM_COV-unset}}\" > '{env}'\nexec cargo llvm-cov --json\n",
        counter = counter.display(),
        env = env_dump.display()
    );
    std::fs::write(&wrapper, script).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let cfg = write_config(
        dir.path(),
        &format!(
            "[providers.coverage]\nenabled = true\nbranch = false\ncommand = '{}'\n\n[thresholds]\nmin_line_coverage = 0.0\n",
            wrapper.display()
        ),
    );
    let out = StdCommand::new(env!("CARGO_BIN_EXE_rustmetrics"))
        .arg(&crate_dir)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "agent",
            "--per-file-coverage",
            "--uncovered-lines",
        ])
        .current_dir(dir.path())
        .env("RUSTC_WRAPPER", "/root/.cargo/bin/cargo-llvm-cov")
        .env("CARGO_LLVM_COV", "1")
        .env_remove("GIT_DIR")
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let count_text = std::fs::read_to_string(&counter).unwrap();
    assert_eq!(
        count_text.lines().count(),
        1,
        "per-file must NOT run llvm-cov a second time: {count_text}"
    );
    let env_seen = std::fs::read_to_string(&env_dump).unwrap();
    assert_eq!(
        env_seen, "RUSTC_WRAPPER=unset CARGO_LLVM_COV=unset",
        "nested coverage env stripped: {env_seen}"
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with("# RUSTMETRICS RESULT:"));
    assert!(
        stdout.contains("src/lib.rs:"),
        "agent shows uncovered ranges from file_coverage: {stdout}"
    );
}
