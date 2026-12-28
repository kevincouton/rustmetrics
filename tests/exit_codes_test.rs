use assert_cmd::Command;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

fn bin_in(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
    cmd.current_dir(dir);
    cmd.env_remove("GIT_DIR");
    cmd.env_remove("GIT_WORK_TREE");
    cmd.env_remove("GITHUB_BASE_REF");
    cmd
}

fn fixture_crate() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/minimal_crate")
}

fn write_cfg(dir: &Path, body: &str) -> PathBuf {
    let path = dir.join("rustmetrics.toml");
    std::fs::write(&path, body).unwrap();
    path
}

fn init_git_repo(dir: &Path) {
    let run_git = |args: &[&str]| {
        let out = StdCommand::new("git")
            .args(args)
            .current_dir(dir)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .expect("spawn git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run_git(&["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("lib.rs"), "pub fn x() {}\n").unwrap();
    run_git(&["add", "lib.rs"]);
    run_git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "-q",
        "-m",
        "init",
    ]);
}

#[test]
fn pass_exits_zero() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(dir.path(), "[thresholds]\n");
    bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
        ])
        .arg(fixture_crate())
        .assert()
        .code(0);
}

#[test]
fn threshold_violation_exits_1_and_prints_report() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(
        dir.path(),
        "[thresholds]\nmax_function_lines = 5\nmin_line_coverage = 0.99\n",
    );
    let assert = bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--format",
            "json",
        ])
        .arg(fixture_crate())
        .assert()
        .code(1);
    let out: serde_json::Value =
        serde_json::from_slice(&assert.get_output().stdout).expect("report must still be produced");
    assert!(!out["threshold_violations"].as_array().unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn fail_closed_unmeasured_branch_gate_exits_1_not_3() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("fake-llvm-cov");
    std::fs::write(
        &script,
        "#!/bin/sh\nprintf '%s' '{\"data\":[{\"totals\":{\"lines\":{\"count\":100,\"covered\":95,\"percent\":95.0},\"branches\":{\"count\":0,\"covered\":0,\"percent\":0.0}}}]}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cfg = write_cfg(
        dir.path(),
        &format!(
            "[providers.coverage]\nenabled = true\nbranch = true\ncommand = '{}'\n\n[thresholds]\nmin_branch_coverage = 0.5\nmax_function_lines = 1000\n",
            script.display()
        ),
    );
    let assert = bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
        ])
        .arg(fixture_crate())
        .assert()
        .code(1);
    let out: serde_json::Value = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert!(out["threshold_violations"][0]["threshold"] == "min_branch_coverage");
}

#[test]
fn invalid_toml_and_unknown_keys_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    for bad in [
        "[thresholds\nbroken",
        "[thresholds]\nmin_line_coverge = 0.9\n",
    ] {
        let cfg = write_cfg(dir.path(), bad);
        bin_in(dir.path())
            .args(["--config", cfg.to_str().unwrap()])
            .arg(fixture_crate())
            .assert()
            .code(2);
    }
}

#[test]
fn invalid_format_xml_exits_2() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(dir.path(), "[thresholds]\n");
    bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--format",
            "xml",
            "--no-coverage",
            "--no-dead-code",
        ])
        .arg(fixture_crate())
        .assert()
        .code(2)
        .stderr(predicates::str::contains("unsupported format"));
}

#[test]
fn missing_provider_binary_via_path_and_command_exits_3() {
    let dir = tempfile::tempdir().unwrap();
    let empty_bin = dir.path().join("empty-bin");
    std::fs::create_dir(&empty_bin).unwrap();

    // Binary name on PATH but PATH contains no cargo-machete.
    let cfg_path = write_cfg(
        dir.path(),
        "[providers.unused_deps]\nenabled = true\ncommand = \"cargo-machete\"\n",
    );
    bin_in(dir.path())
        .env("PATH", &empty_bin)
        .args([
            "--config",
            cfg_path.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
        ])
        .arg(fixture_crate())
        .assert()
        .code(3)
        .stderr(predicates::str::contains("remediation"));

    // Explicit nonexistent command path.
    let cfg_path2 = write_cfg(
        dir.path(),
        "[providers.unused_deps]\nenabled = true\ncommand = \"/nonexistent/cargo-machete-xyz\"\n",
    );
    bin_in(dir.path())
        .args([
            "--config",
            cfg_path2.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
        ])
        .arg(fixture_crate())
        .assert()
        .code(3);
}

#[test]
fn missing_coverage_command_and_failing_cargo_check_exit_3() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(
        dir.path(),
        "[providers.coverage]\nenabled = true\ncommand = \"/nonexistent/cargo-llvm-cov-xyz\"\n",
    );
    bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
        ])
        .arg(fixture_crate())
        .assert()
        .code(3);

    // dead_code cargo check on a non-crate directory fails with a tool error, not 1.
    let cfg2 = write_cfg(dir.path(), "[thresholds]\n");
    let not_crate = dir.path().join("not-a-crate");
    std::fs::create_dir(&not_crate).unwrap();
    bin_in(dir.path())
        .args([
            "--config",
            cfg2.to_str().unwrap(),
            "--no-coverage",
            "--no-function-size",
        ])
        .arg(&not_crate)
        .assert()
        .code(3);
}

#[test]
fn bad_diff_base_ref_exits_3() {
    let dir = tempfile::tempdir().unwrap();
    init_git_repo(dir.path());
    let cfg = write_cfg(dir.path(), "[thresholds]\n");
    bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--diff-base",
            "refs/heads/does-not-exist-98765",
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
        ])
        .arg(dir.path())
        .assert()
        .code(3)
        .stderr(predicates::str::contains("remediation"));
}

#[test]
fn config_validation_errors_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    for body in [
        "diff_base = \"origin/main\"\n[providers.coverage]\nenabled = false\n",
        "[thresholds]\nmin_line_coverage = 1.5\n",
        "[exit_codes]\nmode = \"weird\"\n",
    ] {
        let cfg = write_cfg(dir.path(), body);
        bin_in(dir.path())
            .args(["--config", cfg.to_str().unwrap(), "--check-config"])
            .assert()
            .code(2);
    }
}

#[test]
fn legacy_mode_maps_run_failures_to_1_and_cli_overrides_config() {
    let dir = tempfile::tempdir().unwrap();
    // Tool failure with [exit_codes] mode = "legacy" -> 1.
    let cfg_legacy = write_cfg(
        dir.path(),
        "[exit_codes]\nmode = \"legacy\"\n\n[providers.unused_deps]\nenabled = true\ncommand = \"/nonexistent/machete\"\n",
    );
    let common = ["--no-coverage", "--no-dead-code", "--no-function-size"];
    bin_in(dir.path())
        .args([
            "--config",
            cfg_legacy.to_str().unwrap(),
            common[0],
            common[1],
            common[2],
        ])
        .arg(fixture_crate())
        .assert()
        .code(1);

    // CLI standard overrides config legacy -> 3.
    bin_in(dir.path())
        .args([
            "--config",
            cfg_legacy.to_str().unwrap(),
            "--exit-code-mode",
            "standard",
            common[0],
            common[1],
            common[2],
        ])
        .arg(fixture_crate())
        .assert()
        .code(3);

    // CLI legacy maps config errors and bad format to 1.
    let cfg_bad = write_cfg(dir.path(), "[thresholds\nbroken");
    bin_in(dir.path())
        .args([
            "--config",
            cfg_bad.to_str().unwrap(),
            "--exit-code-mode",
            "legacy",
        ])
        .assert()
        .code(1);
    bin_in(dir.path())
        .args(["--exit-code-mode", "legacy", "--check-config", "--config"])
        .arg(&cfg_bad)
        .assert()
        .code(1);

    let cfg_ok = write_cfg(dir.path(), "[thresholds]\n");
    bin_in(dir.path())
        .args([
            "--config",
            cfg_ok.to_str().unwrap(),
            "--exit-code-mode",
            "legacy",
            "--format",
            "xml",
        ])
        .assert()
        .code(1);

    // Threshold violation in legacy mode is still 1.
    let cfg_violation = write_cfg(
        dir.path(),
        "[exit_codes]\nmode = \"legacy\"\n[thresholds]\nmax_function_lines = 5\n",
    );
    bin_in(dir.path())
        .args([
            "--config",
            cfg_violation.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
        ])
        .arg(fixture_crate())
        .assert()
        .code(1);
}

#[test]
fn check_config_default_mode_still_exits_2_on_config_error() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(dir.path(), "[thresholds]\nunknown_key = 1\n");
    bin_in(dir.path())
        .args(["--check-config", "--config"])
        .arg(&cfg)
        .assert()
        .code(2);
}

#[test]
fn file_legacy_mode_applies_to_strict_serde_and_validation_errors() {
    let dir = tempfile::tempdir().unwrap();
    let bad_tomls = [
        "[exit_codes]\nmode = \"legacy\"\n[thresholds]\nmin_line_coverge = 0.9\n",
        "[exit_codes]\nmode = \"legacy\"\n[thresholds]\nmin_line_coverage = 1.5\n",
        "[exit_codes]\nmode = \"legacy\"\n[thresholds]\nstrict_config = true\n",
        "[exit_codes]\nmode = \"legacy\"\n[providers.coverage]\nenabled = true\nbranch = false\n[thresholds]\nmin_branch_coverage = 0.5\n",
        "[exit_codes]\nmode = \"legacy\"\n[providers.coverage]\nenabled = \"not-a-bool\"\n",
    ];
    for body in bad_tomls {
        let cfg = write_cfg(dir.path(), body);
        // Normal run and --check-config both honor file legacy mode -> exit 1.
        bin_in(dir.path())
            .args(["--config", cfg.to_str().unwrap()])
            .arg(fixture_crate())
            .assert()
            .code(1);
        bin_in(dir.path())
            .args(["--check-config", "--config"])
            .arg(&cfg)
            .assert()
            .code(1);
        // CLI standard overrides file legacy -> exit 2.
        bin_in(dir.path())
            .args(["--check-config", "--exit-code-mode", "standard", "--config"])
            .arg(&cfg)
            .assert()
            .code(2);
    }

    // Crate-root auto-discovery (no --config flag) also finds file legacy mode.
    bin_in(dir.path())
        .args(["--check-config", "."])
        .assert()
        .code(1);

    // TOML syntax itself is unparseable: file mode cannot be read -> standard 2 unless CLI legacy.
    let broken = write_cfg(
        dir.path(),
        "[exit_codes]\nmode = \"legacy\"\n[thresholds\nbroken",
    );
    bin_in(dir.path())
        .args(["--check-config", "--config"])
        .arg(&broken)
        .assert()
        .code(2);
    bin_in(dir.path())
        .args(["--check-config", "--exit-code-mode", "legacy", "--config"])
        .arg(&broken)
        .assert()
        .code(1);

    // Invalid mode value in otherwise valid TOML: invalid value ignored -> exit 2.
    let weird_mode = write_cfg(
        dir.path(),
        "[exit_codes]\nmode = \"weird\"\n[thresholds]\nmin_line_coverge = 0.9\n",
    );
    bin_in(dir.path())
        .args(["--check-config", "--config"])
        .arg(&weird_mode)
        .assert()
        .code(2);

    // File standard + CLI legacy -> CLI wins (1).
    let std_file = write_cfg(
        dir.path(),
        "[exit_codes]\nmode = \"standard\"\n[thresholds]\nmin_line_coverge = 0.9\n",
    );
    bin_in(dir.path())
        .args(["--check-config", "--exit-code-mode", "legacy", "--config"])
        .arg(&std_file)
        .assert()
        .code(1);
}

#[test]
fn clap_argument_errors_exit_2_natively() {
    let dir = tempfile::tempdir().unwrap();
    bin_in(dir.path())
        .args(["--exit-code-mode", "bogus"])
        .assert()
        .code(2);
    bin_in(dir.path())
        .args(["--definitely-not-a-flag"])
        .assert()
        .code(2);
}
