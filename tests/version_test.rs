use assert_cmd::Command;
use clap::error::ErrorKind;
use clap::Parser;
use rustmetrics::cli::Args;

#[test]
fn long_and_short_version_exit_zero_with_cargo_pkg_version() {
    for flag in ["--version", "-V"] {
        let out = Command::cargo_bin("rustmetrics")
            .unwrap()
            .arg(flag)
            .assert()
            .code(0)
            .get_output()
            .clone();
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(stdout.contains("rustmetrics"), "{stdout}");
        assert!(stdout.contains(env!("CARGO_PKG_VERSION")), "{stdout}");
    }
}

#[test]
fn version_and_version_json_ignore_broken_toml_in_cwd() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("rustmetrics.toml"), "[broken\n").unwrap();
    for arg in ["--version", "--version-json"] {
        Command::cargo_bin("rustmetrics")
            .unwrap()
            .current_dir(dir.path())
            .arg(arg)
            .assert()
            .code(0);
    }
}

#[test]
fn version_json_is_single_line_and_has_expected_fields() {
    let assert = Command::cargo_bin("rustmetrics")
        .unwrap()
        .arg("--version-json")
        .assert()
        .code(0);
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert_eq!(
        stdout.trim().lines().count(),
        1,
        "must be single line: {stdout}"
    );

    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["name"], "rustmetrics");
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["report_schema_version"], 1);
    assert_eq!(value["rust_edition"], "2021");
    let target = value["target"].as_str().expect("target string");
    assert!(target.contains('-'), "target triple expected: {target}");
    assert!(value["features"].is_array(), "features must be an array");
}

#[test]
fn try_parse_version_returns_clap_display_version_kind() {
    for argv in [vec!["rustmetrics", "--version"], vec!["rustmetrics", "-V"]] {
        let err = Args::try_parse_from(argv).expect_err("version must short-circuit");
        assert_eq!(err.kind(), ErrorKind::DisplayVersion);
    }
}
