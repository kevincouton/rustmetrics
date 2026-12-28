//! Integration tests for #55 per-crate threshold overrides, member selection,
//! and workspace reports (`--workspace`, `-p/--package`, `--exclude`, `[[overrides]]`).

use assert_cmd::Command;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command as StdCommand;

const NESTED_ENV_KEYS: &[&str] = &[
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "CARGO_LLVM_COV",
    "LLVM_PROFILE_FILE",
    "CARGO_LLVM_COV_TARGET_DIR",
    "CARGO_TARGET_DIR",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GITHUB_BASE_REF",
];

fn clean_cmd(cmd: &mut Command) {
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

fn legacy_big_src() -> String {
    let mut s = String::from("pub fn legacy_big(n: u32) -> u32 {\n");
    for i in 0..108 {
        s.push_str(&format!("    let _v{i} = n + {i};\n"));
    }
    s.push_str("    n\n}\n");
    s
}

fn write_workspace(root: &Path) {
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("crates/alpha-core/src")).unwrap();
    std::fs::create_dir_all(root.join("crates/legacy-adapter/src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"demo-root\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\nmembers = [\".\", \"crates/alpha-core\", \"crates/legacy-adapter\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/lib.rs"),
        "pub fn root_ok() -> u32 {\n    1\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/alpha-core/Cargo.toml"),
        "[package]\nname = \"alpha-core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/alpha-core/src/lib.rs"),
        "pub fn alpha_ok(x: u32) -> u32 {\n    x + 1\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/legacy-adapter/Cargo.toml"),
        "[package]\nname = \"legacy-adapter\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/legacy-adapter/src/lib.rs"),
        legacy_big_src(),
    )
    .unwrap();
}

fn segments_for(counts: &[(u64, u64)]) -> Vec<Value> {
    let mut segs: Vec<Value> = Vec::new();
    for (line, count) in counts {
        segs.push(json!([line, 1, count, true, true, false]));
        segs.push(json!([line, 200, 0, true, false, false]));
    }
    let last = counts.last().map_or(1, |(l, _)| *l);
    segs.push(json!([last + 1, 1, 0, false, true, false]));
    segs
}

fn write_full_cov(root: &Path, alpha_lines: &[(u64, u64)]) -> PathBuf {
    let legacy_counts: Vec<(u64, u64)> =
        (1..=14).map(|l| (l, if l <= 6 { 1 } else { 0 })).collect();
    let root_counts = vec![(1, 1), (2, 1)];
    let mk_file = |rel: &str, counts: &[(u64, u64)]| {
        let covered = counts.iter().filter(|(_, c)| *c > 0).count() as u64;
        let total = counts.len() as u64;
        let percent = covered as f64 * 100.0 / total as f64;
        json!({
            "filename": root.join(rel).to_string_lossy(),
            "summary": {"lines": {"count": total, "covered": covered, "percent": percent}},
            "segments": segments_for(counts),
        })
    };
    let total = (legacy_counts.len() + alpha_lines.len() + root_counts.len()) as u64;
    let covered = [
        legacy_counts.as_slice(),
        alpha_lines,
        root_counts.as_slice(),
    ]
    .iter()
    .flat_map(|c| c.iter())
    .filter(|(_, count)| *count > 0)
    .count() as u64;
    let doc = json!({
        "data": [{
            "totals": {"lines": {"count": total, "covered": covered, "percent": covered as f64 * 100.0 / total as f64}},
            "files": [
                mk_file("crates/legacy-adapter/src/lib.rs", &legacy_counts),
                mk_file("crates/alpha-core/src/lib.rs", alpha_lines),
                mk_file("src/lib.rs", &root_counts),
            ]
        }]
    });
    let path = root.join("full-cov.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    path
}

fn write_default_cov(root: &Path) -> PathBuf {
    let alpha: Vec<(u64, u64)> = (1..=10).map(|l| (l, 1)).collect();
    write_full_cov(root, &alpha)
}

fn write_overrides_toml(root: &Path) -> PathBuf {
    let path = root.join("rustmetrics-overrides.toml");
    std::fs::write(
        &path,
        "[thresholds]\nmin_line_coverage = 0.80\nmax_function_lines = 100\n\n[[overrides]]\nmatch = \"crates/legacy-*\"\nmin_line_coverage = 0.10\nmax_function_lines = 150\n",
    )
    .unwrap();
    path
}

fn member<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == name)
        .unwrap_or_else(|| panic!("missing member {name} in {report}"))
}

fn run_json(root: &Path, extra: &[&str]) -> (i32, Value, String) {
    let out = bin_in(root)
        .arg("--format")
        .arg("json")
        .args(extra)
        .output()
        .unwrap();
    let code = out.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let value: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (code, value, stderr)
}

#[test]
fn report_schema_exposes_optional_members_and_member_field() {
    let root = tempfile::tempdir().unwrap();
    let out = bin_in(root.path()).arg("--print-schema").output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let schema: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(schema["required"], json!(["crate_root"]));
    assert!(schema["properties"].get("members").is_some());
    assert!(schema["$defs"]["MemberReport"].is_object());
    assert_eq!(
        schema["$defs"]["MemberReport"]["additionalProperties"],
        json!(false)
    );
    let tv = &schema["$defs"]["ThresholdViolation"];
    assert!(tv["properties"].get("member").is_some());
    let tv_req = tv["required"].as_array().cloned().unwrap_or_default();
    assert!(!tv_req.contains(&json!("member")));
}

#[test]
fn override_inheritance_and_effective_thresholds_via_replay() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    let cov = write_default_cov(root);
    let cfg = write_overrides_toml(root);
    let cov_s = cov.to_str().unwrap();
    let cfg_s = cfg.to_str().unwrap();

    let (code, rep, stderr) = run_json(
        root,
        &[
            "--workspace",
            "--config",
            cfg_s,
            "--coverage-report",
            cov_s,
            "--no-dead-code",
            "--meta",
        ],
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(rep["threshold_violations"], json!([]));
    assert_eq!(rep["meta"]["coverage_invocations"], json!(0));
    let members = rep["members"].as_array().unwrap();
    assert_eq!(members.len(), 3);
    assert_eq!(members[0]["name"], "alpha-core");
    assert_eq!(members[1]["name"], "demo-root");
    assert_eq!(members[2]["name"], "legacy-adapter");

    let legacy = member(&rep, "legacy-adapter");
    let legacy_rate = legacy["coverage"]["line_rate"].as_f64().unwrap();
    assert!((legacy_rate - 6.0 / 14.0).abs() < 1e-9, "{legacy_rate}");
    assert_eq!(legacy["thresholds"]["min_line_coverage"], json!(0.10));
    assert_eq!(legacy["thresholds"]["max_function_lines"], json!(150));
    assert_eq!(legacy["thresholds"]["max_dead_code_items"], json!(0));
    assert_eq!(legacy["coverage"]["branch_rate"], Value::Null);
    assert_eq!(legacy["passed"], true);
    assert_eq!(legacy["manifest_dir"], "crates/legacy-adapter");

    let alpha = member(&rep, "alpha-core");
    assert_eq!(alpha["thresholds"]["min_line_coverage"], json!(0.80));
    assert_eq!(alpha["thresholds"]["max_function_lines"], json!(100));
}

#[test]
fn failing_override_union_and_legacy_exit_codes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    let cov = write_default_cov(root);
    let cov_s = cov.to_str().unwrap();
    let out_file = root.join("out.json");
    let out_s = out_file.to_str().unwrap();

    for (extra_mode, want_rc) in [
        (Vec::<&str>::new(), 1),
        (vec!["--exit-code-mode", "legacy"], 1),
    ] {
        let mut args = vec![
            "--format",
            "json",
            "--workspace",
            "--coverage-report",
            cov_s,
            "--no-dead-code",
            "-o",
            out_s,
        ];
        args.extend(extra_mode);
        let out = bin_in(root).args(&args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(want_rc),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty(), "-o must keep stdout empty");
        let rep: Value = serde_json::from_slice(&std::fs::read(&out_file).unwrap()).unwrap();
        assert_eq!(member(&rep, "alpha-core")["passed"], true);
        assert_eq!(member(&rep, "legacy-adapter")["passed"], false);
        let violations = rep["threshold_violations"].as_array().unwrap();
        assert!(!violations.is_empty());
        assert!(
            violations.iter().all(|v| v["member"] == "legacy-adapter"),
            "{violations:?}"
        );
        assert!(violations
            .iter()
            .any(|v| v["threshold"] == "min_line_coverage"));
        assert!(violations.iter().any(|v| {
            v["threshold"] == "max_function_lines"
                && v["file"] == "crates/legacy-adapter/src/lib.rs"
        }));
    }
}

#[test]
fn member_selection_package_comma_repeat_and_exclude() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    let cov = write_default_cov(root);
    let cov_s = cov.to_str().unwrap();
    let base = [
        "--coverage-report",
        cov_s,
        "--no-dead-code",
        "--no-function-size",
    ];

    // -p alone implies --workspace.
    let mut a = base.to_vec();
    a.extend(["-p", "alpha-core"]);
    let (rc, rep, err) = run_json(root, &a);
    assert_eq!(rc, 0, "{err}");
    assert_eq!(rep["members"].as_array().unwrap().len(), 1);
    assert_eq!(rep["members"][0]["name"], "alpha-core");

    // Comma-delimited + repeated -p.
    let mut b = base.to_vec();
    b.extend(["-p", "demo-root,alpha-core", "--package", "legacy-adapter"]);
    let (_, rep, _) = run_json(root, &b);
    assert_eq!(rep["members"].as_array().unwrap().len(), 3);

    // --exclude implies --workspace and removes failing member so run passes without overrides.
    let mut c = base.to_vec();
    c.extend(["--exclude", "legacy-adapter", "--exclude", "demo-root"]);
    let (rc, rep, err) = run_json(root, &c);
    assert_eq!(rc, 0, "{err}");
    assert_eq!(rep["members"].as_array().unwrap().len(), 1);
    assert_eq!(rep["members"][0]["name"], "alpha-core");

    // Exclude all members -> config error 2 standard / 1 legacy.
    let (rc, _, _) = run_json(root, &["--exclude", "demo-root,alpha-core,legacy-adapter"]);
    assert_eq!(rc, 2);
    let (rc, _, _) = run_json(
        root,
        &[
            "--exclude",
            "demo-root,alpha-core,legacy-adapter",
            "--exit-code-mode",
            "legacy",
        ],
    );
    assert_eq!(rc, 1);

    // Unknown package -> config error 2 standard / 1 legacy naming package.
    let (rc, _, err) = run_json(
        root,
        &["-p", "nonexistent-crate", "--coverage-report", cov_s],
    );
    assert_eq!(rc, 2);
    assert!(err.contains("nonexistent-crate"), "{err}");
    let (rc, _, _) = run_json(
        root,
        &[
            "-p",
            "nonexistent-crate",
            "--coverage-report",
            cov_s,
            "--exit-code-mode",
            "legacy",
        ],
    );
    assert_eq!(rc, 1);
}

#[cfg(unix)]
fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
fn path_with(dir: &Path) -> String {
    format!(
        "{}:{}",
        dir.display(),
        std::env::var("PATH").unwrap_or_default()
    )
}

#[cfg(unix)]
#[test]
fn strict_bad_override_config_fails_before_any_subprocess() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    let cov = write_default_cov(root);
    let marker = root.join("cargo-spawned.marker");
    let shim = root.join("shim");
    write_script(
        &shim,
        "cargo",
        &format!("#!/bin/sh\ntouch '{}'\nexit 99\n", marker.display()),
    );

    for body in [
        "[thresholds]\nmin_line_coverage = 0.8\n[[overrides]]\nmatch = \"crates/*\"\nmin_line_covrage = 0.5\n",
        "[[overrides]]\nmatch = \"crates/*\"\npackage = \"alpha-core\"\n",
        "[[overrides]]\nmin_line_coverage = 0.5\n",
        "[[overrides]]\nmatch = \"crates/*\"\nmin_line_coverage = 2.0\n",
    ] {
        let bad_cfg = root.join("bad.toml");
        std::fs::write(&bad_cfg, body).unwrap();
        for extra in [Vec::<&str>::new(), vec!["--check-config"]] {
            for mode in ["standard", "legacy"] {
                let mut cmd = bin_in(root);
                cmd.env("PATH", path_with(&shim)).args([
                    "--workspace",
                    "--config",
                    bad_cfg.to_str().unwrap(),
                    "--coverage-report",
                    cov.to_str().unwrap(),
                    "--exit-code-mode",
                    mode,
                ]);
                cmd.args(&extra);
                let out = cmd.output().unwrap();
                let want = if mode == "standard" { 2 } else { 1 };
                assert_eq!(out.status.code(), Some(want), "body={body} stderr={}", String::from_utf8_lossy(&out.stderr));
            }
        }
        assert!(!marker.exists(), "cargo spawned on invalid config: {body}");
    }

    // Dedicated stderr did-you-mean assertion for the typo key.
    let bad_cfg = root.join("bad.toml");
    std::fs::write(
        &bad_cfg,
        "[[overrides]]\nmatch = \"crates/*\"\nmin_line_covrage = 0.5\n",
    )
    .unwrap();
    let mut cmd = bin_in(root);
    cmd.env("PATH", path_with(&shim)).args([
        "--workspace",
        "--config",
        bad_cfg.to_str().unwrap(),
        "--check-config",
    ]);
    let out = cmd.output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("min_line_coverage"),
        "expected did-you-mean: {stderr}"
    );
}

#[cfg(unix)]
#[test]
fn fake_cargo_single_workspace_cov_and_per_member_checks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    let cov = write_default_cov(root);
    let cfg = write_overrides_toml(root);

    // Compute real metadata JSON via real cargo metadata, then serve it from the shim.
    let real_meta = StdCommand::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(real_meta.status.success());
    let meta_path = root.join("meta.json");
    std::fs::write(&meta_path, &real_meta.stdout).unwrap();

    let log_dir = root.join("fake-log");
    std::fs::create_dir_all(&log_dir).unwrap();
    let argv_log = log_dir.join("argv.log");
    let shim = root.join("shim");
    write_script(
        &shim,
        "cargo",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \"${{1:-}}\" in\n  metadata) cat '{}' ;;\n  llvm-cov) cat '{}' ;;\n  check) exit 0 ;;\n  *) exit 1 ;;\nesac\n",
            argv_log.display(),
            meta_path.display(),
            cov.display()
        ),
    );

    let out = bin_in(root)
        .env("PATH", path_with(&shim))
        .args([
            "--workspace",
            "--config",
            cfg.to_str().unwrap(),
            "--meta",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let rep: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rep["meta"]["coverage_invocations"], json!(1));
    assert_eq!(rep["members"].as_array().unwrap().len(), 3);

    let log = std::fs::read_to_string(&argv_log).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    let cov_lines: Vec<&&str> = lines.iter().filter(|l| l.starts_with("llvm-cov")).collect();
    assert_eq!(cov_lines.len(), 1, "{log}");
    let cov_args = cov_lines[0].split_whitespace().collect::<Vec<_>>();
    assert_eq!(cov_args.iter().filter(|a| **a == "--workspace").count(), 1);
    assert!(cov_args.contains(&"--json"));

    let check_lines: Vec<&&str> = lines.iter().filter(|l| l.starts_with("check")).collect();
    assert_eq!(check_lines.len(), 3, "{log}");
    for l in &check_lines {
        assert!(!l.split_whitespace().any(|a| a == "--workspace"), "{l}");
    }
}

#[test]
fn git_diff_per_member_and_bad_ref_preflight() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.name", "Test"][..],
        &["config", "user.email", "t@example.com"][..],
        &["config", "commit.gpgsign", "false"][..],
        &["add", "."][..],
        &["commit", "-m", "base"][..],
    ] {
        run_git(root, args);
    }
    // Add lines 4..=10 to alpha lib: executable added lines 5 and 9 via segments below.
    std::fs::write(
        root.join("crates/alpha-core/src/lib.rs"),
        "pub fn alpha_ok(x: u32) -> u32 {\n    x + 1\n}\npub fn alpha_cov() -> u32 {\n    2\n}\npub fn alpha_uncov() -> u32 {\n    3\n}\n",
    )
    .unwrap();
    let alpha_counts: Vec<(u64, u64)> = (1..=9).map(|l| (l, if l <= 5 { 1 } else { 0 })).collect();
    let cov = write_full_cov(root, &alpha_counts);
    let cfg = root.join("diff.toml");
    std::fs::write(
        &cfg,
        "[thresholds]\nmin_line_coverage = 0.0\nmax_function_lines = 200\n[[overrides]]\npackage = \"alpha-core\"\nmin_diff_coverage = 0.8\n",
    )
    .unwrap();

    let (rc, rep, err) = run_json(
        root,
        &[
            "--workspace",
            "--config",
            cfg.to_str().unwrap(),
            "--coverage-report",
            cov.to_str().unwrap(),
            "--diff-base",
            "HEAD",
            "--no-dead-code",
            "--no-function-size",
            "--meta",
        ],
    );
    assert_eq!(rc, 1, "{err}");
    assert_eq!(rep["meta"]["coverage_invocations"], json!(0));
    let alpha = member(&rep, "alpha-core");
    assert_eq!(alpha["diff_coverage"]["lines_changed"], json!(6), "{alpha}");
    assert_eq!(alpha["diff_coverage"]["lines_covered"], json!(2));
    assert!(alpha["violations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| { v["threshold"] == "min_diff_coverage" && v["member"] == "alpha-core" }));
    assert!(rep["threshold_violations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| { v["threshold"] == "min_diff_coverage" && v["member"] == "alpha-core" }));
}

fn run_git(root: &Path, args: &[&str]) {
    let mut cmd = std::process::Command::new("git");
    cmd.args(args)
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1");
    for key in NESTED_ENV_KEYS {
        cmd.env_remove(key);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
#[test]
fn bad_diff_ref_preflights_before_cargo_metadata_and_coverage() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    run_git(root, &["init", "-b", "main"]);
    run_git(root, &["config", "user.name", "Test"]);
    run_git(root, &["config", "user.email", "t@example.com"]);
    run_git(root, &["config", "commit.gpgsign", "false"]);
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    let marker = root.join("cargo-spawned.marker");
    let shim = root.join("shim");
    write_script(
        &shim,
        "cargo",
        &format!("#!/bin/sh\ntouch '{}'\nexit 99\n", marker.display()),
    );
    let cov = write_default_cov(root);

    for (mode, want) in [("standard", 3), ("legacy", 1)] {
        let out = bin_in(root)
            .env("PATH", path_with(&shim))
            .args([
                "--workspace",
                "--diff-base",
                "definitely-missing-ref-xyz",
                "--coverage-report",
                cov.to_str().unwrap(),
                "--partial-on-error",
                "--exit-code-mode",
                mode,
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(want));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("definitely-missing-ref-xyz"), "{stderr}");
    }
    assert!(!marker.exists(), "cargo spawned despite bad diff ref");
}

#[cfg(unix)]
fn write_failing_machete(dir: &Path, subdir: &str, body: &str) -> String {
    let shim = dir.join(subdir);
    write_script(&shim, "cargo-machete", body);
    path_with(&shim)
}

#[cfg(unix)]
#[test]
fn partial_on_error_machete_precedence_and_fail_open() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    let cov = write_default_cov(root);
    let cov_s = cov.to_str().unwrap();

    // Legacy fails machete (exit 2); others return valid empty JSON.
    let path = write_failing_machete(
        root,
        "machete-exit",
        "#!/bin/sh\ncase \"$PWD\" in\n  */legacy-adapter) echo 'boom legacy' >&2; exit 2 ;;\n  *) echo '{\"crates\":[]}'; exit 0 ;;\nesac\n",
    );
    let run_partial = |extra: &[&str]| -> (i32, Value, String) {
        let mut cmd = bin_in(root);
        cmd.env("PATH", &path);
        cmd.args([
            "--format",
            "json",
            "--workspace",
            "--unused-deps",
            "--coverage-report",
            cov_s,
            "--partial-on-error",
        ]);
        cmd.args(extra);
        let out = cmd.output().unwrap();
        let rc = out.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let rep = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
        (rc, rep, stderr)
    };

    // Clean line coverage (legacy override via overrides TOML) -> exit 3 std, 1 legacy.
    let cfg = write_overrides_toml(root);
    let with_cfg = ["--config", cfg.to_str().unwrap()];
    let (rc, rep, err) = run_partial(&with_cfg);
    assert_eq!(rc, 3, "{err}");
    assert_eq!(member(&rep, "alpha-core")["passed"], true);
    assert_eq!(member(&rep, "legacy-adapter")["passed"], false);
    assert!(
        rep["errors"].as_array().unwrap().iter().any(|e| {
            e["message"]
                .as_str()
                .unwrap_or("")
                .contains("[legacy-adapter]")
                || e["message"].as_str().unwrap_or("").contains("boom legacy")
        }),
        "{rep}"
    );

    let mut legacy_args = with_cfg.to_vec();
    legacy_args.extend(["--exit-code-mode", "legacy"]);
    let (rc, _, _) = run_partial(&legacy_args);
    assert_eq!(rc, 1);

    // With violations (root 0.80, no override config): violations beat partial 3 -> exit 1 std & legacy.
    let (rc, rep, _) = run_partial(&[]);
    assert_eq!(rc, 1);
    assert!(!rep["threshold_violations"].as_array().unwrap().is_empty());

    // Timeout with fail-open still exits 4 std; non-timeout failure with fail-open exits 0 + WARNING.
    let path_timeout = write_failing_machete(root, "machete-timeout", "#!/bin/sh\nsleep 5\n");
    let fail_open_cfg = root.join("fail-open.toml");
    std::fs::write(
        &fail_open_cfg,
        "[thresholds]\nmin_line_coverage = 0.10\nmax_function_lines = 150\n[runner]\npartial_on_error = true\npartial_on_error_fail_open = true\n[[overrides]]\npackage = \"legacy-adapter\"\nmin_line_coverage = 0.10\n",
    )
    .unwrap();
    for (p, want_rc, expect_warn) in [(&path_timeout, 4, false), (&path, 0, true)] {
        let out = bin_in(root)
            .env("PATH", p)
            .args([
                "--format",
                "json",
                "--workspace",
                "--unused-deps",
                "--coverage-report",
                cov_s,
                "--timeout",
                "1",
                "--config",
                fail_open_cfg.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(want_rc),
            "stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        if expect_warn {
            assert!(stderr.contains("WARNING:"), "{stderr}");
        }
        let rep: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(rep["threshold_violations"], json!([]));
    }
}

#[test]
fn reporters_render_workspace_tables_and_sarif_junit_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    let cov = write_default_cov(root);
    let cov_s = cov.to_str().unwrap();
    let common = [
        "--workspace",
        "--coverage-report",
        cov_s,
        "--no-dead-code",
        "--no-function-size",
    ];

    let run_fmt = |fmt: &str| -> (i32, String) {
        let mut cmd = bin_in(root);
        cmd.args(common).args(["--format", fmt]);
        let out = cmd.output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8(out.stdout).unwrap(),
        )
    };

    let (rc, md) = run_fmt("markdown");
    assert_eq!(rc, 1);
    assert!(md.contains("### Per-crate gate summary"), "{md}");
    assert!(
        md.contains("| Crate | Line cov (gate) | Dead code | Size fails | Unused deps | Status |")
    );
    let pos_legacy = md.find("| `legacy-adapter` |").unwrap();
    let pos_alpha = md.find("| `alpha-core` |").unwrap();
    assert!(
        pos_legacy < pos_alpha,
        "failing crate must be listed first:\n{md}"
    );
    assert!(
        md.contains("| Crate | Threshold | Detail | Actual | Limit |"),
        "{md}"
    );

    let (rc, html) = run_fmt("html");
    assert_eq!(rc, 1);
    assert!(html.contains("<h2>Per-crate gate summary</h2>"));
    assert!(!html.contains("__MEMBERS_SECTION__"));
    assert!(!html.contains("__ERRORS_SECTION__"));

    let (rc, agent) = run_fmt("agent");
    assert_eq!(rc, 1);
    assert!(agent.starts_with("# RUSTMETRICS RESULT: FAIL"));
    assert!(agent.contains("Scope: workspace"), "{agent}");
    assert!(agent.contains("[legacy-adapter]"), "{agent}");
    assert!(
        agent
            .lines()
            .any(|l| l.contains("--format agent") && l.contains("--workspace")),
        "{agent}"
    );

    let (rc, pass_agent) = {
        let mut cmd = bin_in(root);
        let out = cmd
            .args(common)
            .args(["--exclude", "legacy-adapter", "--format", "agent"])
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8(out.stdout).unwrap(),
        )
    };
    assert_eq!(rc, 0);
    assert!(pass_agent.starts_with("# RUSTMETRICS RESULT: PASS"));
    assert!(
        pass_agent.contains("--exclude legacy-adapter"),
        "{pass_agent}"
    );

    // Failing -p selection so rerun command includes --package alpha-core.
    let alpha_partial_cov = write_full_cov(root, &[(1, 1), (2, 0), (3, 1)]);
    let fail_alpha_cfg = root.join("fail-alpha.toml");
    std::fs::write(&fail_alpha_cfg, "[thresholds]\nmin_line_coverage = 0.9\n").unwrap();
    let out = bin_in(root)
        .args([
            "--workspace",
            "--coverage-report",
            alpha_partial_cov.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
        ])
        .args([
            "-p",
            "alpha-core",
            "--config",
            fail_alpha_cfg.to_str().unwrap(),
            "--format",
            "agent",
        ])
        .output()
        .unwrap();
    let alpha_agent = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        alpha_agent.contains("--package alpha-core"),
        "{alpha_agent}"
    );

    let out = bin_in(root)
        .args([
            "--workspace",
            "--coverage-report",
            cov_s,
            "--no-dead-code",
            "--format",
            "sarif",
        ])
        .output()
        .unwrap();
    let rc = out.status.code().unwrap_or(-1);
    let sarif = String::from_utf8(out.stdout).unwrap();
    assert_eq!(rc, 1);
    let sarif_json: Value = serde_json::from_str(&sarif).unwrap();
    assert_eq!(sarif_json["version"], json!("2.1.0"));
    let uris: Vec<&str> = sarif_json["runs"][0]["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["locations"][0]["physicalLocation"]["artifactLocation"]["uri"].as_str())
        .collect();
    assert!(
        uris.iter()
            .any(|u| u.contains("crates/legacy-adapter/src/lib.rs")),
        "uris={uris:?}"
    );
    assert!(sarif.contains("[legacy-adapter]"), "{sarif}");

    let (rc, junit) = run_fmt("junit");
    assert_eq!(rc, 1);
    assert!(junit.contains("<testsuite"), "{junit}");
    assert!(
        junit.contains("name=\"min_line_coverage [legacy-adapter]\""),
        "{junit}"
    );
}

#[test]
fn single_crate_run_has_no_members_and_omits_member_key() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    let cov = write_default_cov(root);
    // Point at one member directory WITHOUT --workspace: stays single-crate mode.
    let member_dir = root.join("crates/alpha-core");
    let cfg = root.join("single.toml");
    std::fs::write(&cfg, "[thresholds]\nmin_line_coverage = 0.5\n").unwrap();
    let out = bin_in(&member_dir)
        .args([
            "--coverage-report",
            cov.to_str().unwrap(),
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
        ])
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    let rep: Value = serde_json::from_str(&text).unwrap();
    assert!(rep.get("members").is_none(), "{rep}");
    assert!(rep["threshold_violations"]
        .as_array()
        .unwrap()
        .iter()
        .all(|v| v.get("member").is_none()));
    assert!(!text.contains("Per-crate gate summary"));
}

#[cfg(unix)]
#[test]
fn workspace_diff_base_from_cli_runs_with_package_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_workspace(root);
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.name", "Test"][..],
        &["config", "user.email", "t@example.com"][..],
        &["config", "commit.gpgsign", "false"][..],
        &["add", "."][..],
        &["commit", "-m", "base"][..],
    ] {
        run_git(root, args);
    }
    let cov = write_default_cov(root);
    let out = bin_in(root)
        .args([
            "-p",
            "alpha-core",
            "--coverage-report",
            cov.to_str().unwrap(),
            "--diff-base",
            "HEAD",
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
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let rep: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rep["members"].as_array().unwrap().len(), 1);
    assert_eq!(rep["meta"]["coverage_invocations"], json!(0));
}

fn cmd_env_val(cmd: &std::process::Command, key: &str) -> Option<String> {
    cmd.get_envs()
        .find(|(k, _)| k.to_string_lossy().as_ref() == key)
        .and_then(|(_, v)| v.map(|val| val.to_string_lossy().into_owned()))
}

fn cmd_argv(cmd: &std::process::Command) -> Vec<String> {
    cmd.get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn workspace_and_jobs_builders_compose_independently() {
    use rustmetrics::providers::coverage::CoverageProvider;
    use rustmetrics::providers::dead_code::DeadCodeProvider;
    use rustmetrics::providers::unused_deps::UnusedDepsProvider;

    let root = Path::new(".");
    let a = DeadCodeProvider::new("-W dead_code".to_string())
        .with_jobs(Some(4))
        .with_workspace(false)
        .command_for(root);
    let b = DeadCodeProvider::new("-W dead_code".to_string())
        .with_workspace(false)
        .with_jobs(Some(4))
        .command_for(root);
    assert_eq!(cmd_argv(&a), cmd_argv(&b));
    assert_eq!(cmd_env_val(&a, "CARGO_BUILD_JOBS").as_deref(), Some("4"));
    assert!(!cmd_argv(&a).iter().any(|arg| arg == "--workspace"));

    let ws_dc = DeadCodeProvider::new("-W dead_code".to_string())
        .with_workspace(true)
        .with_jobs(Some(4))
        .command_for(root);
    assert_eq!(
        cmd_argv(&ws_dc)
            .iter()
            .filter(|arg| *arg == "--workspace")
            .count(),
        1
    );
    assert_eq!(
        cmd_env_val(&ws_dc, "CARGO_BUILD_JOBS").as_deref(),
        Some("4")
    );

    let cov_cmd = CoverageProvider::with_branch("cargo-llvm-cov".to_string(), false)
        .with_jobs(Some(3))
        .with_workspace(true)
        .command_for(root, false);
    assert_eq!(
        cmd_argv(&cov_cmd)
            .iter()
            .filter(|arg| *arg == "--workspace")
            .count(),
        1
    );
    assert_eq!(
        cmd_env_val(&cov_cmd, "CARGO_BUILD_JOBS").as_deref(),
        Some("3")
    );

    let machete_cmd = UnusedDepsProvider::new("cargo-machete".to_string())
        .with_jobs(Some(5))
        .command_for(root);
    assert_eq!(
        cmd_env_val(&machete_cmd, "CARGO_BUILD_JOBS").as_deref(),
        Some("5")
    );
}

#[cfg(unix)]
fn setup_jobs_fake_cargo(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    write_workspace(root);
    let cov = write_default_cov(root);
    let cfg = write_overrides_toml(root);
    let real_meta = StdCommand::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(real_meta.status.success());
    let meta_path = root.join("meta.json");
    std::fs::write(&meta_path, &real_meta.stdout).unwrap();
    let log = root.join("jobs-argv.log");
    let shim_dir = root.join("shim-jobs");
    write_script(
        &shim_dir,
        "cargo",
        &format!(
            "#!/bin/sh\nprintf '%s\\t%s\\n' \"${{CARGO_BUILD_JOBS:-unset}}\" \"$*\" >> '{}'\ncase \"${{1:-}}\" in\n  metadata) cat '{}' ;;\n  llvm-cov) cat '{}' ;;\n  check) exit 0 ;;\n  *) exit 1 ;;\nesac\n",
            log.display(),
            meta_path.display(),
            cov.display()
        ),
    );
    (shim_dir, cfg, log)
}

#[cfg(unix)]
fn run_jobs_shim_case(
    root: &Path,
    shim_dir: &Path,
    cfg: &Path,
    log: &Path,
    extra: &[&str],
) -> (Value, Vec<(String, String)>) {
    let _ = std::fs::remove_file(log);
    let out = bin_in(root)
        .env("PATH", path_with(shim_dir))
        .args([
            "--workspace",
            "--config",
            cfg.to_str().unwrap(),
            "--meta",
            "--format",
            "json",
        ])
        .args(extra)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let rep: Value = serde_json::from_slice(&out.stdout).unwrap();
    let entries = std::fs::read_to_string(log)
        .unwrap()
        .lines()
        .map(|l| {
            let (j, argv) = l.split_once('\t').unwrap();
            (j.to_string(), argv.to_string())
        })
        .collect();
    (rep, entries)
}

#[cfg(unix)]
#[test]
fn workspace_parallel_providers_and_jobs_compose() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (shim_dir, cfg, log) = setup_jobs_fake_cargo(root);

    let (par, par_log) = run_jobs_shim_case(
        root,
        &shim_dir,
        &cfg,
        &log,
        &["--parallel-providers", "--jobs", "2"],
    );
    assert_eq!(par["meta"]["coverage_invocations"], json!(1));
    assert_eq!(par["threshold_violations"], json!([]));
    assert_eq!(
        member(&par, "legacy-adapter")["thresholds"]["min_line_coverage"],
        json!(0.1)
    );

    let cov: Vec<_> = par_log
        .iter()
        .filter(|(_, argv)| argv.starts_with("llvm-cov"))
        .collect();
    assert_eq!(cov.len(), 1, "{par_log:?}");
    assert_eq!(cov[0].0, "2");
    assert!(cov[0].1.split_whitespace().any(|a| a == "--workspace"));

    let checks: Vec<_> = par_log
        .iter()
        .filter(|(_, argv)| argv.starts_with("check"))
        .collect();
    assert_eq!(checks.len(), 3, "{par_log:?}");
    for (jobs, argv) in &checks {
        assert_eq!(jobs, "2");
        assert!(!argv.split_whitespace().any(|a| a == "--workspace"));
    }

    let meta_calls: Vec<_> = par_log
        .iter()
        .filter(|(_, argv)| argv.starts_with("metadata"))
        .collect();
    assert_eq!(meta_calls.len(), 1);
    assert_eq!(meta_calls[0].0, "2");

    let (seq, _) = run_jobs_shim_case(root, &shim_dir, &cfg, &log, &[]);
    assert_eq!(seq["meta"]["coverage_invocations"], json!(1));
    assert_eq!(par, seq);
}

fn unused_list(m: &Value) -> Vec<Value> {
    m["unused_deps"].as_array().cloned().unwrap_or_default()
}

fn run_machete_sel(root: &Path, cfg: &Path, sel: &[&str]) -> (i32, Value, String) {
    let mut cmd = bin_in(root);
    cmd.env("CARGO_NET_OFFLINE", "true")
        .arg("--format")
        .arg("json")
        .args(["--no-coverage", "--no-dead-code", "--unused-deps"])
        .arg("--config")
        .arg(cfg)
        .args(sel);
    let out = cmd.output().unwrap();
    let code = out.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let value: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (code, value, stderr)
}

fn write_machete_repro_ws(root: &Path) -> PathBuf {
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("crates/a/src")).unwrap();
    std::fs::create_dir_all(root.join("crates/b/src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"mroot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\nmembers = [\".\", \"crates/a\", \"crates/b\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    std::fs::write(root.join("src/lib.rs"), "pub fn r() -> u32 { 1 }\n").unwrap();
    std::fs::write(
        root.join("crates/a/Cargo.toml"),
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nb = { path = \"../b\" }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/a/src/lib.rs"),
        "pub fn a() -> u32 { 1 }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/b/Cargo.toml"),
        "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/b/src/lib.rs"),
        "pub fn b() -> u32 { 2 }\n",
    )
    .unwrap();
    let cfg = root.join("machete.toml");
    std::fs::write(
        &cfg,
        "[providers.coverage]\nenabled = false\n[thresholds]\nmax_unused_deps = 0\n",
    )
    .unwrap();
    cfg
}

#[test]
fn workspace_machete_owner_filter_root_exclude_and_dedup() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cfg = write_machete_repro_ws(root);

    // Root package mroot has 0 unused deps; machete run at root reports a's dep.
    let (code, rep, stderr) = run_machete_sel(root, &cfg, &["-p", "mroot"]);
    assert_eq!(code, 0, "stderr: {stderr} json: {rep}");
    assert_eq!(rep["threshold_violations"], json!([]));
    assert_eq!(unused_list(member(&rep, "mroot")), Vec::<Value>::new());

    // --exclude a must not surface a's unused dep on root either.
    let (code, rep, stderr) = run_machete_sel(root, &cfg, &["--workspace", "--exclude", "a"]);
    assert_eq!(code, 0, "stderr: {stderr} json: {rep}");
    assert_eq!(rep["threshold_violations"], json!([]));
    assert_eq!(rep["unused_deps"].as_array().map_or(0, Vec::len), 0);
    assert_eq!(rep["members"].as_array().unwrap().len(), 2);
    for m in rep["members"].as_array().unwrap() {
        assert!(unused_list(m).is_empty());
    }

    // -p a alone fails with violations only tagged member == "a".
    let (code, rep, stderr) = run_machete_sel(root, &cfg, &["-p", "a"]);
    assert_eq!(code, 1, "stderr: {stderr} json: {rep}");
    let viols = rep["threshold_violations"].as_array().unwrap();
    assert!(!viols.is_empty());
    assert!(viols.iter().all(|v| v["member"] == "a"));

    // Full workspace: a owns the single unused dep; mroot and b are clean and unviolated.
    let (code, rep, stderr) = run_machete_sel(root, &cfg, &["--workspace"]);
    assert_eq!(code, 1, "stderr: {stderr} json: {rep}");
    let viols = rep["threshold_violations"].as_array().unwrap();
    assert_eq!(viols.len(), 1, "unexpected violations: {viols:?}");
    assert_eq!(viols[0]["member"], "a");
    assert_eq!(viols[0]["threshold"], "max_unused_deps");
    let top = rep["unused_deps"].as_array().unwrap();
    assert_eq!(top.len(), 1);
    assert_eq!(top[0]["name"], "b");
    assert_eq!(top[0]["package_name"], "a");
    assert_eq!(top[0]["manifest_path"], "crates/a/Cargo.toml");
    assert_eq!(unused_list(member(&rep, "a")).len(), 1);
    assert!(unused_list(member(&rep, "mroot")).is_empty());
    assert!(unused_list(member(&rep, "b")).is_empty());
}

#[cfg(unix)]
#[test]
fn workspace_machete_dotdot_and_prefix_boundary_fake() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_machete_repro_ws(root);
    // Reuse root-free packages foo and foo-bar to test crates/foo vs crates/foo-bar.
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"rootpkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\nmembers = [\".\", \"crates/foo\", \"crates/foo-bar\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("crates/foo/src")).unwrap();
    std::fs::create_dir_all(root.join("crates/foo-bar/src")).unwrap();
    for (dir_name, pkg) in [("foo", "foo"), ("foo-bar", "foo-bar")] {
        std::fs::write(
            root.join(format!("crates/{dir_name}/Cargo.toml")),
            format!("[package]\nname = \"{pkg}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        )
        .unwrap();
        std::fs::write(
            root.join(format!("crates/{dir_name}/src/lib.rs")),
            "pub fn f() -> u32 { 1 }\n",
        )
        .unwrap();
    }
    let abs_foo_bar_with_dotdot = root.join("crates/foo/../foo-bar/Cargo.toml");
    let script_body = format!(
        "#!/bin/sh\ncase \"$PWD\" in\n  */crates/foo)\n    echo '{{\"crates\":[{{\"package_name\":\"foo-bar\",\"manifest_path\":\"../foo-bar/Cargo.toml\",\"unused\":[\"serde\"],\"ignored_used\":[]}},{{\"package_name\":\"foo-bar\",\"manifest_path\":\"{}\",\"unused\":[\"itoa\"],\"ignored_used\":[]}},{{\"package_name\":\"outside\",\"manifest_path\":\"../../../outside/Cargo.toml\",\"unused\":[\"regex\"],\"ignored_used\":[]}}]}}'\n    ;;\n  */crates/foo-bar)\n    echo '{{\"crates\":[{{\"package_name\":\"foo-bar\",\"manifest_path\":\"./Cargo.toml\",\"unused\":[\"serde\"],\"ignored_used\":[]}},{{\"package_name\":\"foo-bar\",\"manifest_path\":\"./Cargo.toml\",\"unused\":[\"serde\"],\"ignored_used\":[]}}]}}'\n    ;;\n  *)\n    echo '{{\"crates\":[{{\"package_name\":\"foo-bar\",\"manifest_path\":\"./crates/foo-bar/Cargo.toml\",\"unused\":[\"serde\"],\"ignored_used\":[]}}]}}'\n    ;;\nesac\nexit 0\n",
        abs_foo_bar_with_dotdot.to_string_lossy()
    );
    let shim = write_script(&root.join("shim-machete"), "fake-machete", &script_body);
    let cfg = root.join("boundary-machete.toml");
    std::fs::write(
        &cfg,
        format!(
            "[providers.coverage]\nenabled = false\n[providers.unused_deps]\nenabled = true\ncommand = \"{}\"\n[thresholds]\nmax_unused_deps = 0\n",
            shim.to_string_lossy()
        ),
    )
    .unwrap();

    let (code, rep, stderr) = run_machete_sel(root, &cfg, &["--workspace"]);
    assert_eq!(code, 1, "stderr: {stderr} json: {rep}");
    let top = rep["unused_deps"].as_array().unwrap();
    assert_eq!(top.len(), 1, "expected one deduped item: {top:?}");
    assert_eq!(top[0]["name"], "serde");
    assert_eq!(top[0]["package_name"], "foo-bar");
    assert_eq!(top[0]["manifest_path"], "crates/foo-bar/Cargo.toml");
    assert!(unused_list(member(&rep, "foo")).is_empty());
    assert!(unused_list(member(&rep, "rootpkg")).is_empty());
    assert_eq!(unused_list(member(&rep, "foo-bar")).len(), 1);
    let viols = rep["threshold_violations"].as_array().unwrap();
    assert_eq!(viols.len(), 1);
    assert_eq!(viols[0]["member"], "foo-bar");
    for m in rep["members"].as_array().unwrap() {
        for dep in unused_list(m) {
            let mp = dep["manifest_path"].as_str().unwrap();
            assert!(!mp.split('/').any(|seg| seg == ".."), "un-normalized: {mp}");
        }
    }
}
