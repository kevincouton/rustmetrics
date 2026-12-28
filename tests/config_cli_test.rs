use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use rustmetrics::config::Config;

fn bin() -> Command {
    Command::cargo_bin("rustmetrics").unwrap()
}

fn write_config(dir: &std::path::Path, text: &str) -> std::path::PathBuf {
    let path = dir.join("rustmetrics.toml");
    std::fs::write(&path, text).unwrap();
    path
}

#[cfg(unix)]
fn write_sentinel_tools(dir: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin_dir = dir.join("sentinel-bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let marker = dir.join("subprocess-ran");
    for tool in ["cargo", "git", "cargo-llvm-cov", "cargo-machete"] {
        let path = bin_dir.join(tool);
        std::fs::write(
            &path,
            format!("#!/bin/sh\ntouch '{}'\nexit 99\n", marker.display()),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    marker
}

#[test]
#[cfg(unix)]
fn check_config_runs_zero_subprocesses_and_prints_source_path() {
    let dir = tempfile::tempdir().unwrap();
    let cfg_path = write_config(
        dir.path(),
        "diff_base = \"origin/main\"\n[thresholds]\nmin_line_coverage = 0.85\n",
    );
    let marker = write_sentinel_tools(dir.path());
    let nonexistent_root = dir.path().join("does-not-exist");

    let assert = bin()
        .env("PATH", dir.path().join("sentinel-bin"))
        .args(["--check-config", "--config"])
        .arg(&cfg_path)
        .arg(&nonexistent_root)
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains(cfg_path.to_str().unwrap()), "{stdout}");
    assert!(!marker.exists(), "no subprocess may be spawned");

    let invalid_path = write_config(dir.path(), "[thresholds]\nmin_line_coverge = 0.95\n");
    let bad_assert = bin()
        .env("PATH", dir.path().join("sentinel-bin"))
        .args(["--check-config", "--config"])
        .arg(&invalid_path)
        .arg(&nonexistent_root)
        .assert()
        .code(2);
    let stderr = String::from_utf8(bad_assert.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("min_line_coverge"), "{stderr}");
    assert!(stderr.contains("min_line_coverage"), "{stderr}");
    assert!(stderr.contains(invalid_path.to_str().unwrap()), "{stderr}");
    assert!(
        !marker.exists(),
        "invalid config must fail before subprocesses"
    );
}

#[test]
#[cfg(unix)]
fn cli_unknown_keys_placement_and_branch_gate_exit_with_code_2() {
    let dir = tempfile::tempdir().unwrap();
    for bad in [
        "[thresholds]\ndiff_base = \"origin/main\"\n",
        "[providers]\ndiff_base = \"origin/main\"\n",
        "[thresholds]\nunknown_key = 1\n",
        "[providers.coverage]\nbranch = false\n[thresholds]\nmin_branch_coverage = 0.5\n",
    ] {
        let cfg = write_config(dir.path(), bad);
        bin()
            .args(["--config"])
            .arg(&cfg)
            .arg("--format")
            .arg("json")
            .arg("/nonexistent-crate-root")
            .assert()
            .code(2);
        bin()
            .args(["--check-config", "--config"])
            .arg(&cfg)
            .assert()
            .code(2);
    }
}

#[test]
#[cfg(unix)]
fn check_config_respects_strict_config_false_and_cli_override() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_config(
        dir.path(),
        "strict_config = false\n[thresholds]\nmin_line_coverge = 0.95\n",
    );
    bin()
        .args(["--check-config", "--config"])
        .arg(&cfg)
        .assert()
        .success()
        .stderr(
            predicates::str::contains("deprecat").and(predicates::str::contains("strict_config")),
        );

    bin()
        .args(["--check-config", "--strict-config", "--config"])
        .arg(&cfg)
        .assert()
        .code(2);

    let relaxed_cli = write_config(dir.path(), "[thresholds]\nextra_key = 1\n");
    bin()
        .args(["--check-config", "--strict-config=false", "--config"])
        .arg(&relaxed_cli)
        .assert()
        .success()
        .stderr(predicates::str::contains("strict_config"));
}

#[test]
fn relaxed_warning_only_when_strict_mode_actually_off() {
    // Full file (unset/true/false) x CLI (absent/--strict-config/--strict-config=false) matrix.
    // Unknown key in TOML lets each case assert enforcement AND warning state together.
    struct Case {
        file_value: Option<bool>,
        cli_flag: Option<&'static str>,
        expect_strict_on: bool,
    }
    let cases = [
        Case {
            file_value: None,
            cli_flag: None,
            expect_strict_on: true,
        },
        Case {
            file_value: Some(true),
            cli_flag: None,
            expect_strict_on: true,
        },
        Case {
            file_value: Some(false),
            cli_flag: None,
            expect_strict_on: false,
        },
        Case {
            file_value: None,
            cli_flag: Some("--strict-config"),
            expect_strict_on: true,
        },
        Case {
            file_value: Some(true),
            cli_flag: Some("--strict-config"),
            expect_strict_on: true,
        },
        Case {
            file_value: Some(false),
            cli_flag: Some("--strict-config"),
            expect_strict_on: true,
        },
        Case {
            file_value: None,
            cli_flag: Some("--strict-config=false"),
            expect_strict_on: false,
        },
        Case {
            file_value: Some(true),
            cli_flag: Some("--strict-config=false"),
            expect_strict_on: false,
        },
        Case {
            file_value: Some(false),
            cli_flag: Some("--strict-config=false"),
            expect_strict_on: false,
        },
    ];
    for case in cases {
        let dir = tempfile::tempdir().unwrap();
        let mut text = match case.file_value {
            None => String::new(),
            Some(v) => format!("strict_config = {v}\n"),
        };
        text.push_str("[thresholds]\nmin_line_coverge = 0.9\n");
        let cfg = write_config(dir.path(), &text);

        let mut cmd = bin();
        cmd.args(["--check-config", "--config"]).arg(&cfg);
        if let Some(flag) = case.cli_flag {
            cmd.arg(flag);
        }
        let assert = cmd.assert();
        if case.expect_strict_on {
            assert
                .code(2)
                .stderr(predicates::str::contains("deprecat").not());
        } else {
            assert.code(0).stderr(predicates::str::contains("deprecat"));
        }
    }
}

#[test]
fn strict_allowlists_match_json_schema_properties() {
    // Guarded in unit tests too; this asserts schema additionalProperties=false is emitted.
    let schema: serde_json::Value =
        serde_json::from_str(&rustmetrics::config_schema_json().unwrap()).unwrap();
    assert_eq!(schema["additionalProperties"], false);
}

#[test]
fn print_effective_config_round_trips_and_is_canonical() {
    let dir = tempfile::tempdir().unwrap();
    let cfg_path = write_config(
        dir.path(),
        "[thresholds]\nmin_line_coverage = 0.91\n\n[providers]\ncoverage = { enabled = true }\n",
    );
    let out1 = bin()
        .args(["--print-effective-config", "--config"])
        .arg(&cfg_path)
        .assert()
        .success();
    let text = String::from_utf8(out1.get_output().stdout.clone()).unwrap();
    let parsed: Config = toml::from_str(&text).expect("stdout must parse via toml::from_str");
    let expected = Config::load(Some(&cfg_path)).unwrap();
    assert_eq!(parsed, expected);
    assert!(
        text.starts_with(
            "diff_mode = \"working-tree\"\ninclude_untracked = false\nstrict_config = true\n"
        ),
        "{text}"
    );

    let out2 = bin()
        .args(["--print-effective-config", "--config"])
        .arg(&cfg_path)
        .assert()
        .success();
    assert_eq!(out1.get_output().stdout, out2.get_output().stdout);
}

#[test]
fn config_schema_flag_prints_valid_json_schema() {
    let out = bin().arg("--config-schema").assert().success();
    let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
    let value: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert!(value.get("properties").is_some() || value.get("$schema").is_some());
}
