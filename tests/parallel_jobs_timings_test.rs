//! Tests for `--jobs`, `--parallel-providers` (and `[runner] parallel_providers`),
//! `--timings` stderr summary, and deterministic JSON output (issue #61).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::sync::Arc;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use clap::Parser;
use rustmetrics::cli::Args;
use rustmetrics::config::Config;
use rustmetrics::diff::{diff_coverage_command, DiffOptions};
use rustmetrics::model::{CoverageSummary, DeadCodeItem};
use rustmetrics::providers::coverage::CoverageProvider;
use rustmetrics::providers::dead_code::DeadCodeProvider;
use rustmetrics::providers::exec::{apply_jobs_env, has_explicit_jobs, run_command_with_timeout};
use rustmetrics::providers::unused_deps::UnusedDepsProvider;
use rustmetrics::providers::{MetricError, MetricProvider, ProviderOutput};
use rustmetrics::runner::Runner;
use rustmetrics::Runner as LibRunner;

fn bin() -> Command {
    Command::cargo_bin("rustmetrics").unwrap()
}

fn env_val(cmd: &StdCommand, key: &str) -> Option<String> {
    cmd.get_envs()
        .find(|(k, _)| *k == OsStr::new(key))
        .and_then(|(_, v)| v.map(|os| os.to_string_lossy().into_owned()))
}

#[test]
fn cli_jobs_range_and_parallel_flag_parse() {
    let default_args = Args::parse_from(["rustmetrics"]);
    assert_eq!(default_args.jobs, None);
    assert!(!default_args.parallel_providers);

    let a = Args::parse_from(["rustmetrics", "--jobs", "4", "--parallel-providers"]);
    assert_eq!(a.jobs, Some(4));
    assert!(a.parallel_providers);
    let b = Args::parse_from(["rustmetrics", "-j", "8"]);
    assert_eq!(b.jobs, Some(8));
    assert_eq!(
        Args::try_parse_from(["rustmetrics", "--jobs=3"])
            .unwrap()
            .jobs,
        Some(3)
    );

    for argv in [
        vec!["rustmetrics", "--jobs", "0"],
        vec!["rustmetrics", "-j", "0"],
    ] {
        assert!(
            Args::try_parse_from(argv).is_err(),
            "--jobs 0 must fail clap parse"
        );
    }
    bin().args(["--jobs", "0"]).assert().code(2);
    bin()
        .args(["--jobs", "0", "--exit-code-mode", "legacy"])
        .assert()
        .code(2);
}

#[test]
fn config_parallel_providers_toml_strict_schema_and_canonical() {
    assert!(!Config::default().runner.parallel_providers);
    let cfg = Config::from_toml_str("[runner]\nparallel_providers = true\n").unwrap();
    assert!(cfg.runner.parallel_providers);

    let err = Config::from_toml_str("[runner]\nparallel_provider = true\n").unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("unknown key `parallel_provider`"), "{msg}");
    assert!(msg.contains("parallel_providers"), "{msg}");

    let schema: serde_json::Value =
        serde_json::from_str(&rustmetrics::config_schema_json().unwrap()).unwrap();
    let rc = &schema["$defs"]["RunnerConfig"];
    assert_eq!(rc["additionalProperties"], serde_json::Value::Bool(false));
    assert!(rc["properties"]["parallel_providers"].is_object());
    if let Some(req) = rc["required"].as_array() {
        assert!(!req.iter().any(|v| v == "parallel_providers"));
    }

    let canonical = cfg.to_canonical_toml().unwrap();
    assert!(
        canonical.contains("parallel_providers = true"),
        "{canonical}"
    );
    assert_eq!(Config::from_toml_str(&canonical).unwrap(), cfg);

    let out = bin()
        .args(["--print-effective-config", "--parallel-providers"])
        .assert()
        .success();
    let text = String::from_utf8(out.get_output().stdout.clone()).unwrap();
    let printed: Config = toml::from_str(&text).unwrap();
    assert!(printed.runner.parallel_providers, "{text}");
}

#[test]
fn has_explicit_jobs_and_apply_jobs_env_rules() {
    for yes in [
        vec!["-j", "4"],
        vec!["--jobs", "4"],
        vec!["--jobs=4"],
        vec!["-j4"],
        vec!["-j=4"],
        vec!["check", "--", "-j4"],
    ] {
        let owned: Vec<String> = yes.iter().map(|s| s.to_string()).collect();
        assert!(
            has_explicit_jobs(&owned),
            "expected explicit jobs in {yes:?}"
        );
    }
    let no: Vec<String> = ["check", "--json", "--workspace", "--offline"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert!(!has_explicit_jobs(&no));

    let mut cmd = StdCommand::new("cargo");
    apply_jobs_env(&mut cmd, None);
    assert_eq!(env_val(&cmd, "CARGO_BUILD_JOBS"), None);

    cmd.arg("check");
    apply_jobs_env(&mut cmd, Some(4));
    assert_eq!(env_val(&cmd, "CARGO_BUILD_JOBS").as_deref(), Some("4"));

    let mut pre = StdCommand::new("cargo");
    pre.env("CARGO_BUILD_JOBS", "12");
    apply_jobs_env(&mut pre, Some(4));
    assert_eq!(env_val(&pre, "CARGO_BUILD_JOBS").as_deref(), Some("12"));
}

fn assert_builder_jobs(label: &str, cmd: &StdCommand, want_env: Option<&str>) {
    assert_eq!(
        env_val(cmd, "CARGO_BUILD_JOBS"),
        want_env.map(str::to_string),
        "{label} args {:?}",
        cmd.get_args().collect::<Vec<_>>()
    );
}

#[test]
fn command_builders_apply_jobs_env_respecting_explicit_flags() {
    let root = Path::new("/tmp/jobs-builder-test");
    for extra in [
        vec![],
        vec!["-j".to_string(), "7".to_string()],
        vec!["--jobs=9".to_string()],
        vec!["-j3".to_string()],
    ] {
        let explicit = has_explicit_jobs(&extra);
        let want = if explicit { None } else { Some("4") };

        let cov = CoverageProvider::new("cargo-llvm-cov".to_string())
            .with_jobs(Some(4))
            .with_extra_args(extra.clone());
        assert_builder_jobs("coverage", &cov.command_for(root, true), want);

        let dc = DeadCodeProvider::new("-W dead_code".to_string())
            .with_jobs(Some(4))
            .with_extra_args(extra.clone());
        assert_builder_jobs("dead_code", &dc.command_for(root), want);

        let ud = UnusedDepsProvider::new("cargo-machete".to_string())
            .with_jobs(Some(4))
            .with_extra_args(extra.clone());
        assert_builder_jobs("unused_deps", &ud.command_for(root), want);

        let opts = DiffOptions {
            jobs: Some(4),
            extra_args: extra.clone(),
            ..DiffOptions::default()
        };
        assert_builder_jobs("diff_lcov", &diff_coverage_command(&opts), want);

        let default_cov =
            CoverageProvider::new("cargo-llvm-cov".to_string()).with_extra_args(extra);
        assert_builder_jobs("default cov", &default_cov.command_for(root, true), None);
    }

    let via_argv = CoverageProvider::new("cargo-llvm-cov".to_string())
        .with_jobs(Some(4))
        .with_command_argv(Some(vec![
            "cargo".into(),
            "llvm-cov".into(),
            "--jobs".into(),
            "6".into(),
        ]));
    assert_eq!(
        env_val(&via_argv.command_for(root, true), "CARGO_BUILD_JOBS"),
        None
    );
}

#[cfg(unix)]
fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn dead_code_child_env_capture_jobs_precedence() {
    let dir = tempfile::tempdir().unwrap();
    let capture = dir.path().join("jobs.txt");
    let argv_file = dir.path().join("argv.txt");
    let script = write_script(
        dir.path(),
        "fake-dc.sh",
        &format!(
            "#!/bin/sh\nprintf '%s' \"${{CARGO_BUILD_JOBS:-UNSET}}\" > '{}'\nprintf '%s' \"$*\" > '{}'\nexit 0\n",
            capture.display(),
            argv_file.display()
        ),
    );
    let script_toml = script.to_string_lossy().replace('\\', "\\\\");

    let run_case = |extra_args: &str, cli_jobs: Option<&str>, ambient: Option<&str>| -> String {
        let cfg_path = dir.path().join("rustmetrics.toml");
        std::fs::write(
            &cfg_path,
            format!(
                "[providers.dead_code]\nenabled = true\ncommand_argv = ['{script_toml}']\nextra_args = [{extra_args}]\n"
            ),
        )
        .unwrap();
        std::fs::remove_file(&capture).ok();
        let mut cmd = bin();
        cmd.arg(dir.path())
            .args(["--config", cfg_path.to_str().unwrap(), "--format", "json"])
            .args(["--no-coverage", "--no-function-size"])
            .env_remove("CARGO_BUILD_JOBS");
        if let Some(j) = cli_jobs {
            cmd.args(["--jobs", j]);
        }
        if let Some(a) = ambient {
            cmd.env("CARGO_BUILD_JOBS", a);
        }
        cmd.assert().success();
        std::fs::read_to_string(&capture).unwrap()
    };

    assert_eq!(run_case("", Some("4"), None), "4");
    assert_eq!(run_case("", Some("6"), Some("15")), "6");
    assert_eq!(run_case("\"-j\", \"7\"", Some("4"), Some("15")), "15");
    assert_eq!(run_case("\"--jobs=9\"", Some("4"), None), "UNSET");
    assert_eq!(run_case("", None, Some("15")), "15");
    assert_eq!(run_case("", None, None), "UNSET");
    assert!(std::fs::read_to_string(&argv_file)
        .unwrap()
        .contains("--workspace"));
}

#[cfg(unix)]
#[test]
fn coverage_and_diff_lcov_child_env_capture_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let capture = dir.path().join("cov-jobs.txt");
    let script = write_script(
        dir.path(),
        "fake-cov.sh",
        &format!(
            "#!/bin/sh\nprintf '%s' \"${{CARGO_BUILD_JOBS:-UNSET}}\" >> '{}'\nprintf '\\n' >> '{}'\nprintf '{{\"data\":[{{\"totals\":{{\"lines\":{{\"count\":10,\"covered\":9,\"percent\":90.0}}}}}}]}}'\n",
            capture.display(),
            capture.display()
        ),
    );
    let cov = CoverageProvider::new(script.to_string_lossy().into_owned())
        .with_branch_flag(false)
        .with_jobs(Some(4));
    let out = run_command_with_timeout(
        &mut cov.command_for(dir.path(), false),
        "fake-cov",
        "coverage",
        10,
    )
    .unwrap();
    assert!(out.status.success());
    assert_eq!(std::fs::read_to_string(&capture).unwrap(), "4\n");

    // Standalone diff LCOV command path also receives CARGO_BUILD_JOBS.
    let diff_script = write_script(
        dir.path(),
        "fake-diff-cov.sh",
        &format!(
            "#!/bin/sh\nprintf '%s' \"${{CARGO_BUILD_JOBS:-UNSET}}\" > '{}'\nprintf 'SF:src/lib.rs\\nDA:1,1\\nend_of_record\\n'\n",
            capture.display()
        ),
    );
    let opts = DiffOptions {
        coverage_command: diff_script.to_string_lossy().into_owned(),
        jobs: Some(3),
        quiet: true,
        ..DiffOptions::default()
    };
    let mut dcmd = diff_coverage_command(&opts);
    let dout = run_command_with_timeout(&mut dcmd, "diff-cov", "diff_coverage", 10).unwrap();
    assert!(dout.status.success());
    assert_eq!(std::fs::read_to_string(&capture).unwrap(), "3");
}

struct SleepingOkProvider {
    name: &'static str,
    sleep_ms: u64,
    output_kind: u8,
}

impl MetricProvider for SleepingOkProvider {
    fn name(&self) -> &'static str {
        self.name
    }

    fn collect(&self, _crate_root: &Path) -> Result<ProviderOutput, MetricError> {
        std::thread::sleep(Duration::from_millis(self.sleep_ms));
        if self.output_kind == 0 {
            Ok(ProviderOutput::Coverage(CoverageSummary {
                line_rate: 0.85,
                branch_rate: None,
                function_rate: None,
                lines_covered: 85,
                lines_total: 100,
            }))
        } else {
            Ok(ProviderOutput::DeadCode(vec![DeadCodeItem {
                file: PathBuf::from("src/lib.rs"),
                name: format!("dead_{}", self.name),
                item_kind: "function".to_string(),
                line: 7,
                column: 1,
            }]))
        }
    }
}

fn sleeping_runner(parallel: bool, meta: bool) -> LibRunner {
    let mut config = Config::default();
    config.runner.parallel_providers = parallel;
    config.thresholds.min_line_coverage = Some(0.5);
    config.thresholds.max_dead_code_items = Some(5);
    let mut args = Args::parse_from(["rustmetrics", ".", "--meta"]);
    args.meta = meta;
    let mut runner = Runner::new(config, args);
    runner.providers = vec![
        Arc::new(SleepingOkProvider {
            name: "coverage",
            sleep_ms: 200,
            output_kind: 0,
        }),
        Arc::new(SleepingOkProvider {
            name: "dead_code",
            sleep_ms: 200,
            output_kind: 1,
        }),
    ];
    runner
}

#[test]
fn parallel_sleeping_providers_wall_time_and_identical_report() {
    let seq_runner = sleeping_runner(false, false);
    let t0 = Instant::now();
    let seq_report = seq_runner.run().unwrap();
    let seq_ms = t0.elapsed().as_millis();

    let par_runner = sleeping_runner(true, false);
    let t1 = Instant::now();
    let par_report = par_runner.run().unwrap();
    let par_ms = t1.elapsed().as_millis();
    eprintln!("D3 parallel measurement: sequential={seq_ms}ms parallel={par_ms}ms");

    assert!(
        seq_ms >= 380,
        "sequential two 200ms sleeps too fast: {seq_ms}ms"
    );
    assert!(
        par_ms < 350,
        "parallel two 200ms sleeps too slow: {par_ms}ms"
    );
    assert_eq!(
        serde_json::to_string_pretty(&seq_report).unwrap(),
        serde_json::to_string_pretty(&par_report).unwrap(),
        "sequential and parallel Report JSON must be identical without --timings"
    );

    let seq_meta = sleeping_runner(false, true).run().unwrap();
    let par_meta = sleeping_runner(true, true).run().unwrap();
    assert!(seq_meta.meta.as_ref().unwrap().timings_ms.is_none());
    assert_eq!(seq_meta, par_meta);
}

struct FailingSleepProvider {
    name: &'static str,
    sleep_ms: u64,
    command_label: &'static str,
}

impl MetricProvider for FailingSleepProvider {
    fn name(&self) -> &'static str {
        self.name
    }

    fn collect(&self, _crate_root: &Path) -> Result<ProviderOutput, MetricError> {
        std::thread::sleep(Duration::from_millis(self.sleep_ms));
        Err(MetricError::CommandExit {
            command: self.command_label.to_string(),
            status: 101,
            stderr: format!("{} failed", self.command_label),
        })
    }
}

fn failing_runner(parallel: bool, partial: bool) -> LibRunner {
    let mut config = Config::default();
    config.runner.parallel_providers = parallel;
    config.runner.partial_on_error = partial;
    config.thresholds.min_line_coverage = Some(0.9);
    config.thresholds.max_dead_code_items = Some(0);
    let args = Args::parse_from(["rustmetrics", "."]);
    let mut runner = Runner::new(config, args);
    runner.providers = vec![
        Arc::new(FailingSleepProvider {
            name: "coverage",
            sleep_ms: 120,
            command_label: "slow-first-cmd",
        }),
        Arc::new(FailingSleepProvider {
            name: "dead_code",
            sleep_ms: 10,
            command_label: "fast-second-cmd",
        }),
    ];
    runner
}

#[test]
fn parallel_fail_fast_reports_first_registered_error_deterministically() {
    for parallel in [false, true] {
        let err = failing_runner(parallel, false)
            .run()
            .expect_err("both providers fail, run must fail fast");
        let text = format!("{err:#}");
        assert!(text.contains("provider coverage failed"), "{text}");
        assert!(text.contains("slow-first-cmd"), "{text}");
        assert!(!text.contains("fast-second-cmd"), "{text}");
    }
}

#[test]
fn parallel_partial_errors_and_violations_order_identical_to_sequential() {
    let seq = failing_runner(false, true).run().unwrap();
    let par = failing_runner(true, true).run().unwrap();
    assert_eq!(seq.errors.len(), 2);
    assert_eq!(seq.errors[0].provider, "coverage");
    assert_eq!(seq.errors[1].provider, "dead_code");
    assert!(!seq.errors[0].affected_thresholds.is_empty());
    assert_eq!(
        serde_json::to_string_pretty(&seq).unwrap(),
        serde_json::to_string_pretty(&par).unwrap(),
        "partial errors and threshold_violations must serialize identically in both modes"
    );
}

struct PanicProvider;

impl MetricProvider for PanicProvider {
    fn name(&self) -> &'static str {
        "coverage"
    }

    fn collect(&self, _crate_root: &Path) -> Result<ProviderOutput, MetricError> {
        panic!("simulated worker panic");
    }
}

#[test]
fn parallel_panicking_worker_converts_to_metric_error_not_process_panic() {
    let mut config = Config::default();
    config.runner.parallel_providers = true;
    config.runner.partial_on_error = true;
    let args = Args::parse_from(["rustmetrics", "."]);
    let mut runner = Runner::new(config.clone(), args.clone());
    runner.providers = vec![
        Arc::new(PanicProvider),
        Arc::new(SleepingOkProvider {
            name: "function_size",
            sleep_ms: 0,
            output_kind: 1,
        }),
    ];
    let report = runner.run().expect("partial mode survives worker panic");
    assert_eq!(report.errors.len(), 1);
    assert_eq!(report.errors[0].provider, "coverage");
    assert_eq!(report.errors[0].kind, "execution_failed");
    assert_eq!(report.dead_code.len(), 1);

    config.runner.partial_on_error = false;
    let mut ff_runner = Runner::new(config, args);
    ff_runner.providers = runner.providers.clone();
    let err = ff_runner.run().expect_err("fail-fast turns panic into Err");
    assert!(format!("{err:#}").contains("provider coverage failed"));
}

#[cfg(unix)]
fn setup_fake_dc_crate() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "pub fn one() -> usize {\n    1\n}\npub fn two() -> usize {\n    2\n}\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.path().join("fake-dc.sh");
        std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            dir.path().join("rustmetrics.toml"),
            format!(
                "[providers.coverage]\nenabled = false\n[providers.dead_code]\nenabled = true\ncommand_argv = ['{}']\n",
                script.to_string_lossy()
            ),
        )
        .unwrap();
    }
    dir
}

#[cfg(unix)]
#[test]
fn binary_json_byte_identical_across_sequential_and_parallel_without_timings() {
    let crate_dir = setup_fake_dc_crate();
    let run = |extra: &[&str]| -> Vec<u8> {
        let out = bin()
            .arg(crate_dir.path())
            .args(["--format", "json", "--no-coverage", "-q"])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    let seq1 = run(&[]);
    let seq2 = run(&[]);
    let par1 = run(&["--parallel-providers"]);
    let par2 = run(&["--parallel-providers"]);
    assert_eq!(seq1, seq2, "two sequential runs must be byte-identical");
    assert_eq!(
        seq1, par1,
        "sequential and parallel JSON must be byte-identical"
    );
    assert_eq!(par1, par2, "two parallel runs must be byte-identical");

    let meta_seq = run(&["--meta"]);
    let meta_par = run(&["--meta", "--parallel-providers"]);
    assert_eq!(
        meta_seq, meta_par,
        "--meta without --timings byte-identical"
    );
    let v: serde_json::Value = serde_json::from_slice(&meta_seq).unwrap();
    assert!(v["meta"]["timings_ms"].is_null());
}

#[cfg(unix)]
#[test]
fn timings_stderr_summary_and_stdout_json_and_non_gating() {
    let crate_dir = setup_fake_dc_crate();
    for parallel in [false, true] {
        let mut args = vec!["--format", "json", "--no-coverage", "--timings"];
        if parallel {
            args.push("--parallel-providers");
        }
        let out = bin().arg(crate_dir.path()).args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(v["meta"]["timings_ms"]["function_size"].is_u64());
        assert!(v["meta"]["timings_ms"]["dead_code"].is_u64());

        let stderr = String::from_utf8(out.stderr).unwrap();
        let timing_lines: Vec<&str> = stderr
            .lines()
            .filter(|l| l.starts_with("timing: "))
            .collect();
        assert_eq!(timing_lines.len(), 1, "expected one timing line: {stderr}");
        let line = timing_lines[0];
        assert!(line.contains("function_size="), "{line}");
        assert!(line.contains("dead_code="), "{line}");
        assert!(line.contains("wall="), "{line}");
        if parallel {
            assert!(line.contains("(parallel wall="), "{line}");
        } else {
            assert!(line.contains("(sequential wall="), "{line}");
        }

        // -q suppresses the stderr timing summary without dropping meta.timings_ms.
        let quiet = bin()
            .arg(crate_dir.path())
            .args(["--format", "json", "--no-coverage", "--timings", "-q"])
            .output()
            .unwrap();
        assert!(
            quiet.stderr.is_empty(),
            "quiet stderr not empty: {:?}",
            quiet.stderr
        );
        let qv: serde_json::Value = serde_json::from_slice(&quiet.stdout).unwrap();
        assert!(qv["meta"]["timings_ms"]["function_size"].is_u64());
    }

    // Timings NEVER gate thresholds: identical violations and exit 1 with/without --timings.
    let cfg_path = crate_dir.path().join("gate.toml");
    std::fs::write(
        &cfg_path,
        format!(
            "{}\n[thresholds]\nmax_function_lines = 1\n",
            std::fs::read_to_string(crate_dir.path().join("rustmetrics.toml")).unwrap()
        ),
    )
    .unwrap();
    let run_gate = |extra: &[&str]| -> (Option<i32>, serde_json::Value) {
        let out = bin()
            .arg(crate_dir.path())
            .args([
                "--config",
                cfg_path.to_str().unwrap(),
                "--format",
                "json",
                "--no-coverage",
            ])
            .args(extra)
            .output()
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        (out.status.code(), v["threshold_violations"].clone())
    };
    let (plain_code, plain_viol) = run_gate(&["-q"]);
    let (timed_code, timed_viol) = run_gate(&["--timings", "-q"]);
    assert_eq!(plain_code, Some(1));
    assert_eq!(timed_code, plain_code);
    assert_eq!(timed_viol, plain_viol);
    assert!(!plain_viol.as_array().unwrap().is_empty());
}
