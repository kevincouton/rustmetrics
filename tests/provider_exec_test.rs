use assert_cmd::Command as AssertCmd;
use clap::Parser;
use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use rustmetrics::cli::Args;
use rustmetrics::config::Config;
use rustmetrics::diff::{diff_coverage_command, DiffOptions};
use rustmetrics::providers::coverage::CoverageProvider;
use rustmetrics::providers::dead_code::DeadCodeProvider;
use rustmetrics::providers::exec::{run_command_with_timeout, CargoOptions};
use rustmetrics::providers::unused_deps::UnusedDepsProvider;
use rustmetrics::providers::{MetricError, MetricProvider, ProviderOutput};
use rustmetrics::runner::Runner;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn bin() -> AssertCmd {
    AssertCmd::cargo_bin("rustmetrics").unwrap()
}

#[cfg(unix)]
fn write_exec(dir: &Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_string_lossy().into_owned()
}

fn env_present(cmd: &Command, key: &str) -> bool {
    cmd.get_envs()
        .any(|(k, v)| k == OsStr::new(key) && v == Some(OsStr::new("true")))
}

fn args_vec(cmd: &Command) -> Vec<String> {
    cmd.get_args()
        .map(|s| s.to_string_lossy().into_owned())
        .collect()
}

// ---------------------------------------------------------------------------
// #53 — command string validation, command_argv conflicts, extra_args
// ---------------------------------------------------------------------------

#[test]
fn multi_word_command_string_rejected_exit_2_and_legacy_1() {
    let dir = tempfile::tempdir().unwrap();
    for toml in [
        "[providers.coverage]\nenabled = true\ncommand = \"cargo llvm-cov\"\n",
        "[providers.coverage]\nenabled = true\ncommand = \"cargo llvm-cov --all-features\"\n",
        "[providers.unused_deps]\nenabled = true\ncommand = \"cargo machete --json\"\n",
    ] {
        let err = Config::from_toml_str(toml).expect_err("whitespace command must fail validation");
        let msg = format!("{err:#}");
        assert!(
            msg.contains(
                "`command` must be a binary name/path without arguments; use `extra_args` or `command_argv` to pass arguments"
            ),
            "{msg}"
        );

        let cfg_path = dir.path().join("rustmetrics.toml");
        std::fs::write(&cfg_path, toml).unwrap();
        bin()
            .arg("--config")
            .arg(&cfg_path)
            .arg("--check-config")
            .assert()
            .code(2)
            .stderr(contains("use `extra_args` or `command_argv`"));
        bin()
            .arg("--config")
            .arg(&cfg_path)
            .arg("--exit-code-mode")
            .arg("legacy")
            .arg("--check-config")
            .assert()
            .code(1);
    }
}

#[cfg(unix)]
#[test]
fn invalid_command_config_fails_before_spawning_any_provider() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("should-never-exist.marker");
    let script = write_exec(
        dir.path(),
        "cov.sh",
        &format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    );
    let cfg_path = dir.path().join("rustmetrics.toml");
    std::fs::write(
        &cfg_path,
        format!(
            "[providers.coverage]\nenabled = true\ncommand = \"{script} --all-features\"\n[exit_codes]\nmode = \"legacy\"\n"
        ),
    )
    .unwrap();

    bin()
        .arg(dir.path())
        .arg("--config")
        .arg(&cfg_path)
        .arg("--no-dead-code")
        .arg("--no-function-size")
        .assert()
        .code(1);
    assert!(!marker.exists(), "no provider may spawn before validation");
}

#[test]
fn command_argv_conflict_and_empty_rules() {
    let ok_default = Config::from_toml_str(
        "[providers.coverage]\nenabled = true\ncommand_argv = [\"cargo\", \"llvm-cov\", \"--all-features\"]\n",
    )
    .expect("command_argv alone valid without setting command");
    assert_eq!(
        ok_default
            .providers
            .coverage
            .command_argv
            .as_deref()
            .unwrap()[0],
        "cargo"
    );

    assert!(
        Config::from_toml_str(
            "[providers.coverage]\nenabled = true\ncommand = \"cargo-llvm-cov\"\ncommand_argv = [\"cargo\", \"llvm-cov\"]\n"
        )
        .is_ok(),
        "explicit command equal to default is not a conflict"
    );

    let conflict = Config::from_toml_str(
        "[providers.coverage]\nenabled = true\ncommand = \"custom-cov\"\ncommand_argv = [\"custom-cov\"]\n",
    )
    .expect_err("non-default command + command_argv conflicts");
    assert!(format!("{conflict:#}").contains("mutually exclusive"));

    let machete_conflict = Config::from_toml_str(
        "[providers.unused_deps]\nenabled = true\ncommand = \"other-machete\"\ncommand_argv = [\"cargo\", \"machete\"]\n",
    )
    .expect_err("unused_deps command + command_argv conflicts");
    assert!(format!("{machete_conflict:#}").contains("mutually exclusive"));

    for bad in [
        "[providers.coverage]\nenabled = true\ncommand_argv = []\n",
        "[providers.coverage]\nenabled = true\ncommand_argv = [\"\"]\n",
        "[providers.dead_code]\nenabled = true\ncommand_argv = []\n",
    ] {
        assert!(
            Config::from_toml_str(bad).is_err(),
            "expected failure: {bad}"
        );
    }

    let dir = tempfile::tempdir().unwrap();
    let cfg_path = dir.path().join("conflict.toml");
    std::fs::write(
        &cfg_path,
        "[providers.coverage]\nenabled = true\ncommand = \"custom-cov\"\ncommand_argv = [\"custom-cov\"]\n",
    )
    .unwrap();
    bin()
        .arg("--config")
        .arg(&cfg_path)
        .arg("--check-config")
        .assert()
        .code(2);
    bin()
        .arg("--config")
        .arg(&cfg_path)
        .arg("--check-config")
        .arg("--exit-code-mode")
        .arg("legacy")
        .assert()
        .code(1);
}

#[cfg(unix)]
#[test]
fn extra_args_and_command_argv_pass_discrete_argv_to_wrapper() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("argv.log");
    let json = "{\"data\":[{\"totals\":{\"lines\":{\"count\":10,\"covered\":9,\"percent\":90.0},\"branches\":{\"count\":0,\"covered\":0,\"percent\":0.0}}}]}";
    let script = write_exec(
        dir.path(),
        "wrapper.sh",
        &format!(
            "#!/bin/sh\n: > '{}'\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> '{}'; done\nprintf '%s' '{}'\n",
            log.display(),
            log.display(),
            json
        ),
    );

    let provider = CoverageProvider::new(script.clone())
        .with_branch_flag(false)
        .with_extra_args(vec!["--all-features".into(), "--features foo".into()]);
    let out = provider.collect(dir.path()).unwrap();
    assert!(matches!(
        out,
        ProviderOutput::CoverageDetailed { ref summary, .. }
            if (summary.line_rate - 0.9).abs() < f64::EPSILON
    ));
    let logged: Vec<String> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert!(logged.iter().any(|l| l == "--all-features"), "{logged:?}");
    assert!(
        logged.iter().any(|l| l == "--features foo"),
        "whitespace inside an extra_args element must not split: {logged:?}"
    );
    assert!(logged.iter().any(|l| l == "--json"));

    // command_argv replaces program/prefix, rustmetrics flags still appended, extra_args last.
    let via_argv = CoverageProvider::new("cargo-llvm-cov".to_string())
        .with_branch_flag(true)
        .with_command_argv(Some(vec![script.clone(), "--custom".into()]))
        .with_extra_args(vec!["--all-features".into()]);
    via_argv.collect(dir.path()).unwrap();
    let logged: Vec<String> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(logged[0], "--custom");
    assert!(logged.iter().any(|l| l == "--branch"));
    assert_eq!(logged.last().map(String::as_str), Some("--all-features"));
}

#[test]
fn coverage_command_argv_cargo_prefix_does_not_duplicate_subcommand_or_flags() {
    let provider = CoverageProvider::new("cargo-llvm-cov".to_string())
        .with_command_argv(Some(vec![
            "cargo".into(),
            "llvm-cov".into(),
            "--all-features".into(),
        ]))
        .with_extra_args(vec!["--exclude".into(), "bar".into()]);
    let cmd = provider.command_for(Path::new("/tmp"), true);
    assert_eq!(cmd.get_program(), OsStr::new("cargo"));
    let args = args_vec(&cmd);
    assert_eq!(
        &args[..2],
        &["llvm-cov".to_string(), "--all-features".to_string()]
    );
    assert_eq!(args.iter().filter(|a| *a == "llvm-cov").count(), 1);
    assert_eq!(args.iter().filter(|a| *a == "--json").count(), 1);
    assert_eq!(args.iter().filter(|a| *a == "--branch").count(), 1);
}

#[cfg(unix)]
#[test]
fn timeout_cli_flag_overrides_toml_for_coverage_and_dead_code() {
    let dir = tempfile::tempdir().unwrap();
    let script = write_exec(dir.path(), "slow.sh", "#!/bin/sh\nsleep 30\n");

    // Coverage timeout: TOML timeout_secs = 600 overridden by CLI --timeout 1.
    let mut runner_cfg = Config::default();
    runner_cfg.providers.coverage.command = script.clone();
    runner_cfg.providers.coverage.timeout_secs = 600;
    let cli_args = Args::parse_from([
        "rustmetrics",
        "--no-dead-code",
        "--no-function-size",
        "--timeout",
        "1",
        dir.path().to_str().unwrap(),
    ]);
    let runner = Runner::new(runner_cfg, cli_args);
    let start = Instant::now();
    let err = runner.run().expect_err("runner must time out");
    assert!(start.elapsed() < Duration::from_secs(5));
    let exit = err.downcast_ref::<rustmetrics::ExitError>().unwrap();
    assert_eq!(exit.class, rustmetrics::ErrorClass::Timeout);
    assert_eq!(exit.exit_code(), 4);
    assert!(exit.message.contains("timed out"), "{exit}");
    assert!(exit.remediation.as_deref().unwrap().contains("--timeout"));

    // Full CLI subprocess exit codes: 4 standard, 1 legacy.
    let cfg_path = dir.path().join("rustmetrics.toml");
    std::fs::write(
        &cfg_path,
        format!(
            "[providers.coverage]\nenabled = true\ncommand = \"{script}\"\ntimeout_secs = 600\n"
        ),
    )
    .unwrap();
    for (mode, expected) in [("standard", 4), ("legacy", 1)] {
        bin()
            .arg(dir.path())
            .arg("--config")
            .arg(&cfg_path)
            .args(["--no-dead-code", "--no-function-size", "--timeout", "1"])
            .args(["--exit-code-mode", mode])
            .assert()
            .code(expected)
            .stderr(contains("timed out").and(contains("timeout_secs")));
    }
}

#[cfg(unix)]
#[test]
fn timeout_kills_entire_process_group_and_never_writes_marker() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("orphan-marker");
    let script = write_exec(
        dir.path(),
        "fork-bomb-sleep.sh",
        &format!(
            "#!/bin/sh\n(sleep 2; echo orphan > '{}') &\nsleep 30\n",
            marker.display()
        ),
    );

    let provider = CoverageProvider::new(script)
        .with_branch_flag(false)
        .with_timeout_secs(1);
    let start = Instant::now();
    let err = MetricProvider::collect(&provider, dir.path()).expect_err("must time out");
    let elapsed = start.elapsed();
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
    assert!(elapsed < Duration::from_secs(4), "took {elapsed:?}");

    // Allow the orphan's 2s timer to pass had it survived; group kill must prevent it.
    std::thread::sleep(Duration::from_millis(1700));
    assert!(!marker.exists(), "orphan process survived group kill");
}

#[cfg(unix)]
#[test]
fn timeout_on_unused_deps_dead_code_and_zero_disables_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let slow = write_exec(dir.path(), "slow.sh", "#!/bin/sh\nsleep 30\n");

    let ud = UnusedDepsProvider::new(slow.clone()).with_timeout_secs(1);
    assert!(matches!(
        MetricProvider::collect(&ud, dir.path()),
        Err(MetricError::Timeout {
            ref provider,
            timeout_secs: 1
        }) if provider == "unused_deps"
    ));

    let dc = DeadCodeProvider::new("-W dead_code".into())
        .with_command_argv(Some(vec![slow.clone()]))
        .with_timeout_secs(1);
    assert!(matches!(
        MetricProvider::collect(&dc, dir.path()),
        Err(MetricError::Timeout {
            ref provider,
            timeout_secs: 1
        }) if provider == "dead_code"
    ));

    // timeout_secs = 0 disables timeout: a script taking ~0.3s completes normally.
    let quick = write_exec(
        dir.path(),
        "quick-json.sh",
        "#!/bin/sh\nsleep 0.3\nprintf '%s' '{\"crates\":[]}'\n",
    );
    let no_timeout = UnusedDepsProvider::new(quick).with_timeout_secs(0);
    assert!(MetricProvider::collect(&no_timeout, dir.path()).is_ok());
}

// ---------------------------------------------------------------------------
// #54 — cargo machete fallback, strict stdout JSON, dual remediation, Option A
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn machete_fallback_uses_cargo_subcommand_on_restricted_path() {
    let dir = tempfile::tempdir().unwrap();
    let bin_dir = dir.path().join("bin");
    std::fs::create_dir(&bin_dir).unwrap();
    let args_log = dir.path().join("cargo-args.log");
    let offline_log = dir.path().join("offline.log");
    write_exec(
        &bin_dir,
        "cargo",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nprintf '%s' \"${{CARGO_NET_OFFLINE:-unset}}\" > '{}'\nif [ \"$1\" = \"machete\" ]; then\n  printf '{{\"crates\":[{{\"package_name\":\"demo\",\"manifest_path\":\"Cargo.toml\",\"unused\":[\"ghost\"]}}]}}\\n'\n  exit 1\nfi\nexit 2\n",
            args_log.display(),
            offline_log.display()
        ),
    );

    let offline_cargo = CargoOptions {
        offline: true,
        frozen: false,
        extra_args: vec!["--locked".into()], // must NEVER be passed to machete
    };
    let provider = UnusedDepsProvider::new("cargo-machete".to_string())
        .with_path_env(&bin_dir)
        .with_cargo_options(offline_cargo);
    let out = MetricProvider::collect(&provider, dir.path()).unwrap();
    match out {
        ProviderOutput::UnusedDeps(items) => {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].name, "ghost");
        }
        other => panic!("unexpected output: {other:?}"),
    }

    let args: Vec<String> = std::fs::read_to_string(&args_log)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(args, vec!["machete", "--json", "."]);
    assert_eq!(std::fs::read_to_string(&offline_log).unwrap(), "true");
}

#[test]
fn machete_both_fail_message_has_both_remediation_paths() {
    let dir = tempfile::tempdir().unwrap();
    let empty_bin = dir.path().join("empty-bin");
    std::fs::create_dir(&empty_bin).unwrap();

    let provider = UnusedDepsProvider::new("cargo-machete".to_string()).with_path_env(&empty_bin);
    let err = MetricProvider::collect(&provider, dir.path()).expect_err("both missing");
    let msg = err.to_string();
    assert!(
        msg.contains("cargo install --locked cargo-machete"),
        "{msg}"
    );
    assert!(msg.contains("--no-unused-deps"), "{msg}");

    // Also via CLI with restricted PATH (no process-global env mutation).
    let cfg_path = dir.path().join("rustmetrics.toml");
    std::fs::write(
        &cfg_path,
        "[providers.unused_deps]\nenabled = true\ncommand = \"cargo-machete\"\n",
    )
    .unwrap();
    bin()
        .env("PATH", &empty_bin)
        .arg(dir.path())
        .arg("--config")
        .arg(&cfg_path)
        .args(["--no-coverage", "--no-dead-code", "--no-function-size"])
        .assert()
        .code(3)
        .stderr(
            contains("cargo install --locked cargo-machete")
                .and(contains("--no-unused-deps"))
                .and(contains("remediation")),
        );
}

#[test]
fn machete_command_builder_env_only_for_offline_and_discrete_extra_args() {
    let cargo = CargoOptions {
        offline: true,
        frozen: false,
        extra_args: vec!["--locked".into()],
    };
    let provider = UnusedDepsProvider::new("cargo-machete".to_string())
        .with_cargo_options(cargo)
        .with_extra_args(vec!["--skip".into(), "foo".into()]);
    let cmd = provider.command_for(Path::new("/tmp/crate"));
    let args = args_vec(&cmd);
    assert_eq!(
        args,
        vec!["--json", "--skip", "foo", "."],
        "cargo.extra_args never passed to machete"
    );
    assert!(env_present(&cmd, "CARGO_NET_OFFLINE"));
}

// ---------------------------------------------------------------------------
// #56 — --offline / --frozen passthrough & [cargo] table
// ---------------------------------------------------------------------------

#[test]
fn cli_offline_frozen_conflict_and_toml_coexistence() {
    bin().args(["--offline", "--frozen"]).assert().code(2);
    let args = Args::parse_from(["rustmetrics", "--frozen"]);
    assert!(args.frozen && !args.offline);

    let cfg = Config::from_toml_str(
        "[cargo]\noffline = true\nfrozen = true\nextra_args = [\"--locked\"]\n",
    )
    .expect("offline + frozen valid in TOML");
    cfg.validate().unwrap();
    assert!(cfg.cargo.offline && cfg.cargo.frozen);

    let opts = CargoOptions::from_config_and_cli(&cfg.cargo, false, false);
    assert_eq!(opts.network_flags(), vec!["--frozen"]);
    assert!(opts.offline_env_active());

    // --print-effective-config includes [cargo] and round-trips.
    let tmp = tempfile::tempdir().unwrap();
    let cfg_path = write_toml(
        tmp.path(),
        "[cargo]\noffline = true\nextra_args = [\"--locked\"]\n",
    );
    let out = bin()
        .arg("--print-effective-config")
        .arg("--config")
        .arg(&cfg_path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("[cargo]"), "{text}");
    assert!(Config::from_toml_str(&text).is_ok());
}

fn write_toml(dir: &Path, body: &str) -> PathBuf {
    let p = dir.join("cfg.toml");
    std::fs::write(&p, body).unwrap();
    p
}

#[test]
fn offline_and_frozen_flags_and_env_on_cargo_commands() {
    for (offline, frozen, expected_flag) in [
        (true, false, Some("--offline")),
        (false, true, Some("--frozen")),
        (true, true, Some("--frozen")),
        (false, false, None),
    ] {
        let cargo = CargoOptions {
            offline,
            frozen,
            extra_args: vec!["--locked".into()],
        };

        // 1. coverage (cargo llvm-cov)
        let cov = CoverageProvider::new("cargo-llvm-cov".to_string())
            .with_cargo_options(cargo.clone())
            .with_extra_args(vec!["--all-features".into()]);
        let cov_cmd = cov.command_for(Path::new("/tmp/c"), true);
        let cov_args = args_vec(&cov_cmd);
        assert_eq!(
            cov_args.contains(&"--offline".to_string()),
            expected_flag == Some("--offline"),
            "{cov_args:?}"
        );
        assert_eq!(
            cov_args.contains(&"--frozen".to_string()),
            expected_flag == Some("--frozen"),
            "{cov_args:?}"
        );
        assert!(env_present(&cov_cmd, "CARGO_NET_OFFLINE") == (offline || frozen));
        let dd_pos = cov_args
            .iter()
            .position(|a| a == "--")
            .unwrap_or(cov_args.len());
        let locked_pos = cov_args.iter().position(|a| a == "--locked").unwrap();
        assert!(locked_pos < dd_pos);
        assert_eq!(cov_args.last().map(String::as_str), Some("--all-features"));

        // 2. dead_code (cargo check)
        let dc = DeadCodeProvider::new("-W dead_code".into()).with_cargo_options(cargo.clone());
        let dc_cmd = dc.command_for(Path::new("/tmp/c"));
        let dc_args = args_vec(&dc_cmd);
        assert_eq!(dc_args[0], "check");
        if let Some(flag) = expected_flag {
            assert!(dc_args.iter().any(|a| a == flag), "{dc_args:?}");
        } else {
            assert!(!dc_args.contains(&"--offline".to_string()));
            assert!(!dc_args.contains(&"--frozen".to_string()));
        }
        assert!(dc_args.iter().any(|a| a == "--locked"));
        assert_eq!(env_present(&dc_cmd, "CARGO_NET_OFFLINE"), offline || frozen);

        // 3. diff coverage (cargo llvm-cov --lcov)
        let diff_opts = DiffOptions {
            cargo: cargo.clone(),
            ..DiffOptions::default()
        };
        let diff_cmd = diff_coverage_command(&diff_opts);
        let diff_args = args_vec(&diff_cmd);
        assert_eq!(diff_args[0], "llvm-cov");
        assert!(diff_args.contains(&"--lcov".to_string()));
        assert!(diff_args.iter().any(|a| a == "--locked"));
        assert_eq!(
            env_present(&diff_cmd, "CARGO_NET_OFFLINE"),
            offline || frozen
        );
        if let Some(flag) = expected_flag {
            assert!(diff_args.iter().any(|a| a == flag));
        }
    }
}

fn count_before_dd(args: &[String], flag: &str) -> usize {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    args[..end].iter().filter(|a| *a == flag).count()
}

#[test]
fn extra_args_never_duplicate_singleton_flags_or_pass_after_double_dash() {
    let cargo = CargoOptions {
        offline: true,
        frozen: false,
        extra_args: vec!["--offline".into(), "--features".into(), "cargo-feat".into()],
    };

    let cov = CoverageProvider::new("cargo-llvm-cov".to_string())
        .with_command_argv(Some(vec![
            "cargo".into(),
            "llvm-cov".into(),
            "--".into(),
            "--json".into(),
        ]))
        .with_cargo_options(cargo.clone())
        .with_extra_args(vec![
            "--json".into(),
            "--summary-only".into(),
            "--branch".into(),
            "--offline".into(),
            "--features".into(),
            "prov-feat".into(),
            "--features".into(),
            "second-feat".into(),
        ]);
    let cov_cmd = cov.command_for(Path::new("/tmp/c"), true);
    let cov_args = args_vec(&cov_cmd);
    for flag in ["--json", "--summary-only", "--branch", "--offline"] {
        assert_eq!(
            count_before_dd(&cov_args, flag),
            1,
            "{flag} in {cov_args:?}"
        );
    }
    assert_eq!(count_before_dd(&cov_args, "--features"), 3, "{cov_args:?}");
    let dd = cov_args.iter().position(|a| a == "--").unwrap();
    assert_eq!(
        &cov_args[dd..],
        &["--", "--json"],
        "nothing appended after --"
    );

    // command_argv already carrying singleton flags are also respected.
    let via_argv = CoverageProvider::new("cargo-llvm-cov".to_string())
        .with_command_argv(Some(vec![
            "cargo".into(),
            "llvm-cov".into(),
            "--json".into(),
        ]))
        .with_extra_args(vec!["--json".into()]);
    let argv_args = args_vec(&via_argv.command_for(Path::new("/tmp/c"), true));
    assert_eq!(count_before_dd(&argv_args, "--json"), 1);

    let dc = DeadCodeProvider::new("-W dead_code".into())
        .with_cargo_options(CargoOptions {
            offline: true,
            frozen: false,
            extra_args: vec!["--offline".into(), "--workspace".into()],
        })
        .with_extra_args(vec![
            "--json".into(),
            "--all-targets".into(),
            "--offline".into(),
        ]);
    let dc_args = args_vec(&dc.command_for(Path::new("/tmp/c")));
    for flag in ["--offline", "--workspace", "--all-targets"] {
        assert_eq!(count_before_dd(&dc_args, flag), 1, "{flag} in {dc_args:?}");
    }

    let diff_cmd = diff_coverage_command(&DiffOptions {
        cargo: CargoOptions {
            offline: true,
            frozen: false,
            extra_args: vec!["--offline".into(), "--lcov".into()],
        },
        extra_args: vec!["--lcov".into(), "--frozen".into()],
        ..DiffOptions::default()
    });
    let diff_args = args_vec(&diff_cmd);
    assert_eq!(count_before_dd(&diff_args, "--lcov"), 1, "{diff_args:?}");
    assert_eq!(count_before_dd(&diff_args, "--offline"), 1, "{diff_args:?}");
    assert_eq!(count_before_dd(&diff_args, "--frozen"), 1, "{diff_args:?}");
}

#[cfg(unix)]
#[test]
fn spawn_not_found_labels_actual_executable_not_command_label() {
    let dir = tempfile::tempdir().unwrap();
    let empty_bin = dir.path().join("empty-bin");
    std::fs::create_dir(&empty_bin).unwrap();

    // Default dead_code spawns `cargo`: ToolNotFound.tool must be "cargo", not "cargo check".
    let dc = DeadCodeProvider::new("-W dead_code".into());
    let mut default_cmd = dc.command_for(dir.path());
    assert_eq!(default_cmd.get_program(), OsStr::new("cargo"));
    default_cmd.env("PATH", &empty_bin);
    let err = run_command_with_timeout(&mut default_cmd, "cargo check", "dead_code", 5)
        .expect_err("missing cargo must fail with ToolNotFound");
    assert!(
        matches!(&err, MetricError::ToolNotFound { tool } if tool == "cargo"),
        "unexpected error: {err:?}"
    );
    assert_eq!(err.to_string(), "tool `cargo` is not installed");

    // Custom command_argv missing wrapper: ToolNotFound.tool must be argv[0].
    let missing = "/opt/missing-rm-wrapper-d2-review";
    let custom = DeadCodeProvider::new("-W dead_code".into())
        .with_command_argv(Some(vec![missing.to_string()]));
    let err = MetricProvider::collect(&custom, dir.path())
        .expect_err("custom missing wrapper must fail with ToolNotFound");
    assert!(
        matches!(&err, MetricError::ToolNotFound { tool } if tool == missing),
        "unexpected error: {err:?}"
    );
    assert_eq!(
        err.to_string(),
        format!("tool `{missing}` is not installed")
    );
}

#[cfg(target_os = "linux")]
fn rustmetrics_exit_under_unshare(
    crate_dir: &Path,
    report_path: &Path,
) -> std::io::Result<std::process::ExitStatus> {
    Command::new("unshare")
        .args(["--user", "--map-root-user", "--net"])
        .arg(env!("CARGO_BIN_EXE_rustmetrics"))
        .arg(crate_dir)
        .args(["--offline", "--format", "json"])
        .arg("-o")
        .arg(report_path)
        .env_remove("CARGO_TARGET_DIR")
        .status()
}

#[cfg(unix)]
#[test]
fn diff_coverage_timeout_maps_to_exit_4_and_1_legacy() {
    let dir = tempfile::tempdir().unwrap();
    let slow = write_exec(dir.path(), "slow-lcov.sh", "#!/bin/sh\nsleep 30\n");
    for args in [
        vec!["git", "init", "-q"],
        vec!["git", "config", "user.email", "t@t"],
        vec!["git", "config", "user.name", "t"],
    ] {
        assert!(Command::new(args[0])
            .args(&args[1..])
            .current_dir(dir.path())
            .status()
            .unwrap()
            .success());
    }
    let mut cfg = Config::default();
    cfg.providers.coverage.command = slow.clone();
    cfg.diff_base = Some("HEAD".to_string());
    let commit = Command::new("git")
        .args(["commit", "-q", "--allow-empty", "-m", "init"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(commit.success());

    for (mode, expected) in [("standard", 4), ("legacy", 1)] {
        let cli_args = Args::parse_from([
            "rustmetrics",
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            "--diff-base",
            "HEAD",
            "--timeout",
            "1",
            "--exit-code-mode",
            mode,
            dir.path().to_str().unwrap(),
        ]);
        let runner = Runner::new(cfg.clone(), cli_args);
        let err = runner.run().expect_err("diff coverage must time out");
        let exit = err.downcast_ref::<rustmetrics::ExitError>().unwrap();
        assert_eq!(exit.exit_code(), expected, "{exit:?}");
        assert_eq!(exit.class, rustmetrics::ErrorClass::Timeout);
    }
}

#[test]
fn offline_cargo_children_run_without_network_access() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = dir.path().join("offline_crate");
    std::fs::create_dir_all(crate_dir.join("src")).unwrap();
    std::fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = \"offline_probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        crate_dir.join("src/lib.rs"),
        "pub fn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n}\n",
    )
    .unwrap();

    let lock_status = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(&crate_dir)
        .status()
        .expect("cargo available");
    assert!(lock_status.success());

    // First run rustmetrics with --offline normally (always runs on Linux + macOS).
    let normal_report = dir.path().join("normal.json");
    let normal = Command::new(env!("CARGO_BIN_EXE_rustmetrics"))
        .arg(&crate_dir)
        .args(["--offline", "--format", "json"])
        .arg("-o")
        .arg(&normal_report)
        .env_remove("CARGO_TARGET_DIR")
        .status()
        .expect("spawn rustmetrics");
    assert!(normal.success(), "normal --offline run must exit 0");
    assert!(normal_report.exists());

    #[cfg(target_os = "linux")]
    {
        let unshare_probe = Command::new("unshare")
            .args(["--user", "--map-root-user", "--net", "true"])
            .status();
        match unshare_probe {
            Ok(st) if st.success() => {
                let ns_report = dir.path().join("unshare.json");
                let st =
                    rustmetrics_exit_under_unshare(&crate_dir, &ns_report).expect("spawn unshare");
                assert!(
                    st.success(),
                    "unshare zero-network run must exit 0, got {st}"
                );
                assert!(ns_report.exists());
            }
            other => {
                eprintln!(
                    "skipping unshare zero-network run: namespace creation unavailable ({other:?})"
                );
            }
        }
    }
}
