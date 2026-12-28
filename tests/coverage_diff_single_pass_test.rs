//! Integration tests for #48 single-pass coverage/diff, `--coverage-report`,
//! `--keep-coverage-artifacts`, `meta.coverage_invocations`, and #49 diff modes.

use assert_cmd::Command;
use rustmetrics::config::{Config, DiffMode};
use rustmetrics::diff::{
    collect_added_lines, collect_from_line_hits, compute_from_texts, DiffOptions, LineHitMap,
};
use rustmetrics::providers::coverage::CoverageProvider;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

const NESTED_ENV_KEYS: &[&str] = &[
    "RUSTC_WRAPPER",
    "CARGO_LLVM_COV",
    "LLVM_PROFILE_FILE",
    "CARGO_TARGET_DIR",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GITHUB_BASE_REF",
];

fn clean_cmd(cmd: &mut Command) {
    for key in NESTED_ENV_KEYS {
        cmd.env_remove(key);
    }
}

fn clean_std(cmd: &mut StdCommand) {
    for key in NESTED_ENV_KEYS {
        cmd.env_remove(key);
    }
}

fn bin_in(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
    cmd.current_dir(dir);
    clean_cmd(&mut cmd);
    cmd
}

fn git(dir: &Path, args: &[&str]) {
    let mut cmd = StdCommand::new("git");
    cmd.args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "D1 Test")
        .env("GIT_AUTHOR_EMAIL", "d1@example.com")
        .env("GIT_COMMITTER_NAME", "D1 Test")
        .env("GIT_COMMITTER_EMAIL", "d1@example.com")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    clean_std(&mut cmd);
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn git_stdout(dir: &Path, args: &[&str]) -> String {
    let mut cmd = StdCommand::new("git");
    cmd.args(args).current_dir(dir);
    clean_std(&mut cmd);
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8(out.stdout).unwrap()
}

#[cfg(unix)]
fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn fixture_lib_src() -> &'static str {
    r#"pub fn base(x: u32) -> u32 {
    x + 1
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    #[test]
    fn smoke() {
        assert_eq!(super::base(1), 2);
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("target/rm_test_exec.log")
            .unwrap();
        writeln!(f, "run").unwrap();
    }
}
"#
}

fn fixture_lib_changed_src() -> String {
    let mut src = fixture_lib_src().replace(
        "        assert_eq!(super::base(1), 2);",
        "        assert_eq!(super::base(1), 2);\n        assert_eq!(super::added_covered(1), 3);",
    );
    src.insert_str(
        "pub fn base(x: u32) -> u32 {\n    x + 1\n}\n".len(),
        "\npub fn added_covered(x: u32) -> u32 {\n    x + 2\n}\n\npub fn added_uncovered(x: u32) -> u32 {\n    x + 99\n}\n",
    );
    src
}

fn write_cov_crate(dir: &Path) -> PathBuf {
    let crate_dir = dir.join("crate");
    std::fs::create_dir_all(crate_dir.join("src")).unwrap();
    std::fs::create_dir_all(crate_dir.join("target")).unwrap();
    std::fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = \"d1-cov-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n",
    )
    .unwrap();
    std::fs::write(crate_dir.join("src/lib.rs"), fixture_lib_src()).unwrap();
    std::fs::write(
        crate_dir.join(".gitignore"),
        "/target/\n*.toml.tmp\n/rustmetrics.toml\n/live.toml\n/strict.toml\n/pass.toml\n",
    )
    .unwrap();
    git(&crate_dir, &["init", "-q", "-b", "main"]);
    git(
        &crate_dir,
        &["add", "Cargo.toml", ".gitignore", "src/lib.rs"],
    );
    git(&crate_dir, &["commit", "-q", "-m", "base"]);
    std::fs::write(crate_dir.join("src/lib.rs"), fixture_lib_changed_src()).unwrap();
    crate_dir
}

fn exec_marker_count(crate_dir: &Path) -> usize {
    std::fs::read_to_string(crate_dir.join("target/rm_test_exec.log"))
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

fn write_toml(crate_dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = crate_dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

#[cfg(unix)]
#[test]
fn wrapper_counter_proves_single_coverage_pass_and_single_test_execution() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = write_cov_crate(dir.path());
    let count_file = dir.path().join("wrapper-calls.log");
    let wrapper = write_script(
        dir.path(),
        "cov-wrapper.sh",
        &format!(
            "#!/bin/sh\nprintf 'call\\n' >> '{}'\nexec cargo llvm-cov \"$@\"\n",
            count_file.display()
        ),
    );
    let cfg = write_toml(
        &crate_dir,
        "live.toml",
        &format!(
            "diff_base = \"HEAD\"\n\n[providers.coverage]\nenabled = true\ncommand = '{}'\nbranch = false\n\n[thresholds]\nmin_line_coverage = 0.0\n",
            wrapper.display()
        ),
    );
    let out = bin_in(dir.path())
        .arg(&crate_dir)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--meta",
            "--timings",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let wrapper_calls = std::fs::read_to_string(&count_file)
        .unwrap()
        .lines()
        .count();
    assert_eq!(
        wrapper_calls, 1,
        "coverage wrapper must be invoked once: {v}"
    );
    assert_eq!(
        exec_marker_count(&crate_dir),
        1,
        "tests must execute exactly once for whole + diff coverage"
    );
    assert_eq!(v["meta"]["coverage_invocations"], 1);
    assert!(v["meta"]["timings_ms"]["coverage"].is_u64());
    assert!(v["meta"]["timings_ms"]["diff_coverage"].is_u64());
    let dc = &v["diff_coverage"];
    assert_eq!(dc["base_ref"], "HEAD");
    assert!(dc["lines_changed"].as_u64().unwrap() >= 2, "{dc}");
    let changed = dc["lines_changed"].as_u64().unwrap();
    let covered = dc["lines_covered"].as_u64().unwrap();
    assert!(
        covered > 0 && covered < changed,
        "expected partial diff coverage: {dc}"
    );
    assert!(v["coverage"]["line_rate"].as_f64().unwrap() > 0.0);
}

#[cfg(unix)]
#[test]
fn coverage_report_replay_matches_live_zero_cargo_and_lcov_da_parity() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = write_cov_crate(dir.path());
    let cfg = write_toml(
        &crate_dir,
        "live.toml",
        "[providers.coverage]\nenabled = true\nbranch = false\n\n[thresholds]\nmin_line_coverage = 0.0\n",
    );
    let mut live_cmd = bin_in(&crate_dir);
    live_cmd.arg(&crate_dir).args([
        "--config",
        cfg.to_str().unwrap(),
        "--no-dead-code",
        "--no-function-size",
        "--diff-base",
        "HEAD",
        "--keep-coverage-artifacts",
        "--meta",
        "--timings",
        "--offline",
        "--format",
        "json",
    ]);
    let live_out = live_cmd.output().unwrap();
    assert_eq!(
        live_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&live_out.stderr)
    );
    let live: Value = serde_json::from_slice(&live_out.stdout).unwrap();
    assert_eq!(live["meta"]["coverage_invocations"], 1);

    let artifact = crate_dir.join("target/rustmetrics-coverage/llvm-cov.json");
    assert!(
        artifact.is_file(),
        "artifact must exist at {}",
        artifact.display()
    );
    let artifact_json: Value = serde_json::from_slice(&std::fs::read(&artifact).unwrap()).unwrap();
    assert!(artifact_json["data"][0]["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["segments"].as_array().is_some_and(|s| !s.is_empty())));

    // LCOV export from existing profdata (no test re-run) proves segment line table == DA.
    let lcov_path = dir.path().join("same-pass.lcov");
    let mut lcov_cmd = StdCommand::new("cargo");
    lcov_cmd
        .args(["llvm-cov", "report", "--lcov", "--offline", "--output-path"])
        .arg(&lcov_path)
        .current_dir(&crate_dir);
    clean_std(&mut lcov_cmd);
    let lcov_out = lcov_cmd.output().unwrap();
    assert!(
        lcov_out.status.success(),
        "llvm-cov report failed: {}",
        String::from_utf8_lossy(&lcov_out.stderr)
    );
    assert_eq!(
        exec_marker_count(&crate_dir),
        1,
        "report must not re-run tests"
    );
    let diff_text = git_stdout(
        &crate_dir,
        &[
            "-c",
            "core.quotePath=false",
            "diff",
            "--unified=0",
            "HEAD",
            "--",
            "*.rs",
        ],
    );
    let lcov_text = std::fs::read_to_string(&lcov_path).unwrap();
    let dc_lcov = compute_from_texts("HEAD", &diff_text, &lcov_text);
    assert_eq!(
        dc_lcov.lines_changed,
        live["diff_coverage"]["lines_changed"].as_u64().unwrap(),
        "segment line hits vs LCOV DA changed-line mismatch"
    );
    assert_eq!(
        dc_lcov.lines_covered,
        live["diff_coverage"]["lines_covered"].as_u64().unwrap(),
        "segment line hits vs LCOV DA covered-line mismatch"
    );

    // Replay from artifact with a fake `cargo` on PATH that fails if spawned at all.
    let spy_dir = dir.path().join("spy-bin");
    std::fs::create_dir_all(&spy_dir).unwrap();
    let spy_log = dir.path().join("spy-cargo-called.log");
    write_script(
        &spy_dir,
        "cargo",
        &format!(
            "#!/bin/sh\nprintf 'called\\n' >> '{}'\nexit 99\n",
            spy_log.display()
        ),
    );
    let orig_path = std::env::var("PATH").unwrap_or_default();
    let mut replay_cmd = bin_in(&crate_dir);
    replay_cmd
        .arg(&crate_dir)
        .args([
            "--coverage-report",
            artifact.to_str().unwrap(),
            "--diff-base",
            "HEAD",
            "--no-dead-code",
            "--no-function-size",
            "--meta",
            "--timings",
            "--format",
            "json",
        ])
        .env("PATH", format!("{}:{orig_path}", spy_dir.display()));
    let replay_out = replay_cmd.output().unwrap();
    assert_eq!(
        replay_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&replay_out.stderr)
    );
    assert!(
        !spy_log.exists(),
        "zero cargo subprocesses may be spawned on artifact replay"
    );
    let replay: Value = serde_json::from_slice(&replay_out.stdout).unwrap();
    assert_eq!(replay["coverage"], live["coverage"]);
    assert_eq!(replay["diff_coverage"], live["diff_coverage"]);
    assert_eq!(replay["meta"]["coverage_invocations"], 0);

    // Segment-derived LineHitMap from artifact via public loader also matches LCOV DA counts.
    let line_hits = CoverageProvider::line_hits_from_report(&artifact, &crate_dir)
        .unwrap()
        .unwrap();
    let added = collect_added_lines(&crate_dir, "HEAD", &DiffOptions::default()).unwrap();
    let dc_hits = rustmetrics::diff::compute_from_line_hits("HEAD", &added, &line_hits);
    assert_eq!(dc_hits.lines_changed, dc_lcov.lines_changed);
    assert_eq!(dc_hits.lines_covered, dc_lcov.lines_covered);
}

#[cfg(unix)]
#[test]
fn coverage_report_summary_only_missing_invalid_and_custom_command_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let summary = write_toml(
        root,
        "summary.json",
        r#"{"data":[{"totals":{"lines":{"count":10,"covered":9,"percent":90.0}}}]}"#,
    );
    let summary_str = summary.to_str().unwrap();
    // Diff ref `HEAD` below must pass M-2 preflight (valid git commit).
    plain_git_repo(root);
    write_plain_and_commit(root, "tracked.txt", "base\n", "base");

    let ok_out = bin_in(root)
        .args([
            "--coverage-report",
            summary_str,
            "--no-dead-code",
            "--no-function-size",
        ])
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert_eq!(
        ok_out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    let ok_json: Value = serde_json::from_slice(&ok_out.stdout).unwrap();
    assert_eq!(ok_json["coverage"]["lines_covered"], 9);
    assert_eq!(ok_json["meta"], Value::Null);

    // Summary-only + diff: never spawns a hidden pass; exit 3 standard, 1 legacy.
    for (extra, expected_code) in [
        (Vec::<&str>::new(), 3),
        (vec!["--exit-code-mode", "legacy"], 1),
    ] {
        let mut c = bin_in(root);
        c.args([
            "--coverage-report",
            summary_str,
            "--diff-base",
            "HEAD",
            "--no-dead-code",
            "--no-function-size",
            "--meta",
            "--format",
            "json",
        ])
        .args(&extra);
        let out = c.output().unwrap();
        assert_eq!(out.status.code(), Some(expected_code), "{extra:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("summary-only") && stderr.contains("segments"),
            "{stderr}"
        );
    }

    // Partial mode with summary-only artifact: parse_failed error, min_diff_coverage unevaluated.
    let pcfg = write_toml(
        root,
        "partial.toml",
        "[thresholds]\nmin_diff_coverage = 0.8\n",
    );
    let p_out = bin_in(root)
        .args([
            "--coverage-report",
            summary_str,
            "--diff-base",
            "HEAD",
            "--partial-on-error",
            "--meta",
            "--config",
            pcfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        p_out.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&p_out.stderr)
    );
    let pv: Value = serde_json::from_slice(&p_out.stdout).unwrap();
    assert_eq!(pv["errors"][0]["kind"], "parse_failed");
    assert_eq!(pv["errors"][0]["tool"], "coverage artifact");
    assert_eq!(
        pv["errors"][0]["affected_thresholds"],
        serde_json::json!(["min_diff_coverage"])
    );
    assert!(pv["threshold_violations"].as_array().unwrap().is_empty());
    assert!(pv["diff_coverage"].is_null());
    assert_eq!(pv["meta"]["coverage_invocations"], 0);

    for bad_name in ["missing-d1.json", "invalid-d1.json"] {
        let bad_path = root.join(bad_name);
        if bad_name.starts_with("invalid") {
            std::fs::write(&bad_path, "{not json").unwrap();
        }
        let out = bin_in(root)
            .args([
                "--coverage-report",
                bad_path.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(3));
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(bad_name),
            "stderr must name artifact path: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Custom command / command_argv conflict exits 2 (1 legacy) before any spawn, even --check-config.
    let sentinel = root.join("custom-ran.marker");
    let custom = write_script(
        root,
        "custom-cov.sh",
        &format!("#!/bin/sh\ntouch '{}'\nexit 0\n", sentinel.display()),
    );
    let cc_toml = format!(
        "[providers.coverage]\nenabled = true\ncommand = '{}'\n",
        custom.display()
    );
    for cov_section in [
        cc_toml,
        format!(
            "[providers.coverage]\nenabled = true\ncommand_argv = ['{}']\n",
            custom.display()
        ),
    ] {
        let cpath = write_toml(root, "conflict.toml", &cov_section);
        for check_only in [false, true] {
            for (mode_args, expected_code) in [
                (Vec::<&str>::new(), 2),
                (vec!["--exit-code-mode", "legacy"], 1),
            ] {
                let mut c = bin_in(root);
                c.args([
                    "--config",
                    cpath.to_str().unwrap(),
                    "--coverage-report",
                    summary_str,
                ]);
                if check_only {
                    c.arg("--check-config");
                }
                c.args(&mode_args);
                let out = c.output().unwrap();
                assert_eq!(
                    out.status.code(),
                    Some(expected_code),
                    "expected {expected_code}: stderr must contain cannot be combined"
                );
                assert!(
                    String::from_utf8_lossy(&out.stderr).contains("cannot be combined"),
                    "expected preflight conflict message, got: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
                assert!(!sentinel.exists(), "custom command must never be spawned");
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn partial_coverage_failure_with_diff_skips_second_pass_and_unevaluates() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = write_cov_crate(dir.path());
    let calls = dir.path().join("fail-calls.log");
    let script = write_script(
        dir.path(),
        "fail-cov.sh",
        &format!(
            "#!/bin/sh\nprintf 'x\\n' >> '{}'\nexit 7\n",
            calls.display()
        ),
    );
    let cfg = write_toml(
        &crate_dir,
        "live.toml",
        &format!(
            "[providers.coverage]\nenabled = true\ncommand = '{}'\nbranch = false\n\n[thresholds]\nmin_line_coverage = 0.8\nmin_diff_coverage = 0.8\n",
            script.display()
        ),
    );
    let out = bin_in(&crate_dir)
        .arg(&crate_dir)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--diff-base",
            "HEAD",
            "--partial-on-error",
            "--no-dead-code",
            "--no-function-size",
            "--meta",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(3),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let call_count = std::fs::read_to_string(&calls).unwrap().lines().count();
    assert_eq!(
        call_count, 1,
        "coverage failure must not trigger a second diff pass"
    );
    assert_eq!(v["errors"].as_array().unwrap().len(), 1);
    let aff = v["errors"][0]["affected_thresholds"].as_array().unwrap();
    assert!(aff.iter().any(|k| k == "min_diff_coverage"), "{aff:?}");
    assert!(aff.iter().any(|k| k == "min_line_coverage"), "{aff:?}");
    assert!(v["threshold_violations"].as_array().unwrap().is_empty());
    assert!(v["diff_coverage"].is_null());
    assert_eq!(v["meta"]["coverage_invocations"], 1);
}

#[cfg(unix)]
#[test]
fn min_diff_coverage_threshold_exit_1_and_bad_ref_exit_codes_across_modes() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = write_cov_crate(dir.path());
    let cfg_low = write_toml(
        &crate_dir,
        "pass.toml",
        "[providers.coverage]\nenabled = true\nbranch = false\n\n[thresholds]\nmin_diff_coverage = 0.0\nmin_line_coverage = 0.0\n",
    );
    let out1 = bin_in(&crate_dir)
        .arg(&crate_dir)
        .args([
            "--config",
            cfg_low.to_str().unwrap(),
            "--diff-base",
            "HEAD",
            "--no-dead-code",
            "--no-function-size",
            "--keep-coverage-artifacts",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out1.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out1.stderr)
    );
    let artifact = crate_dir.join("target/rustmetrics-coverage/llvm-cov.json");
    let cfg_high = write_toml(
        &crate_dir,
        "strict.toml",
        "[thresholds]\nmin_diff_coverage = 0.999999\n",
    );
    // Replay artifact so gate check spawns zero coverage subprocesses; also exercise merge-base flag.
    for extra in [
        Vec::<&str>::new(),
        vec!["--diff-merge-base"],
        vec!["--diff-mode", "merge-base"],
    ] {
        let mut c = bin_in(&crate_dir);
        c.args([
            "--config",
            cfg_high.to_str().unwrap(),
            "--coverage-report",
            artifact.to_str().unwrap(),
            "--diff-base",
            "HEAD",
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
        ])
        .args(&extra);
        let out = c.output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(1),
            "extra {extra:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let names: Vec<&str> = v["threshold_violations"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|x| x["threshold"].as_str())
            .collect();
        assert_eq!(names, vec!["min_diff_coverage"]);
    }

    // Bad base ref with merge-base flag and TOML diff_mode: exit 3 std / 1 legacy, names ref.
    let bad_ref = "refs/heads/no-such-d1-ref-xyz";
    for (mode_flags, cfg_extra, expected_code) in [
        (vec!["--diff-merge-base"], "", 3),
        (Vec::<&str>::new(), "diff_mode = \"merge-base\"\n", 3),
        (vec!["--diff-merge-base"], "", 1),
        (vec!["--diff-mode", "merge-base"], "", 3),
    ] {
        let toml_path = write_toml(
            &crate_dir,
            "pass.toml",
            &format!("{cfg_extra}[thresholds]\nmin_line_coverage = 0.0\n"),
        );
        let mut c = bin_in(&crate_dir);
        c.arg(&crate_dir)
            .args([
                "--config",
                toml_path.to_str().unwrap(),
                "--diff-base",
                bad_ref,
                "--no-coverage",
                "--no-dead-code",
                "--no-function-size",
            ])
            .args(&mode_flags);
        if expected_code == 1 {
            c.args(["--exit-code-mode", "legacy"]);
        }
        let out = c.output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(expected_code),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(bad_ref),
            "stderr must name bad ref: {stderr}"
        );
        assert!(
            stderr.contains("remediation"),
            "stderr must include remediation: {stderr}"
        );
    }

    let mut hits = LineHitMap::new();
    hits.insert(PathBuf::from("src/lib.rs"), BTreeMap::from([(1, 1)]));
    let err =
        collect_from_line_hits(&crate_dir, bad_ref, &hits, &DiffOptions::default()).unwrap_err();
    assert!(format!("{err:#}").contains(bad_ref));
}

fn plain_git_repo(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    dir.to_path_buf()
}

fn write_plain_and_commit(dir: &Path, rel: &str, content: &str, msg: &str) {
    std::fs::write(dir.join(rel), content).unwrap();
    git(dir, &["add", rel]);
    git(dir, &["commit", "-q", "-m", msg]);
}

#[test]
fn merge_base_vs_working_tree_includes_uncommitted_and_maps_working_tree_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    plain_git_repo(root);
    // B0 on main: 3 lines.
    write_plain_and_commit(
        root,
        "src/lib.rs",
        "pub fn f() -> u8 {\n    1\n}\n",
        "B0 base",
    );
    git(root, &["checkout", "-q", "-b", "feature"]);
    write_plain_and_commit(
        root,
        "src/lib.rs",
        "pub fn f() -> u8 {\n    1\n}\n\npub fn feat() -> u8 {\n    2\n}\n",
        "feature adds feat",
    );
    git(root, &["checkout", "-q", "main"]);
    write_plain_and_commit(
        root,
        "src/lib.rs",
        "pub fn f() -> u8 {\n    99\n}\n",
        "main changes line 2",
    );
    git(root, &["checkout", "-q", "feature"]);
    // Uncommitted working tree edit on feature (line 6 `2` -> `3`).
    std::fs::write(
        root.join("src/lib.rs"),
        "pub fn f() -> u8 {\n    1\n}\n\npub fn feat() -> u8 {\n    3\n}\n",
    )
    .unwrap();

    let wt_opts = DiffOptions::default();
    let mb_opts = DiffOptions {
        diff_mode: DiffMode::MergeBase,
        ..DiffOptions::default()
    };
    let wt = collect_added_lines(root, "main", &wt_opts).unwrap();
    let mb = collect_added_lines(root, "main", &mb_opts).unwrap();

    // merge-base target is B0; `git diff B0` compares B0 to working tree of feature.
    assert_eq!(
        mb.get(Path::new("src/lib.rs")).unwrap(),
        &BTreeSet::from([4, 5, 6, 7])
    );
    // Two-dot `git diff main` compares main to feature working tree; git aligns the final
    // brace with `feat`'s closing brace, so added lines are 2..=6 (includes line 2, not in mb).
    assert_eq!(
        wt.get(Path::new("src/lib.rs")).unwrap(),
        &BTreeSet::from([2, 3, 4, 5, 6])
    );

    // TOML diff_mode = "merge-base" threads through Runner DiffOptions via CLI-free config.
    let cfg = Config::from_toml_str("diff_mode = \"merge-base\"\n").unwrap();
    assert_eq!(cfg.diff_mode, DiffMode::MergeBase);
}

#[test]
fn untracked_files_and_c_quoted_paths_are_opt_in_and_intersected() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    plain_git_repo(root);
    write_plain_and_commit(root, "src/lib.rs", "pub fn f() {}\n", "init");
    let untracked_body = "// header (not executable)\npub fn u1() -> u8 {\n    7\n}\n";
    std::fs::write(root.join("src/untracked.rs"), untracked_body).unwrap();
    let quoted_name = "src/has\"quote.rs";
    write_plain_and_commit(root, quoted_name, "pub fn q() -> u8 { 1 }\n", "add quoted");

    let default_added = collect_added_lines(root, "HEAD", &DiffOptions::default()).unwrap();
    assert!(!default_added.contains_key(Path::new("src/untracked.rs")));
    assert!(!default_added.contains_key(Path::new(quoted_name)));

    // Uncommitted modification so `git diff HEAD` shows a C-quoted header.
    std::fs::write(root.join(quoted_name), "pub fn q() -> u8 { 2 }\n").unwrap();
    let tracked_only = collect_added_lines(root, "HEAD", &DiffOptions::default()).unwrap();
    assert!(
        tracked_only.contains_key(Path::new(quoted_name)),
        "{tracked_only:?}"
    );

    let untracked_opts = DiffOptions {
        include_untracked: true,
        ..DiffOptions::default()
    };
    let untracked_added = collect_added_lines(root, "HEAD", &untracked_opts).unwrap();
    assert_eq!(
        untracked_added.get(Path::new("src/untracked.rs")).unwrap(),
        &BTreeSet::from([1, 2, 3, 4])
    );

    // Line hits only mark executable lines 2, 3 (covered) and omit line 1 (comment).
    let mut hits = LineHitMap::new();
    let mut u_map = BTreeMap::new();
    u_map.insert(2u64, 1u64);
    u_map.insert(3u64, 0u64);
    hits.insert(PathBuf::from("src/untracked.rs"), u_map);
    hits.insert(PathBuf::from(quoted_name), BTreeMap::from([(1u64, 1u64)]));

    let no_untracked_dc = rustmetrics::diff::compute_from_line_hits(
        "HEAD",
        &collect_added_lines(root, "HEAD", &DiffOptions::default()).unwrap(),
        &hits,
    );
    let with_untracked_dc = collect_from_line_hits(root, "HEAD", &hits, &untracked_opts).unwrap();
    assert_eq!(no_untracked_dc.lines_changed, 1);
    assert_eq!(
        with_untracked_dc.lines_changed, 3,
        "only mapped executable untracked lines count"
    );
    assert_eq!(with_untracked_dc.lines_covered, 2);
}

#[test]
fn cli_diff_mode_flags_parse_and_conflict_rules() {
    use clap::Parser;
    let a = rustmetrics::Args::try_parse_from([
        "rustmetrics",
        "--diff-mode",
        "merge-base",
        "--include-untracked",
    ])
    .unwrap();
    assert_eq!(a.diff_mode, Some(DiffMode::MergeBase));
    assert!(a.include_untracked);

    assert!(rustmetrics::Args::try_parse_from([
        "rustmetrics",
        "--diff-merge-base",
        "--diff-mode",
        "working-tree"
    ])
    .is_err());
    assert!(
        rustmetrics::Args::try_parse_from(["rustmetrics", "--diff-mode", "three-dot"]).is_err()
    );
}
