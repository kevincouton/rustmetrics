use assert_cmd::Command;
use rustmetrics::providers::MetricError;
use rustmetrics::Report;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

fn bin() -> Command {
    Command::cargo_bin("rustmetrics").unwrap()
}

#[cfg(unix)]
fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn metric_error_timeout_and_machete_arms_have_exact_kind_tool_and_remediation() {
    let timeout = MetricError::Timeout {
        provider: "coverage".to_string(),
        timeout_secs: 7,
    };
    assert_eq!(
        timeout.to_string(),
        "provider `coverage` exceeded timeout of 7s"
    );
    assert_eq!(timeout.kind(), "timeout");
    assert_eq!(timeout.tool_label(), "cargo-llvm-cov");
    assert!(timeout.remediation("coverage").contains("`timeout_secs`"));
    assert!(timeout.remediation("coverage").contains("`--timeout"));
    assert!(timeout.remediation("coverage").contains("--no-coverage"));
    let dead_timeout = MetricError::Timeout {
        provider: "dead_code".to_string(),
        timeout_secs: 3,
    };
    assert_eq!(dead_timeout.tool_label(), "cargo check");
    assert_eq!(
        dead_timeout.remediation("dead_code"),
        format!(
            "{}; to skip this provider pass --no-dead-code.",
            rustmetrics::errors::TIMEOUT_REMEDIATION
        )
    );

    let machete = MetricError::MacheteNotFound {
        tool: "cargo-machete".to_string(),
    };
    assert_eq!(machete.kind(), "tool_not_found");
    assert_eq!(machete.tool_label(), "cargo-machete");
    let rem = machete.remediation("unused_deps");
    assert!(
        rem.contains("cargo install --locked cargo-machete"),
        "{rem}"
    );
    assert!(rem.contains("--no-unused-deps"), "{rem}");
    assert!(rem.contains("[providers.unused_deps]"), "{rem}");
}

#[cfg(unix)]
#[test]
fn partial_timeout_only_exits_4_with_fail_open_and_1_legacy() {
    let dir = tempfile::tempdir().unwrap();
    let slow = write_script(dir.path(), "slow-cov.sh", "#!/bin/sh\nsleep 30\n");
    let cfg = dir.path().join("rustmetrics.toml");
    std::fs::write(
        &cfg,
        format!(
            "[runner]\npartial_on_error = true\npartial_on_error_fail_open = true\n\n[providers.coverage]\nenabled = true\ncommand = \"{}\"\ntimeout_secs = 1\n\n[providers.dead_code]\nenabled = false\n\n[thresholds]\nmin_line_coverage = 0.9\nmax_function_lines = 1000\n",
            slow.display()
        ),
    )
    .unwrap();

    let run = |extra: &[&str]| {
        bin()
            .arg(dir.path())
            .args(["--config", cfg.to_str().unwrap(), "--format", "json"])
            .args(extra)
            .output()
            .unwrap()
    };

    let out = run(&[]);
    assert_eq!(
        out.status.code(),
        Some(4),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Report = serde_json::from_slice(&out.stdout).expect("partial report on stdout");
    assert_eq!(report.errors.len(), 1);
    assert_eq!(report.errors[0].kind, "timeout");
    assert_eq!(report.errors[0].provider, "coverage");
    assert!(report.threshold_violations.is_empty());

    let legacy = run(&["--exit-code-mode", "legacy"]);
    assert_eq!(legacy.status.code(), Some(1));

    // Non-partial fail-fast via separate config override:
    let cfg_ff = dir.path().join("failfast.toml");
    std::fs::write(
        &cfg_ff,
        format!(
            "[providers.coverage]\nenabled = true\ncommand = \"{}\"\ntimeout_secs = 1\n\n[providers.dead_code]\nenabled = false\n",
            slow.display()
        ),
    )
    .unwrap();
    for (mode, code) in [("standard", 4), ("legacy", 1)] {
        let out_ff = bin()
            .arg(dir.path())
            .args([
                "--config",
                cfg_ff.to_str().unwrap(),
                "--no-function-size",
                "--exit-code-mode",
                mode,
            ])
            .output()
            .unwrap();
        assert_eq!(out_ff.status.code(), Some(code));
        assert!(out_ff.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out_ff.stderr).contains("timed out"));
    }
}

#[cfg(unix)]
#[test]
fn partial_timeout_plus_measured_violation_exits_1() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "pub fn over_sized() {\n    let a = 1;\n    let b = 2;\n    let c = a + b;\n    let _ = c;\n}\n",
    )
    .unwrap();
    let slow = write_script(dir.path(), "slow-cov.sh", "#!/bin/sh\nsleep 30\n");
    let cfg = dir.path().join("rustmetrics.toml");
    std::fs::write(
        &cfg,
        format!(
            "[runner]\npartial_on_error = true\npartial_on_error_fail_open = true\n\n[providers.coverage]\nenabled = true\ncommand = \"{}\"\ntimeout_secs = 1\n\n[providers.dead_code]\nenabled = false\n\n[thresholds]\nmin_line_coverage = 0.9\nmax_function_lines = 2\n",
            slow.display()
        ),
    )
    .unwrap();

    for mode in ["standard", "legacy"] {
        let out = bin()
            .arg(dir.path())
            .args([
                "--config",
                cfg.to_str().unwrap(),
                "--format",
                "json",
                "--exit-code-mode",
                mode,
            ])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(1),
            "mode {mode} stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let report: Report = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(report.errors.len(), 1);
        assert_eq!(report.errors[0].kind, "timeout");
        assert!(report
            .threshold_violations
            .iter()
            .any(|v| v.threshold == "max_function_lines"));
        assert!(!report
            .threshold_violations
            .iter()
            .any(|v| v.threshold == "min_line_coverage"));
    }
}

#[cfg(unix)]
#[test]
fn diff_coverage_timeout_maps_to_4_partial_and_fail_fast_and_never_fails_open() {
    let dir = tempfile::tempdir().unwrap();
    let run_git = |args: &[&str]| {
        let st = StdCommand::new("git")
            .args(args)
            .current_dir(dir.path())
            .env_remove("GIT_DIR")
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?} failed");
    };
    run_git(&["init", "-q"]);
    run_git(&["config", "user.email", "test@example.com"]);
    run_git(&["config", "user.name", "Test"]);
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "pub fn f() -> u8 { 1 }\n").unwrap();
    run_git(&["add", "src/lib.rs"]);
    run_git(&["commit", "-q", "-m", "init"]);
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "pub fn f() -> u8 { 1 }\npub fn g() -> u8 { 2 }\n",
    )
    .unwrap();

    // Wrapper sleeps on non-JSON invocations (diff coverage LCOV for custom command),
    // emits valid summary JSON on whole-coverage `--json` invocations.
    let script = write_script(
        dir.path(),
        "lcov-slow.sh",
        "#!/bin/sh\nis_json=0\nfor a in \"$@\"; do\n  if [ \"$a\" = \"--json\" ]; then is_json=1; fi\ndone\nif [ \"$is_json\" = \"0\" ]; then sleep 30; fi\nprintf '%s' '{\"data\":[{\"totals\":{\"lines\":{\"count\":1,\"covered\":1,\"percent\":100.0}},\"files\":[]}]}'\n",
    );
    let cfg = dir.path().join("rustmetrics.toml");
    std::fs::write(
        &cfg,
        format!(
            "diff_base = \"HEAD\"\n\n[runner]\npartial_on_error_fail_open = true\n\n[providers.coverage]\nenabled = true\ncommand = \"{}\"\nbranch = false\ntimeout_secs = 1\n\n[providers.dead_code]\nenabled = false\n\n[thresholds]\nmin_line_coverage = 0.8\nmin_diff_coverage = 0.8\n",
            script.display()
        ),
    )
    .unwrap();

    for (partial, extra_mode, expected, want_kind) in [
        (false, None, 4, None),
        (false, Some("legacy"), 1, None),
        (true, None, 4, Some("timeout")),
        (true, Some("legacy"), 1, Some("timeout")),
    ] {
        let mut args = vec![
            dir.path().to_str().unwrap().to_string(),
            "--config".into(),
            cfg.to_str().unwrap().to_string(),
            "--format".into(),
            "json".into(),
            "--no-function-size".into(),
        ];
        if partial {
            args.push("--partial-on-error".into());
        }
        if let Some(mode) = extra_mode {
            args.push("--exit-code-mode".into());
            args.push(mode.into());
        }
        let out = StdCommand::new(env!("CARGO_BIN_EXE_rustmetrics"))
            .args(&args)
            .env_remove("GIT_DIR")
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(expected),
            "partial={partial} mode={extra_mode:?} stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        if partial {
            let report: Report = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(report.errors.len(), 1);
            assert_eq!(Some(report.errors[0].kind.as_str()), want_kind);
            assert_eq!(
                report.errors[0].affected_thresholds,
                vec!["min_diff_coverage"]
            );
            assert!(report.threshold_violations.is_empty());
        } else {
            assert!(out.stdout.is_empty());
        }
    }
}
