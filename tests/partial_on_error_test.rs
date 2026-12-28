use assert_cmd::Command;
use rustmetrics::config::{config_schema_json, Config};
use rustmetrics::model::{ProviderErrorInfo, Report};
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

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

fn good_cov_script(dir: &Path) -> PathBuf {
    write_script(
        dir,
        "good-cov.sh",
        "#!/bin/sh\nprintf '%s\\n' '{\"data\":[{\"totals\":{\"lines\":{\"count\":100,\"covered\":95,\"percent\":95.0}}}]}'\necho 'cov progress on stderr' >&2\n",
    )
}

fn low_cov_script(dir: &Path) -> PathBuf {
    write_script(
        dir,
        "low-cov.sh",
        "#!/bin/sh\nprintf '%s\\n' '{\"data\":[{\"totals\":{\"lines\":{\"count\":100,\"covered\":50,\"percent\":50.0},\"branches\":{\"count\":0,\"covered\":0,\"percent\":0.0}}}]}'\n",
    )
}

fn failing_machete_script(dir: &Path) -> PathBuf {
    let mut body = String::from("#!/bin/sh\nfor i in $(seq 1 100); do echo \"compiler-err-$i\" >&2; done\necho 'machete exploded' >&2\nexit 42\n");
    body.push('\n');
    write_script(dir, "bad-machete.sh", &body)
}

#[test]
fn runner_config_defaults_strict_keys_schema_and_canonical() {
    let default_cfg = Config::default();
    assert!(!default_cfg.runner.partial_on_error);
    assert!(!default_cfg.runner.partial_on_error_fail_open);

    let cfg = Config::from_toml_str("[runner]\npartial_on_error = true\n").unwrap();
    assert!(cfg.runner.partial_on_error);
    assert!(!cfg.runner.partial_on_error_fail_open);

    let err = Config::from_toml_str("[runner]\npartail_on_error = true\n").unwrap_err();
    assert!(err.to_string().contains("partail_on_error"), "{err:#}");
    assert!(err.to_string().contains("partial_on_error"), "{err:#}");

    let misplaced = Config::from_toml_str("[thresholds]\npartial_on_error = true\n").unwrap_err();
    assert!(
        misplaced
            .to_string()
            .contains("unknown key `partial_on_error`"),
        "{misplaced:#}"
    );

    let canonical = cfg.to_canonical_toml().unwrap();
    assert!(canonical.contains("partial_on_error"));
    assert!(canonical.contains("partial_on_error_fail_open"));
    let reparsed: Config = toml::from_str(&canonical).unwrap();
    assert_eq!(reparsed, cfg);

    let schema: serde_json::Value = serde_json::from_str(&config_schema_json().unwrap()).unwrap();
    let runner_schema = &schema["$defs"]["RunnerConfig"];
    assert_eq!(
        runner_schema["additionalProperties"],
        serde_json::Value::Bool(false)
    );
    assert!(runner_schema["properties"]["partial_on_error"].is_object());
    assert!(runner_schema["properties"]["partial_on_error_fail_open"].is_object());

    let info_schema = serde_json::to_value(schemars::schema_for!(ProviderErrorInfo)).unwrap();
    assert_eq!(
        info_schema["additionalProperties"],
        serde_json::Value::Bool(false)
    );
}

#[test]
fn report_errors_json_omission_presence_and_roundtrip() {
    let mut report = Report::new(PathBuf::from("/tmp/crate"));
    let empty_json = serde_json::to_value(&report).unwrap();
    assert!(
        empty_json.get("errors").is_none(),
        "errors omitted when empty"
    );

    report.errors.push(ProviderErrorInfo {
        provider: "unused_deps".into(),
        kind: "tool_not_found".into(),
        tool: "cargo-machete".into(),
        message: "tool `cargo-machete` is not installed".into(),
        remediation: "install cargo-machete; pass --no-unused-deps".into(),
        affected_thresholds: vec!["max_unused_deps".into()],
    });
    let non_empty = serde_json::to_string(&report).unwrap();
    let value: serde_json::Value = serde_json::from_str(&non_empty).unwrap();
    assert_eq!(value["errors"][0]["provider"], "unused_deps");
    assert_eq!(value["errors"][0]["kind"], "tool_not_found");
    assert_eq!(value["errors"][0]["tool"], "cargo-machete");
    assert_eq!(
        value["errors"][0]["affected_thresholds"][0],
        "max_unused_deps"
    );
    let back: Report = serde_json::from_str(&non_empty).unwrap();
    assert_eq!(back.errors, report.errors);
}

#[test]
fn cli_print_effective_config_includes_runner_and_flag_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(dir.path(), "[thresholds]\n");
    let out = bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--partial-on-error",
            "--print-effective-config",
        ])
        .assert()
        .code(0);
    let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
    let parsed: Config = toml::from_str(&stdout).unwrap();
    assert!(parsed.runner.partial_on_error);
    assert!(!parsed.runner.partial_on_error_fail_open);
}

#[test]
fn strict_runner_unknown_key_cli_exits_2_even_with_partial_flag() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(dir.path(), "[runner]\npartial_on_eror = true\n");
    bin_in(dir.path())
        .args(["--config", cfg.to_str().unwrap(), "--partial-on-error"])
        .arg(fixture_crate())
        .assert()
        .code(2)
        .stderr(predicates::str::contains("partial_on_error"));
}

#[cfg(unix)]
#[test]
fn default_fail_fast_exits_3_no_report_with_clear_remediation() {
    let dir = tempfile::tempdir().unwrap();
    let cov = good_cov_script(dir.path());
    let cfg = write_cfg(
        dir.path(),
        &format!(
            "[providers.coverage]\nenabled = true\ncommand = '{}'\n\n[providers.unused_deps]\nenabled = true\ncommand = 'cargo-machete-definitely-missing-xyz'\n\n[thresholds]\nmax_unused_deps = 0\n",
            cov.display()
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
        .code(3);
    let out = assert.get_output();
    assert!(
        out.stdout.is_empty(),
        "fail-fast must not emit partial report"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("remediation:"), "{stderr}");
    assert!(stderr.contains("--no-unused-deps"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn partial_machete_failure_lists_affected_gate_exit_3_and_pure_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let cov = good_cov_script(dir.path());
    let bad = failing_machete_script(dir.path());
    let cfg = write_cfg(
        dir.path(),
        &format!(
            "[providers.coverage]\nenabled = true\ncommand = '{}'\n\n[providers.unused_deps]\nenabled = true\ncommand = '{}'\n\n[thresholds]\nmin_line_coverage = 0.8\nmax_unused_deps = 0\n",
            cov.display(),
            bad.display()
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
            "--partial-on-error",
        ])
        .arg(fixture_crate())
        .assert()
        .code(3);
    let out = assert.get_output();
    // Pure stdout must parse as both generic JSON and typed Report.
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let report: Report = serde_json::from_slice(&out.stdout).unwrap();
    assert!((report.coverage.as_ref().unwrap().line_rate - 0.95).abs() < 1e-9);
    assert!(
        report.threshold_violations.is_empty(),
        "unevaluated gate never passes or fails from empty data"
    );
    assert_eq!(report.errors.len(), 1);
    let e = &report.errors[0];
    assert_eq!(e.provider, "unused_deps");
    assert_eq!(e.kind, "execution_failed");
    assert_eq!(e.tool, bad.display().to_string());
    assert!(
        e.message.contains("compiler-err-100") || e.message.contains("machete exploded"),
        "{}",
        e.message
    );
    assert!(
        e.message.len() <= 2100,
        "stderr tail bounded: {}",
        e.message.len()
    );
    assert!(e.remediation.contains("--no-unused-deps"));
    assert_eq!(e.affected_thresholds, vec!["max_unused_deps".to_string()]);
    assert_eq!(value["errors"][0]["provider"], "unused_deps");

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("provider error (unused_deps)"), "{stderr}");
    assert!(
        stderr.contains("unevaluated thresholds: max_unused_deps"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("::error::"),
        "no GitHub annotations outside --annotate"
    );
}

#[cfg(unix)]
#[test]
fn partial_missing_binary_records_tool_not_found_kind() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(
        dir.path(),
        "[providers.unused_deps]\nenabled = true\ncommand = '/nonexistent/cargo-machete-b2a'\n\n[thresholds]\nmax_unused_deps = 0\n",
    );
    let assert = bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            "--partial-on-error",
        ])
        .arg(fixture_crate())
        .assert()
        .code(3);
    let report: Report = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert_eq!(report.errors.len(), 1);
    assert_eq!(report.errors[0].kind, "tool_not_found");
    assert_eq!(report.errors[0].tool, "/nonexistent/cargo-machete-b2a");
    assert!(report.errors[0].message.contains("is not installed"));
    assert!(report.errors[0].remediation.contains("--no-unused-deps"));
    assert_eq!(
        report.errors[0].affected_thresholds,
        vec!["max_unused_deps"]
    );
}

#[cfg(unix)]
#[test]
fn config_runner_enables_partial_and_cli_flag_overrides_config_false() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(
        dir.path(),
        "[providers.unused_deps]\nenabled = true\ncommand = '/nonexistent/cargo-machete-b2a'\n\n[runner]\npartial_on_error = true\n",
    );
    let common = [
        "--config",
        cfg.to_str().unwrap(),
        "--no-coverage",
        "--no-dead-code",
        "--no-function-size",
        "--format",
        "json",
    ];
    // Config enables partial without CLI flag.
    let assert = bin_in(dir.path())
        .args(common)
        .arg(fixture_crate())
        .assert()
        .code(3);
    let report: Report = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert_eq!(report.errors.len(), 1);

    // Config false + CLI --partial-on-error (placed directly before positional CRATE_ROOT) -> partial on.
    let cfg_false = write_cfg(
        dir.path(),
        "[providers.unused_deps]\nenabled = true\ncommand = '/nonexistent/cargo-machete-b2a'\n\n[runner]\npartial_on_error = false\n",
    );
    let assert2 = bin_in(dir.path())
        .args([
            "--config",
            cfg_false.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            "--partial-on-error",
        ])
        .arg(fixture_crate())
        .assert()
        .code(3);
    let report2: Report = serde_json::from_slice(&assert2.get_output().stdout).unwrap();
    assert_eq!(report2.errors.len(), 1);
}

#[cfg(unix)]
#[test]
fn partial_measured_violation_exits_1_beats_provider_exit_3() {
    let dir = tempfile::tempdir().unwrap();
    let low = low_cov_script(dir.path());
    let cfg = write_cfg(
        dir.path(),
        &format!(
            "[providers.coverage]\nenabled = true\ncommand = '{}'\nbranch = true\n\n[providers.unused_deps]\nenabled = true\ncommand = '/nonexistent/machete-b2a'\n\n[thresholds]\nmin_line_coverage = 0.8\nmax_unused_deps = 0\n",
            low.display()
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
            "--partial-on-error",
        ])
        .arg(fixture_crate())
        .assert()
        .code(1);
    let report: Report = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert_eq!(report.errors.len(), 1);
    assert_eq!(
        report.errors[0].affected_thresholds,
        vec!["max_unused_deps"]
    );
    assert_eq!(report.threshold_violations.len(), 1);
    assert_eq!(
        report.threshold_violations[0].threshold,
        "min_line_coverage"
    );
}

#[cfg(unix)]
#[test]
fn partial_coverage_failure_skips_line_gates_but_not_unrelated_gates() {
    let dir = tempfile::tempdir().unwrap();
    // Coverage provider fails entirely; function_size still runs and violates max_function_lines.
    let cfg = write_cfg(
        dir.path(),
        "[providers.coverage]\nenabled = true\ncommand = '/nonexistent/coverage-b2a'\n\n[thresholds]\nmin_line_coverage = 0.99\nmin_branch_coverage = 0.5\nmax_function_lines = 1\n",
    );
    // Note: min_branch_coverage requires branch = true (default true) -> config valid.
    let assert = bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--format",
            "json",
            "--partial-on-error",
        ])
        .arg(fixture_crate())
        .assert()
        .code(1);
    let report: Report = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert_eq!(report.errors.len(), 1);
    assert_eq!(report.errors[0].provider, "coverage");
    assert!(report.errors[0]
        .affected_thresholds
        .contains(&"min_line_coverage".to_string()));
    assert!(report.errors[0]
        .affected_thresholds
        .contains(&"min_branch_coverage".to_string()));
    // Coverage line/branch gates left unevaluated, not failed closed on None; function_size gate still evaluated -> exit 1.
    assert!(report
        .threshold_violations
        .iter()
        .all(|v| v.threshold != "min_line_coverage" && v.threshold != "min_branch_coverage"));
    assert!(report
        .threshold_violations
        .iter()
        .any(|v| v.threshold == "max_function_lines"));
}

#[cfg(unix)]
#[test]
fn partial_fail_open_opt_in_exit_0_with_loud_warning_only_without_violations() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(
        dir.path(),
        "[providers.unused_deps]\nenabled = true\ncommand = '/nonexistent/machete-b2a'\n\n[runner]\npartial_on_error = true\npartial_on_error_fail_open = true\n\n[thresholds]\nmax_unused_deps = 0\n",
    );
    let assert = bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
        ])
        .arg(fixture_crate())
        .assert()
        .code(0);
    let report: Report = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert_eq!(report.errors.len(), 1);
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr);
    assert!(stderr.contains("WARNING"), "{stderr}");
    assert!(stderr.contains("partial_on_error_fail_open"), "{stderr}");
    assert!(
        stderr.contains("UNEVALUATED") && stderr.contains("max_unused_deps"),
        "{stderr}"
    );

    // Fail-open never swallows a measured threshold violation (exit stays 1).
    let cov = good_cov_script(dir.path());
    let cfg2 = write_cfg(
        dir.path(),
        &format!(
            "[providers.coverage]\nenabled = true\ncommand = '{}'\n\n[providers.unused_deps]\nenabled = true\ncommand = '/nonexistent/machete-b2a'\n\n[runner]\npartial_on_error = true\npartial_on_error_fail_open = true\n\n[thresholds]\nmin_line_coverage = 0.999\nmax_unused_deps = 0\n",
            cov.display()
        ),
    );
    bin_in(dir.path())
        .args([
            "--config",
            cfg2.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
        ])
        .arg(fixture_crate())
        .assert()
        .code(1);
}

#[cfg(unix)]
#[test]
fn partial_never_swallows_config_errors_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(
        dir.path(),
        "[runner]\npartial_on_error = true\npartial_on_error_fail_open = true\n\n[thresholds]\nmin_line_coverage = 5.0\n",
    );
    bin_in(dir.path())
        .args(["--config", cfg.to_str().unwrap(), "--format", "json"])
        .arg(fixture_crate())
        .assert()
        .code(2)
        .stderr(predicates::str::contains("min_line_coverage"));
}

#[cfg(unix)]
#[test]
fn partial_all_reporters_surface_errors_and_output_file_keeps_stdout_empty() {
    let dir = tempfile::tempdir().unwrap();
    let cov = good_cov_script(dir.path());
    let cfg = write_cfg(
        dir.path(),
        &format!(
            "[providers.coverage]\nenabled = true\ncommand = '{}'\n\n[providers.unused_deps]\nenabled = true\ncommand = '/nonexistent/machete-b2a'\n\n[thresholds]\nmax_unused_deps = 0\n",
            cov.display()
        ),
    );
    for (fmt, needle) in [
        ("human", "Unevaluated thresholds:"),
        ("markdown", "### Errors — partial results"),
        ("html", "Errors — partial results"),
        ("sarif", "provider_error"),
        ("junit", "provider_error"),
    ] {
        let assert = bin_in(dir.path())
            .args([
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                "--format",
                fmt,
                "--partial-on-error",
            ])
            .arg(fixture_crate())
            .assert()
            .code(3);
        let out = assert.get_output();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains(needle),
            "format {fmt} must surface errors: {text}"
        );
        assert!(
            text.contains("max_unused_deps"),
            "{fmt} lists affected threshold"
        );
        if fmt == "markdown" || fmt == "html" {
            assert!(!text.contains("all configured thresholds passed"), "{text}");
            assert!(
                !text.contains("all configured thresholds satisfied"),
                "{text}"
            );
        }
        if fmt == "sarif" {
            let sarif: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            let rules = sarif["runs"][0]["tool"]["driver"]["rules"]
                .as_array()
                .unwrap();
            assert!(rules.iter().any(|r| r["id"] == "provider_error"));
            let results = sarif["runs"][0]["results"].as_array().unwrap();
            assert!(results
                .iter()
                .any(|r| r["ruleId"] == "provider_error" && r["level"] == "error"));
        }
    }

    let outfile = dir.path().join("partial.json");
    let assert = bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            "--partial-on-error",
            "-o",
            outfile.to_str().unwrap(),
        ])
        .arg(fixture_crate())
        .assert()
        .code(3);
    assert!(
        assert.get_output().stdout.is_empty(),
        "-o keeps stdout empty"
    );
    let report: Report = serde_json::from_str(&std::fs::read_to_string(&outfile).unwrap()).unwrap();
    assert_eq!(report.errors.len(), 1);
}

#[cfg(unix)]
#[test]
fn partial_bad_diff_ref_preflights_before_providers_and_never_fails_open() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = StdCommand::new("git")
            .args(args)
            .current_dir(dir.path())
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} failed");
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("lib.rs"), "pub fn x() {}\n").unwrap();
    git(&["add", "lib.rs"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "-q",
        "-m",
        "init",
    ]);
    let sentinel = dir.path().join("coverage-spawned");
    let script = write_script(
        dir.path(),
        "cov-sentinel.sh",
        &format!("#!/bin/sh\ntouch '{}'\nexit 0\n", sentinel.display()),
    );
    let cfg = write_cfg(
        dir.path(),
        &format!(
            "[providers.coverage]\nenabled = true\ncommand = '{}'\n\n[runner]\npartial_on_error = true\npartial_on_error_fail_open = true\n\n[thresholds]\nmin_diff_coverage = 0.8\n",
            script.display()
        ),
    );
    for (mode_args, expected_code) in [
        (Vec::<&str>::new(), 3),
        (vec!["--exit-code-mode", "legacy"], 1),
    ] {
        let out = bin_in(dir.path())
            .args([
                "--config",
                cfg.to_str().unwrap(),
                "--diff-base",
                "refs/heads/does-not-exist-b2a",
                "--no-dead-code",
                "--no-function-size",
            ])
            .args(&mode_args)
            .arg(dir.path())
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(expected_code),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stdout.is_empty(),
            "preflight must not emit partial report"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("does-not-exist-b2a"), "{stderr}");
        assert!(stderr.contains("remediation"), "{stderr}");
    }
    assert!(
        !sentinel.exists(),
        "coverage command must never be spawned for bad diff ref preflight"
    );
}

#[cfg(unix)]
#[test]
fn partial_dead_code_failure_leaves_max_dead_code_gate_unevaluated_exit_3() {
    let dir = tempfile::tempdir().unwrap();
    let bin_dir = dir.path().join("stub-bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    write_script(
        &bin_dir,
        "cargo",
        "#!/bin/sh\necho 'stub cargo check exploded' >&2\nexit 101\n",
    );
    let cfg = write_cfg(
        dir.path(),
        "[providers.dead_code]\nenabled = true\n\n[thresholds]\nmax_dead_code_items = 0\n",
    );
    let orig_path = std::env::var("PATH").unwrap_or_default();
    let assert = bin_in(dir.path())
        .env("PATH", format!("{}:{}", bin_dir.display(), orig_path))
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-coverage",
            "--no-function-size",
            "--no-unused-deps",
            "--format",
            "json",
            "--partial-on-error",
        ])
        .arg(fixture_crate())
        .assert()
        .code(3);
    let report: Report = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert_eq!(report.errors.len(), 1);
    assert_eq!(report.errors[0].provider, "dead_code");
    assert_eq!(report.errors[0].kind, "execution_failed");
    assert_eq!(
        report.errors[0].affected_thresholds,
        vec!["max_dead_code_items"]
    );
    assert!(
        report.threshold_violations.is_empty(),
        "failed dead_code must not produce a fake max_dead_code_items pass/violation from empty vec"
    );
    assert!(report.dead_code.is_empty());
}

#[cfg(unix)]
#[test]
fn partial_non_json_exit_zero_outputs_record_parse_failed_kind() {
    let dir = tempfile::tempdir().unwrap();
    let cov = write_script(
        dir.path(),
        "bad-json-cov.sh",
        "#!/bin/sh\nprintf 'this is not coverage json\\n'\nexit 0\n",
    );
    let machete = write_script(
        dir.path(),
        "bad-json-machete.sh",
        "#!/bin/sh\nprintf 'not machete json either\\n'\nexit 0\n",
    );
    let cfg = write_cfg(
        dir.path(),
        &format!(
            "[providers.coverage]\nenabled = true\ncommand = '{}'\n\n[providers.unused_deps]\nenabled = true\ncommand = '{}'\n\n[thresholds]\nmin_line_coverage = 0.8\nmax_unused_deps = 0\n",
            cov.display(),
            machete.display()
        ),
    );
    let assert = bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--partial-on-error",
            "--format",
            "json",
        ])
        .arg(fixture_crate())
        .assert()
        .code(3);
    let report: Report = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert_eq!(report.errors.len(), 2);
    for e in &report.errors {
        assert_eq!(e.kind, "parse_failed", "expected parse_failed: {e:?}");
    }
    let cov_err = report
        .errors
        .iter()
        .find(|e| e.provider == "coverage")
        .unwrap();
    assert_eq!(cov_err.tool, "cargo-llvm-cov");
    assert_eq!(cov_err.affected_thresholds, vec!["min_line_coverage"]);
    assert!(report.threshold_violations.is_empty());
}

#[cfg(unix)]
#[test]
fn partial_legacy_exit_code_mode_via_cli_and_toml_exit_codes_and_fail_open() {
    let dir = tempfile::tempdir().unwrap();
    let make_cfg = |exit_mode: &str, fail_open: bool| {
        write_cfg(
            dir.path(),
            &format!(
                "[providers.unused_deps]\nenabled = true\ncommand = '/nonexistent/machete-legacy-b2a'\n\n[runner]\npartial_on_error = true\npartial_on_error_fail_open = {fail_open}\n\n[thresholds]\nmax_unused_deps = 0\n\n[exit_codes]\nmode = '{exit_mode}'\n"
            ),
        )
    };
    let common_args = |cfg: &Path| {
        vec![
            "--config",
            cfg.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<String>>()
    };

    // 1. [exit_codes] mode = "legacy" in TOML maps provider exit 3 -> 1.
    let cfg_legacy = make_cfg("legacy", false);
    let a1 = bin_in(dir.path())
        .args(common_args(&cfg_legacy))
        .arg(fixture_crate())
        .assert()
        .code(1);
    let r1: Report = serde_json::from_slice(&a1.get_output().stdout).unwrap();
    assert_eq!(r1.errors.len(), 1);
    let stderr1 = String::from_utf8_lossy(&a1.get_output().stderr);
    assert!(
        stderr1.contains("provider error (unused_deps)"),
        "{stderr1}"
    );
    assert!(
        stderr1.contains("error: partial run incomplete"),
        "{stderr1}"
    );

    // 2. CLI --exit-code-mode legacy overrides TOML mode = "standard".
    let cfg_std = make_cfg("standard", false);
    let mut args2 = common_args(&cfg_std);
    args2.push("--exit-code-mode".to_string());
    args2.push("legacy".to_string());
    let a2 = bin_in(dir.path())
        .args(args2)
        .arg(fixture_crate())
        .assert()
        .code(1);
    assert!(serde_json::from_slice::<Report>(&a2.get_output().stdout).is_ok());

    // 3. Legacy mode never alters fail-open exit 0, which keeps its loud warning.
    let cfg_fo = make_cfg("legacy", true);
    let a3 = bin_in(dir.path())
        .args(common_args(&cfg_fo))
        .arg(fixture_crate())
        .assert()
        .code(0);
    let stderr3 = String::from_utf8_lossy(&a3.get_output().stderr);
    assert!(stderr3.contains("WARNING"), "{stderr3}");
    assert!(stderr3.contains("UNEVALUATED"), "{stderr3}");
    assert!(serde_json::from_slice::<Report>(&a3.get_output().stdout).is_ok());
}
