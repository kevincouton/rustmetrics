use clap::Parser;
use rustmetrics::cli::Args;
use rustmetrics::config::Config;
use rustmetrics::diff::collect as collect_diff;
use rustmetrics::model::{DiffCoverage, Report, UnusedDependency};
use rustmetrics::providers::unused_deps::UnusedDepsProvider;
use rustmetrics::providers::{MetricError, MetricProvider, ProviderOutput};
use rustmetrics::reporter::reporter_for;
use rustmetrics::runner::Runner;
use std::path::Path;
use std::process::Command;

fn write_script(dir: &Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p.to_string_lossy().to_string()
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?} failed");
}

fn init_repo_with_change(dir: &Path) -> String {
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/a.rs"), "fn a() {\n    1;\n}\n").unwrap();
    git(dir, &["add", "src/a.rs"]);
    git(dir, &["commit", "-q", "-m", "init"]);
    std::fs::write(dir.join("src/a.rs"), "fn a() {\n    2;\n    3;\n}\n").unwrap();

    let lcov = format!(
        "SF:{}/src/a.rs\nDA:1,1\nDA:2,1\nDA:3,0\nend_of_record\n",
        dir.display()
    );
    write_script(
        dir,
        "fake-cov.sh",
        &format!("#!/bin/sh\ncat <<'EOF'\n{lcov}EOF\n"),
    )
}

#[test]
fn diff_collect_runs_git_diff_and_custom_coverage_command() {
    let dir = tempfile::tempdir().unwrap();
    let script = init_repo_with_change(dir.path());
    let dc = collect_diff(dir.path(), "HEAD", &script).unwrap();
    assert_eq!(dc.lines_changed, 2);
    assert_eq!(dc.lines_covered, 1);
    assert!((dc.line_rate - 0.5).abs() < 1e-9);
}

#[test]
fn diff_collect_reports_git_and_tool_failures() {
    let dir = tempfile::tempdir().unwrap();
    let script = init_repo_with_change(dir.path());
    let err = collect_diff(dir.path(), "no-such-ref", &script).unwrap_err();
    assert!(err.to_string().contains("git diff against"));

    let fail_script = write_script(dir.path(), "fail.sh", "#!/bin/sh\necho bad >&2\nexit 3\n");
    let err2 = collect_diff(dir.path(), "HEAD", &fail_script).unwrap_err();
    assert!(err2.to_string().contains("exited with"));
}

#[test]
fn unused_deps_provider_error_and_exit_one_paths() {
    let dir = tempfile::tempdir().unwrap();
    let missing = UnusedDepsProvider::new("definitely-missing-machete-xyz".to_string());
    assert!(matches!(
        MetricProvider::collect(&missing, dir.path()),
        Err(MetricError::ToolNotFound { .. })
    ));

    let fail_cmd = write_script(
        dir.path(),
        "machete-fail.sh",
        "#!/bin/sh\necho boom >&2\nexit 2\n",
    );
    let failing = UnusedDepsProvider::new(fail_cmd);
    match MetricProvider::collect(&failing, dir.path()) {
        Err(MetricError::CommandExit { status, stderr, .. }) => {
            assert_eq!(status, 2);
            assert!(stderr.contains("boom"));
        }
        other => panic!("expected CommandExit, got {other:?}"),
    }

    let json_script = write_script(
        dir.path(),
        "machete-json.sh",
        "#!/bin/sh\necho '{\"crates\":[{\"package_name\":\"p\",\"manifest_path\":\"Cargo.toml\",\"unused\":[\"x\"]}]}'\nexit 1\n",
    );
    let ok_prov = UnusedDepsProvider::new(json_script);
    match MetricProvider::collect(&ok_prov, dir.path()).unwrap() {
        ProviderOutput::UnusedDeps(items) => {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].name, "x");
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn reporters_render_diff_coverage_and_unused_deps_safely() {
    let mut report = Report::new("demo".into());
    report.diff_coverage = Some(DiffCoverage {
        base_ref: "origin/main".into(),
        lines_changed: 10,
        lines_covered: 8,
        line_rate: 0.8,
    });
    report.unused_deps.push(UnusedDependency {
        manifest_path: "Cargo.toml".into(),
        package_name: "demo".into(),
        name: "<bad-dep>".into(),
    });

    let human = reporter_for("human").render(&report);
    assert!(human.contains("Diff coverage vs origin/main: 80.0% (8 / 10 changed lines)"));
    assert!(human.contains("<bad-dep>"));

    let md = reporter_for("markdown").render(&report);
    assert!(md.contains(
        "| Diff line coverage vs `origin/main` | 80.0% | 8 / 10 changed executable lines |"
    ));
    assert!(md.contains("### Unused dependencies"));

    let html = reporter_for("html").render(&report);
    assert!(html.contains("Diff coverage (origin/main)"));
    assert!(html.contains("&lt;bad-dep&gt;"));
    assert!(!html.contains("__UNUSED_DEPS_SECTION__"));

    let sarif = reporter_for("sarif").render(&report);
    let v: serde_json::Value = serde_json::from_str(&sarif).unwrap();
    let results = v["runs"][0]["results"].as_array().unwrap();
    assert!(results.iter().any(|r| r["ruleId"] == "unused_deps"));

    let empty_html = reporter_for("html").render(&Report::new("demo".into()));
    assert!(!empty_html.contains("Unused dependencies ("));
    assert!(!empty_html.contains("Diff coverage"));
}

#[test]
fn runner_attaches_diff_coverage_when_diff_base_flag_set() {
    let dir = tempfile::tempdir().unwrap();
    let script = init_repo_with_change(dir.path());
    let mut config = Config::default();
    config.providers.coverage.command = script;
    config.thresholds.min_diff_coverage = Some(0.6);
    let args = Args::parse_from([
        "rustmetrics",
        "--no-coverage",
        "--no-dead-code",
        "--no-function-size",
        "--diff-base",
        "HEAD",
        dir.path().to_str().unwrap(),
    ]);
    let runner = Runner::new(config, args);
    let report = runner.run().unwrap();
    assert!(report.diff_coverage.is_some());
    assert!(report
        .threshold_violations
        .iter()
        .any(|v| v.threshold == "min_diff_coverage"));
}
