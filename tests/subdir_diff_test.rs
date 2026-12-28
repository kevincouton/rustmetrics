//! Regression tests for review findings I-1 (subdirectory `crate_root` path-base
//! mismatch), M-1 (logical-pass schema doc), M-2 (diff base preflight before live
//! coverage), and the two §72 test-coverage gaps (`--no-coverage` + artifact diff,
//! LCOV file passed to `--coverage-report`).

use assert_cmd::Command;
use rustmetrics::config::DiffMode;
use rustmetrics::diff::{collect_added_lines, compute_from_texts, DiffOptions};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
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

fn bin_in(cwd: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
    cmd.current_dir(cwd);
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

fn lib_src(values: [u32; 6]) -> String {
    let mut s = String::from("pub mod new;\n");
    for (i, v) in values.iter().enumerate() {
        let n = i + 1;
        s.push_str(&format!("\npub fn f{n}() -> u32 {{\n    {v}\n}}\n"));
    }
    s.push_str(
        "\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn calls_first_three_and_new_u123() {\n        let _ = (f1(), f2(), f3(), new::u1(), new::u2(), new::u3());\n    }\n}\n",
    );
    s
}

const NEW_RS: &str = concat!(
    "pub fn u1() -> u32 { 101 }\n",
    "pub fn u2() -> u32 { 102 }\n",
    "pub fn u3() -> u32 { 103 }\n",
    "pub fn u4() -> u32 { 104 }\n",
    "pub fn u5() -> u32 { 105 }\n",
    "pub fn u6() -> u32 { 106 }\n",
);

fn base_toml() -> &'static str {
    "[cargo]\noffline = true\n\n[providers.coverage]\nenabled = true\nbranch = false\n\n[thresholds]\nmin_line_coverage = 0.0\n"
}

/// Git root with crate in `sub/` and a modified sibling crate in `other/` outside
/// `sub/`'s `crate_root`. Working-tree tracked `sub/src/lib.rs` has 6 changed body
/// lines (lines 4, 8, 12, 16, 20, 24: f1/f2/f3 covered, f4/f5/f6 uncalled), and
/// untracked `sub/src/new.rs` has 6 single-line executable fns (u1/u2/u3 covered).
fn write_subdir_fixture(tmp: &Path) -> (PathBuf, PathBuf) {
    let git_root = tmp.join("git");
    let sub = git_root.join("sub");
    let other = git_root.join("other");
    std::fs::create_dir_all(sub.join("src")).unwrap();
    std::fs::create_dir_all(other.join("src")).unwrap();
    std::fs::write(git_root.join(".gitignore"), "target/\nCargo.lock\n").unwrap();
    std::fs::write(
        sub.join("Cargo.toml"),
        "[package]\nname = \"sub-d1-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n",
    )
    .unwrap();
    std::fs::write(
        other.join("Cargo.toml"),
        "[package]\nname = \"other-d1-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n",
    )
    .unwrap();
    std::fs::write(sub.join("src/lib.rs"), lib_src([1, 2, 3, 4, 5, 6])).unwrap();
    std::fs::write(
        other.join("src/lib.rs"),
        "pub fn other_base() -> u32 {\n    1\n}\n",
    )
    .unwrap();
    git(&git_root, &["init", "-q", "-b", "main"]);
    git(&git_root, &["config", "user.name", "D1 Test"]);
    git(&git_root, &["config", "user.email", "d1@example.com"]);
    git(&git_root, &["config", "commit.gpgsign", "false"]);
    git(&git_root, &["add", "."]);
    git(&git_root, &["commit", "-q", "-m", "base"]);

    // Untracked source created AFTER the base commit; `pub mod new;` is unchanged.
    std::fs::write(sub.join("src/new.rs"), NEW_RS).unwrap();
    std::fs::write(sub.join("src/lib.rs"), lib_src([10, 20, 30, 40, 50, 60])).unwrap();
    std::fs::write(
        other.join("src/lib.rs"),
        "pub fn other_base() -> u32 {\n    99\n}\n\npub fn other_added() -> u32 {\n    7\n}\n",
    )
    .unwrap();
    (git_root, sub)
}

fn expected_added_sets(include_untracked: bool) -> Vec<(PathBuf, BTreeSet<u64>)> {
    let mut expected = vec![(
        PathBuf::from("src/lib.rs"),
        [4, 8, 12, 16, 20, 24].into_iter().collect(),
    )];
    if include_untracked {
        expected.push((PathBuf::from("src/new.rs"), (1..=6).collect()));
    }
    expected
}

fn assert_dc(v: &Value, changed: u64, covered: u64) {
    let dc = &v["diff_coverage"];
    assert!(!dc.is_null(), "diff_coverage missing: {v}");
    assert_eq!(dc["lines_changed"].as_u64(), Some(changed), "dc: {dc}");
    assert_eq!(dc["lines_covered"].as_u64(), Some(covered), "dc: {dc}");
    let rate = dc["line_rate"].as_f64().unwrap();
    assert!((rate - 0.5).abs() < 1e-9, "expected 0.5 rate, got {rate}");
}

fn run_json(cwd: &Path, crate_arg: &Path, cfg: &Path, extra: &[&str]) -> Value {
    let out = bin_in(cwd)
        .arg(crate_arg)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--format",
            "json",
            "--meta",
        ])
        .args(extra)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "rustmetrics failed (cwd={}, args={extra:?}): stderr={}",
        cwd.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn subdir_diff_paths_and_counts_parity_live_replay_and_lcov() {
    let tmp = tempfile::tempdir().unwrap();
    let (git_root, sub) = write_subdir_fixture(tmp.path());
    let cfg_path = tmp.path().join("base.toml");
    std::fs::write(&cfg_path, base_toml()).unwrap();

    // 1. Direct collect_added_lines: canonical crate_root-relative keys, no sibling crate.
    for diff_mode in [DiffMode::WorkingTree, DiffMode::MergeBase] {
        for include_untracked in [false, true] {
            let opts = DiffOptions {
                diff_mode,
                include_untracked,
                ..DiffOptions::default()
            };
            let added = collect_added_lines(&sub, "HEAD", &opts).unwrap();
            let mut got: Vec<(PathBuf, BTreeSet<u64>)> = added.into_iter().collect();
            got.sort_by(|a, b| a.0.cmp(&b.0));
            let mut want = expected_added_sets(include_untracked);
            want.sort_by(|a, b| a.0.cmp(&b.0));
            assert_eq!(
                got, want,
                "mode={diff_mode:?} untracked={include_untracked}"
            );
        }
    }

    // 2. One live run with --keep-coverage-artifacts produces the reusable full JSON artifact.
    let seed = run_json(
        &sub,
        &sub,
        &cfg_path,
        &[
            "--diff-base",
            "HEAD",
            "--keep-coverage-artifacts",
            "--no-function-size",
        ],
    );
    assert_dc(&seed, 6, 3);
    assert_eq!(seed["meta"]["coverage_invocations"].as_u64(), Some(1));
    assert!(seed["coverage"]["line_rate"].as_f64().unwrap() > 0.0);
    let saved_artifact = tmp.path().join("full-cov.json");
    std::fs::copy(
        sub.join("target/rustmetrics-coverage/llvm-cov.json"),
        &saved_artifact,
    )
    .unwrap();
    let artifact_str = saved_artifact.to_str().unwrap();

    // Independent LCOV ground truth on the SAME dataset (tracked-only diff).
    let lcov_out = StdCommand::new("cargo")
        .args(["llvm-cov", "report", "--lcov", "--offline"])
        .current_dir(&sub)
        .output()
        .unwrap();
    assert!(
        lcov_out.status.success(),
        "llvm-cov report --lcov failed: {}",
        String::from_utf8_lossy(&lcov_out.stderr)
    );
    let diff_text = git_stdout(
        &git_root,
        &["diff", "--unified=0", "HEAD", "--", "sub/*.rs"],
    );
    let dc_ground = compute_from_texts(
        "HEAD",
        &diff_text,
        &String::from_utf8_lossy(&lcov_out.stdout),
    );
    assert_eq!(
        (dc_ground.lines_changed, dc_ground.lines_covered),
        (6, 3),
        "independent git diff + LCOV DA ground truth: {dc_ground:?}"
    );

    // 3. Full matrix: 2 modes x 2 untracked x 3 execution paths = 12 runs, all exact numbers.
    for mode in ["working-tree", "merge-base"] {
        for include_untracked in [false, true] {
            let (want_changed, want_covered) = if include_untracked { (12, 6) } else { (6, 3) };
            let untracked_flag: &[&str] = if include_untracked {
                &["--include-untracked"]
            } else {
                &[]
            };
            let mut base_args = vec![
                "--diff-base",
                "HEAD",
                "--diff-mode",
                mode,
                "--no-function-size",
            ];
            base_args.extend_from_slice(untracked_flag);

            // Path A: live shared-segment pass.
            let live = run_json(&sub, &sub, &cfg_path, &base_args);
            assert_dc(&live, want_changed, want_covered);
            assert_eq!(live["meta"]["coverage_invocations"].as_u64(), Some(1));

            // Path B: --coverage-report replay (0 cargo passes).
            let mut replay_args = base_args.clone();
            replay_args.extend(["--coverage-report", artifact_str]);
            let replay = run_json(&sub, &sub, &cfg_path, &replay_args);
            assert_dc(&replay, want_changed, want_covered);
            assert_eq!(replay["meta"]["coverage_invocations"].as_u64(), Some(0));
            assert_eq!(replay["coverage"], live["coverage"]);

            // Path C: --no-coverage standalone LCOV pass.
            let mut lcov_args = base_args.clone();
            lcov_args.push("--no-coverage");
            let lcov_run = run_json(&sub, &sub, &cfg_path, &lcov_args);
            assert_dc(&lcov_run, want_changed, want_covered);
            assert!(lcov_run["coverage"].is_null());
            assert_eq!(lcov_run["meta"]["coverage_invocations"].as_u64(), Some(1));

            assert_eq!(live["diff_coverage"], replay["diff_coverage"]);
            assert_eq!(live["diff_coverage"], lcov_run["diff_coverage"]);
        }
    }

    // 4. Relative crate_root forms from git root (`sub`) and from `sub` (`.`) also match.
    for (cwd, arg) in [
        (git_root.as_path(), Path::new("sub")),
        (sub.as_path(), Path::new(".")),
    ] {
        let v = run_json(cwd, arg, &cfg_path, &["--diff-base", "HEAD"]);
        assert_dc(&v, 6, 3);
    }

    // 5. min_diff_coverage = 0.8 with true 0.5 rate must exit 1 with violation (never 1.0 pass).
    let gate_cfg = tmp.path().join("gate.toml");
    std::fs::write(
        &gate_cfg,
        format!(
            "{}min_diff_coverage = 0.8\n",
            "[cargo]\noffline = true\n\n[providers.coverage]\nenabled = true\nbranch = false\n\n[thresholds]\nmin_line_coverage = 0.0\n"
        ),
    )
    .unwrap();
    for extra in [
        vec!["--diff-base", "HEAD"],
        vec!["--diff-base", "HEAD", "--coverage-report", artifact_str],
    ] {
        for (mode_args, expected_code) in [
            (Vec::<&str>::new(), 1),
            (vec!["--exit-code-mode", "legacy"], 1),
        ] {
            let out = bin_in(&sub)
                .arg(&sub)
                .args([
                    "--config",
                    gate_cfg.to_str().unwrap(),
                    "--format",
                    "json",
                    "--no-function-size",
                ])
                .args(&extra)
                .args(&mode_args)
                .output()
                .unwrap();
            assert_eq!(
                out.status.code(),
                Some(expected_code),
                "min_diff gate must fail; stderr={}",
                String::from_utf8_lossy(&out.stderr)
            );
            let v: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_dc(&v, 6, 3);
            let violations = v["threshold_violations"].as_array().unwrap();
            assert!(
                violations
                    .iter()
                    .any(|vi| vi["threshold"] == "min_diff_coverage"),
                "expected min_diff_coverage violation, got {violations:?}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn no_coverage_with_full_report_and_lcov_as_report_gap_tests() {
    let tmp = tempfile::tempdir().unwrap();
    let (git_root, sub) = write_subdir_fixture(tmp.path());
    let cfg_path = tmp.path().join("base.toml");
    std::fs::write(&cfg_path, base_toml()).unwrap();

    let live = run_json(
        &sub,
        &sub,
        &cfg_path,
        &[
            "--diff-base",
            "HEAD",
            "--keep-coverage-artifacts",
            "--no-function-size",
        ],
    );
    assert_dc(&live, 6, 3);
    let artifact = sub.join("target/rustmetrics-coverage/llvm-cov.json");
    let artifact_str = artifact.to_str().unwrap();

    // Gap (a): --no-coverage + full --coverage-report + --diff-base uses artifact line hits
    // with ZERO live cargo spawns even when cargo on PATH always fails.
    let spy_dir = tmp.path().join("spy-bin");
    std::fs::create_dir_all(&spy_dir).unwrap();
    let spy_log = tmp.path().join("cargo-spawns.log");
    write_script(
        &spy_dir,
        "cargo",
        &format!(
            "#!/bin/sh\nprintf 'spawn\\n' >> '{}'\nexit 99\n",
            spy_log.display()
        ),
    );
    let orig_path = std::env::var("PATH").unwrap_or_default();
    let spy_path = format!("{}:{orig_path}", spy_dir.display());
    let out = bin_in(&sub)
        .env("PATH", &spy_path)
        .arg(&sub)
        .args([
            "--config",
            cfg_path.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--coverage-report",
            artifact_str,
            "--diff-base",
            "HEAD",
            "--format",
            "json",
            "--meta",
            "--no-function-size",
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
    assert_dc(&v, 6, 3);
    assert!(v["coverage"].is_null());
    assert_eq!(v["meta"]["coverage_invocations"].as_u64(), Some(0));
    assert!(
        !spy_log.exists(),
        "cargo must never be spawned on artifact diff"
    );

    // Also with include_untracked=true on artifact (still 0 cargo spawns).
    let out_u = bin_in(&sub)
        .env("PATH", &spy_path)
        .arg(&sub)
        .args([
            "--config",
            cfg_path.to_str().unwrap(),
            "--no-coverage",
            "--no-dead-code",
            "--coverage-report",
            artifact_str,
            "--diff-base",
            "HEAD",
            "--include-untracked",
            "--format",
            "json",
            "--meta",
            "--no-function-size",
        ])
        .output()
        .unwrap();
    assert!(out_u.status.success());
    let vu: Value = serde_json::from_slice(&out_u.stdout).unwrap();
    assert_dc(&vu, 12, 6);
    assert!(
        !spy_log.exists(),
        "cargo must never be spawned with untracked either"
    );

    // Gap (b): LCOV tracefile passed to --coverage-report -> clean exit 3 std / 1 legacy
    // naming the file path, no panic, works with and without diff / partial-on-error.
    let lcov_path = tmp.path().join("trace.lcov");
    std::fs::write(
        &lcov_path,
        "TN:\nSF:/abs/sub/src/lib.rs\nDA:4,1\nend_of_record\n",
    )
    .unwrap();
    let lcov_str = lcov_path.to_str().unwrap();
    for extra in [
        vec!["--coverage-report", lcov_str],
        vec![
            "--no-coverage",
            "--no-dead-code",
            "--coverage-report",
            lcov_str,
            "--diff-base",
            "HEAD",
        ],
    ] {
        for (mode_args, expected_code) in [
            (Vec::<&str>::new(), 3),
            (vec!["--exit-code-mode", "legacy"], 1),
        ] {
            let out = bin_in(&git_root)
                .arg(&sub)
                .args(["--config", cfg_path.to_str().unwrap(), "--format", "json"])
                .args(&extra)
                .args(&mode_args)
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(expected_code));
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                stderr.contains(lcov_str),
                "stderr must name LCOV path: {stderr}"
            );
            assert!(!stderr.contains("panicked"), "must not panic: {stderr}");
        }
    }
}

#[cfg(unix)]
#[test]
fn live_bad_diff_ref_preflights_before_any_cargo_spawn() {
    let tmp = tempfile::tempdir().unwrap();
    let (_git_root, sub) = write_subdir_fixture(tmp.path());
    let spy_dir = tmp.path().join("spy-bin");
    std::fs::create_dir_all(&spy_dir).unwrap();
    let spy_log = tmp.path().join("cargo-spawns.log");
    write_script(
        &spy_dir,
        "cargo",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 99\n",
            spy_log.display()
        ),
    );
    let orig_path = std::env::var("PATH").unwrap_or_default();
    let spy_path = format!("{}:{orig_path}", spy_dir.display());

    let cfg_path = tmp.path().join("badref.toml");
    std::fs::write(&cfg_path, base_toml()).unwrap();
    let failopen_cfg = tmp.path().join("failopen.toml");
    std::fs::write(
        &failopen_cfg,
        "[cargo]\noffline = true\n\n[providers.coverage]\nenabled = true\nbranch = false\n\n[runner]\npartial_on_error = true\npartial_on_error_fail_open = true\n",
    )
    .unwrap();
    let toml_bad_cfg = tmp.path().join("tomlbad.toml");
    std::fs::write(
        &toml_bad_cfg,
        format!(
            "{}\ndiff_base = \"refs/heads/m2-toml-missing-xyz\"\n",
            "[cargo]\noffline = true\n"
        ),
    )
    .unwrap();
    // Note: diff_base at root MUST precede tables in TOML — rewrite cleanly at top.
    std::fs::write(
        &toml_bad_cfg,
        format!(
            "diff_base = \"refs/heads/m2-toml-missing-xyz\"\n{}",
            base_toml()
        ),
    )
    .unwrap();

    let bad_ref = "refs/heads/m2-missing-ref-xyz";
    let cases: Vec<(PathBuf, Vec<&str>)> = vec![
        (cfg_path.clone(), vec!["--diff-base", bad_ref]),
        (
            cfg_path.clone(),
            vec!["--diff-base", bad_ref, "--diff-mode", "merge-base"],
        ),
        (
            cfg_path.clone(),
            vec!["--diff-base", bad_ref, "--diff-merge-base"],
        ),
        (
            failopen_cfg.clone(),
            vec!["--diff-base", bad_ref, "--partial-on-error"],
        ),
        (toml_bad_cfg.clone(), vec![]),
    ];

    for (cfg, extra) in &cases {
        for (mode_args, expected_code) in [
            (Vec::<&str>::new(), 3),
            (vec!["--exit-code-mode", "legacy"], 1),
        ] {
            let out = bin_in(&sub)
                .env("PATH", &spy_path)
                .arg(&sub)
                .args(["--config", cfg.to_str().unwrap(), "--format", "json"])
                .args(extra)
                .args(&mode_args)
                .output()
                .unwrap();
            assert_eq!(
                out.status.code(),
                Some(expected_code),
                "case {extra:?}: stderr={}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                out.stdout.is_empty(),
                "preflight failure must not emit report"
            );
            let stderr = String::from_utf8_lossy(&out.stderr);
            let expected_name = if extra.is_empty() {
                "refs/heads/m2-toml-missing-xyz"
            } else {
                bad_ref
            };
            assert!(
                stderr.contains(expected_name),
                "stderr must name ref: {stderr}"
            );
            assert!(
                stderr.contains("remediation"),
                "stderr must have remediation: {stderr}"
            );
            assert!(
                !spy_log.exists(),
                "0 cargo processes must spawn before preflight"
            );
        }
    }

    // Unrelated orphan histories: merge-base fails in preflight with 0 cargo spawns.
    let unrelated = tmp.path().join("unrelated");
    std::fs::create_dir_all(&unrelated).unwrap();
    git(&unrelated, &["init", "-q", "-b", "main"]);
    git(&unrelated, &["config", "user.name", "T"]);
    git(&unrelated, &["config", "user.email", "t@t"]);
    git(&unrelated, &["config", "commit.gpgsign", "false"]);
    std::fs::write(unrelated.join("a.txt"), "a\n").unwrap();
    git(&unrelated, &["add", "a.txt"]);
    git(&unrelated, &["commit", "-q", "-m", "c1"]);
    git(&unrelated, &["checkout", "-q", "--orphan", "orphan"]);
    git(&unrelated, &["rm", "-rf", "-q", "."]);
    std::fs::write(unrelated.join("b.txt"), "b\n").unwrap();
    git(&unrelated, &["add", "b.txt"]);
    git(&unrelated, &["commit", "-q", "-m", "c2"]);
    git(&unrelated, &["checkout", "-q", "main"]);

    let out = bin_in(&unrelated)
        .env("PATH", &spy_path)
        .arg(&unrelated)
        .args([
            "--config",
            cfg_path.to_str().unwrap(),
            "--diff-base",
            "orphan",
            "--diff-mode",
            "merge-base",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("orphan") && stderr.contains("merge-base"),
        "{stderr}"
    );
    assert!(
        !spy_log.exists(),
        "orphan merge-base failure spawns 0 cargo"
    );

    // Early-exit CLI modes never run diff preflight even with bad TOML diff_base.
    for flags in [
        vec!["--print-effective-config"],
        vec!["--check-config"],
        vec!["--version-json"],
        vec!["--print-schema", "report"],
    ] {
        let out = bin_in(&sub)
            .env("PATH", &spy_path)
            .arg(&sub)
            .args(["--config", toml_bad_cfg.to_str().unwrap()])
            .args(&flags)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "early-exit {flags:?} must succeed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!spy_log.exists(), "early-exit modes spawn 0 cargo");
    }
}

#[test]
fn report_schema_documents_logical_coverage_passes_and_required_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    // Also verify the real CLI `--print-schema report` early-exit output.
    let out = bin_in(tmp.path())
        .args(["--print-schema", "report"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let schema: Value = serde_json::from_slice(&out.stdout).unwrap();

    let req: Vec<&str> = schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(req, vec!["crate_root"]);

    let meta_req: Vec<&str> = schema["$defs"]["ReportMeta"]["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(
        meta_req.iter().copied().collect::<HashSet<_>>().len(),
        2,
        "no duplicate required entries: {meta_req:?}"
    );
    assert!(meta_req.contains(&"rustmetrics_version") && meta_req.contains(&"truncated"));
    assert!(!meta_req.contains(&"coverage_invocations"));

    let desc = schema["$defs"]["ReportMeta"]["properties"]["coverage_invocations"]["description"]
        .as_str()
        .unwrap();
    assert!(
        desc.contains("Logical coverage passes"),
        "schema desc: {desc}"
    );
    assert!(
        !desc.contains("Number of coverage subprocess passes"),
        "old text: {desc}"
    );
}
