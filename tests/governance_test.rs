use assert_cmd::Command;
use std::path::Path;
use std::process::Command as StdCommand;

fn bin_in(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
    cmd.current_dir(dir);
    cmd.env_remove("GIT_DIR");
    cmd.env_remove("GIT_WORK_TREE");
    cmd.env_remove("GITHUB_BASE_REF");
    cmd
}

fn git(dir: &Path, args: &[&str]) {
    let out = StdCommand::new("git")
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("LC_ALL", "C")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn commit_all(dir: &Path, msg: &str) {
    git(dir, &["add", "-A"]);
    git(
        dir,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-q",
            "-m",
            msg,
        ],
    );
}

const BASE_CFG: &str = "[providers]\ncoverage = { enabled = true, command = \"cargo-llvm-cov\", branch = true }\ndead_code = { enabled = true, rustflags = \"-W dead_code\" }\nfunction_size = { enabled = true }\n\n[thresholds]\nmin_line_coverage = 0.85\nmax_function_lines = 100\nmax_dead_code_items = 0\n";

fn setup_repo_with_base(base_cfg: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("lib.rs"), "pub fn x() {}\n").unwrap();
    std::fs::write(dir.path().join("rustmetrics.toml"), base_cfg).unwrap();
    commit_all(dir.path(), "base config");
    dir
}

fn run_json(dir: &Path, extra_args: &[&str]) -> (i32, serde_json::Value, String) {
    let mut full: Vec<&str> = vec![
        "--no-coverage",
        "--no-dead-code",
        "--no-function-size",
        "--format",
        "json",
    ];
    full.extend_from_slice(extra_args);
    full.push(dir.to_str().unwrap());
    let out = bin_in(dir).args(&full).output().unwrap();
    let code = out.status.code().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    let json = if stdout.trim().is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{stdout}"))
    };
    (code, json, stderr)
}

fn gov_violations(json: &serde_json::Value) -> Vec<&serde_json::Value> {
    json["threshold_violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["threshold"] == "gate_loosened")
        .collect()
}

#[test]
fn lowering_min_line_coverage_blocked_with_file_line_and_formats() {
    let dir = setup_repo_with_base(BASE_CFG);
    let cfg_text = "# leading comment\n[providers]\ncoverage = { enabled = true, command = \"cargo-llvm-cov\", branch = true }\ndead_code = { enabled = true, rustflags = \"-W dead_code\" }\nfunction_size = { enabled = true }\n\n[thresholds]\nmin_line_coverage = 0.75 # lowered\nmax_function_lines = 100\nmax_dead_code_items = 0\n";
    std::fs::write(dir.path().join("rustmetrics.toml"), cfg_text).unwrap();

    let (code, json, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1);
    let v = gov_violations(&json);
    assert_eq!(v.len(), 1);
    assert!(v[0]["detail"]
        .as_str()
        .unwrap()
        .contains("thresholds.min_line_coverage: 0.85 -> 0.75"));
    assert!(v[0]["detail"].as_str().unwrap().contains(
        "restore threshold or get explicit maintainer override via governance.allow_relax"
    ));
    assert_eq!(v[0]["actual"], 0.75);
    assert_eq!(v[0]["limit"], 0.85);
    assert_eq!(v[0]["file"], "rustmetrics.toml");
    assert_eq!(v[0]["line"], 8);

    // Markdown, HTML, SARIF, and human formats all surface the violation detail/hint.
    for fmt in ["markdown", "html", "sarif", "human"] {
        let out = bin_in(dir.path())
            .args([
                "--verify-gates-against",
                "main",
                "--no-coverage",
                "--no-dead-code",
                "--no-function-size",
                "--format",
                fmt,
                dir.path().to_str().unwrap(),
            ])
            .assert()
            .code(1);
        let body = String::from_utf8(out.get_output().stdout.clone()).unwrap();
        if fmt == "sarif" {
            let sarif: serde_json::Value = serde_json::from_str(&body).unwrap();
            let results = sarif["runs"][0]["results"].as_array().unwrap();
            assert!(results.iter().any(|r| r["ruleId"] == "gate_loosened"
                && r["message"]["text"]
                    .as_str()
                    .unwrap()
                    .contains("0.85 -> 0.75")
                && r["message"]["text"]
                    .as_str()
                    .unwrap()
                    .contains("governance.allow_relax")));
        } else {
            assert!(body.contains("gate_loosened"), "{fmt}: {body}");
            assert!(body.contains("governance.allow_relax"), "{fmt}: {body}");
        }
    }

    // Legacy mode still exits 1 on threshold/policy violations.
    bin_in(dir.path())
        .args([
            "--verify-gates-against",
            "main",
            "--exit-code-mode",
            "legacy",
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            dir.path().to_str().unwrap(),
        ])
        .assert()
        .code(1);
}

#[test]
fn raising_max_lines_unsetting_max_items_disabling_provider_and_rustflags_all_blocked() {
    let dir = setup_repo_with_base(BASE_CFG);

    // 1. Raise max_function_lines.
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        BASE_CFG.replace("max_function_lines = 100", "max_function_lines = 500"),
    )
    .unwrap();
    let (code, json, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1);
    let v = gov_violations(&json);
    assert_eq!(v.len(), 1);
    assert!(v[0]["detail"]
        .as_str()
        .unwrap()
        .contains("thresholds.max_function_lines: 100 -> 500"));

    // 2. Remove max_dead_code_items (set to unset/None).
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        BASE_CFG.replace("max_dead_code_items = 0\n", ""),
    )
    .unwrap();
    let (code, json, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1);
    let v = gov_violations(&json);
    assert_eq!(v.len(), 1);
    assert!(v[0]["detail"]
        .as_str()
        .unwrap()
        .contains("thresholds.max_dead_code_items: 0 -> unset"));
    assert_eq!(v[0]["line"], 6); // falls back to [thresholds] header line

    // 3a. Disable dead_code.enabled in an inline provider table.
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        BASE_CFG.replace(
            "dead_code = { enabled = true, rustflags = \"-W dead_code\" }",
            "dead_code = { enabled = false, rustflags = \"-W dead_code\" }",
        ),
    )
    .unwrap();
    let (code, json, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1);
    let v = gov_violations(&json);
    assert_eq!(v.len(), 1);
    assert!(v[0]["detail"]
        .as_str()
        .unwrap()
        .contains("providers.dead_code.enabled: true -> false"));
    assert_eq!(v[0]["line"], 3);

    // 3b. Disable dead_code.enabled in [providers.dead_code] sub-table.
    let sub_cfg = "[thresholds]\nmin_line_coverage = 0.85\nmax_function_lines = 100\nmax_dead_code_items = 0\n\n[providers.dead_code]\nenabled = false\n";
    std::fs::write(dir.path().join("rustmetrics.toml"), sub_cfg).unwrap();
    let (code, json, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1);
    let v = gov_violations(&json);
    assert_eq!(v.len(), 1);
    assert!(v[0]["detail"]
        .as_str()
        .unwrap()
        .contains("providers.dead_code.enabled: true -> false"));
    assert_eq!(v[0]["line"], 7);

    // Removing min_line_coverage line entirely (serde default 0.80 hides it in Config alone) still blocked.
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        BASE_CFG.replace("min_line_coverage = 0.85\n", ""),
    )
    .unwrap();
    let (code, json, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1);
    assert!(gov_violations(&json)[0]["detail"]
        .as_str()
        .unwrap()
        .contains("thresholds.min_line_coverage: 0.85 -> unset"));
}

#[test]
fn stricter_changes_allowed_and_exit_zero() {
    let dir = setup_repo_with_base(BASE_CFG);
    let cfg = BASE_CFG.replace(
        "min_line_coverage = 0.85",
        "min_line_coverage = 0.92\nmax_function_statements = 40\nmin_branch_coverage = 0.5",
    );
    std::fs::write(dir.path().join("rustmetrics.toml"), cfg).unwrap();
    let (code, json, stderr) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(gov_violations(&json).is_empty());
}

#[test]
fn rustflags_change_to_allow_is_flagged() {
    let dir = setup_repo_with_base(BASE_CFG);
    for bad_flags in ["-A dead_code", "--cap-lints allow"] {
        let cfg = BASE_CFG.replace("-W dead_code", bad_flags);
        std::fs::write(dir.path().join("rustmetrics.toml"), cfg).unwrap();
        let (code, json, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
        assert_eq!(code, 1);
        assert!(gov_violations(&json)[0]["detail"]
            .as_str()
            .unwrap()
            .contains("providers.dead_code.rustflags:"));
    }
}

#[test]
fn governance_config_verify_against_allow_relax_and_protected_keys() {
    let dir = setup_repo_with_base(BASE_CFG);

    // Config-only verify_against with allow_relax = true suppresses violations (note on stderr).
    let cfg = BASE_CFG.replace("min_line_coverage = 0.85", "min_line_coverage = 0.60")
        + "\n[governance]\nverify_against = \"main\"\nallow_relax = true\n";
    std::fs::write(dir.path().join("rustmetrics.toml"), cfg).unwrap();
    let (code, json, stderr) = run_json(dir.path(), &[]);
    assert_eq!(code, 0, "{stderr}");
    assert!(gov_violations(&json).is_empty());
    assert!(stderr.contains("allow_relax"), "{stderr}");

    // protected_keys limits protection to listed keys only.
    let cfg = BASE_CFG
        .replace("min_line_coverage = 0.85", "min_line_coverage = 0.60")
        .replace("max_function_lines = 100", "max_function_lines = 400")
        + "\n[governance]\nverify_against = \"main\"\nprotected_keys = [\"min_line_coverage\"]\n";
    std::fs::write(dir.path().join("rustmetrics.toml"), cfg).unwrap();
    let (code, json, _) = run_json(dir.path(), &[]);
    assert_eq!(code, 1);
    let v = gov_violations(&json);
    assert_eq!(v.len(), 1);
    assert!(v[0]["detail"]
        .as_str()
        .unwrap()
        .contains("min_line_coverage"));

    // CLI --verify-gates-against overrides a broken config verify_against.
    let cfg_ok = BASE_CFG.to_string() + "\n[governance]\nverify_against = \"does-not-exist-ref\"\n";
    std::fs::write(dir.path().join("rustmetrics.toml"), cfg_ok).unwrap();
    let (code, _, stderr) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 0, "{stderr}");
}

#[test]
fn config_deleted_on_pr_drops_explicit_thresholds_vs_default() {
    let dir = setup_repo_with_base(BASE_CFG.replace("0.85", "0.95").as_str());
    std::fs::remove_file(dir.path().join("rustmetrics.toml")).unwrap();
    let (code, json, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1);
    let v = gov_violations(&json);
    assert_eq!(v.len(), 3); // all 3 explicit threshold lines removed
    let min_v = v
        .iter()
        .find(|item| {
            item["detail"]
                .as_str()
                .unwrap()
                .contains("thresholds.min_line_coverage: 0.95 -> unset")
        })
        .expect("min_line_coverage removal reported");
    assert_eq!(min_v["file"], "rustmetrics.toml");
    assert!(v[0]["line"].is_number());
}

#[test]
fn base_without_config_compares_against_defaults() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("lib.rs"), "pub fn x() {}\n").unwrap();
    commit_all(dir.path(), "no config yet");

    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmin_line_coverage = 0.50\n",
    )
    .unwrap();
    let (code, json, stderr) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1, "{stderr}");
    assert_eq!(gov_violations(&json).len(), 1);
    assert!(stderr.contains("built-in Config::default()"));
}

#[test]
fn nonexistent_ref_exits_3_and_legacy_exits_1() {
    let dir = setup_repo_with_base(BASE_CFG);
    let out = bin_in(dir.path())
        .args([
            "--verify-gates-against",
            "no-such-branch-xyz",
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(out.stdout.is_empty(), "no partial report on tool/git error");
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.contains("fetch-depth: 0") || err.contains("fetch"),
        "{err}"
    );

    bin_in(dir.path())
        .args([
            "--verify-gates-against",
            "no-such-branch-xyz",
            "--exit-code-mode",
            "legacy",
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            dir.path().to_str().unwrap(),
        ])
        .assert()
        .code(1);
}

#[test]
fn flag_injection_ref_strings_rejected_without_touching_git() {
    let dir = setup_repo_with_base(BASE_CFG);
    let target = dir.path().join("pwned-file");
    let evil = format!("--verify-gates-against=--output={}", target.display());
    bin_in(dir.path())
        .args([
            evil.as_str(),
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            dir.path().to_str().unwrap(),
        ])
        .assert()
        .code(2);
    assert!(
        !target.exists(),
        "git must never interpret ref as --output option"
    );

    // Via TOML config value (bypasses clap hyphen-value guard) must also exit 2.
    let cfg = format!(
        "{BASE_CFG}\n[governance]\nverify_against = \"--output={}\"\n",
        target.display()
    );
    std::fs::write(dir.path().join("rustmetrics.toml"), cfg).unwrap();
    let out = bin_in(dir.path())
        .args([
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(!target.exists());
}

#[test]
fn monorepo_subdirectory_config_resolved_from_repo_root() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let sub = dir.path().join("crates/sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("rustmetrics.toml"), BASE_CFG).unwrap();
    commit_all(dir.path(), "monorepo base");

    std::fs::write(
        sub.join("rustmetrics.toml"),
        BASE_CFG.replace("min_line_coverage = 0.85", "min_line_coverage = 0.70"),
    )
    .unwrap();

    // Run from a different CWD (repo root / other folder) with subdir crate_root.
    let out = bin_in(dir.path())
        .args([
            "--verify-gates-against",
            "main",
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            "crates/sub",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let v = gov_violations(&json);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0]["file"], "crates/sub/rustmetrics.toml");
}

#[test]
fn governance_schema_and_print_effective_config_round_trip() {
    let schema: serde_json::Value =
        serde_json::from_str(&rustmetrics::config_schema_json().unwrap()).unwrap();
    let gov_def = &schema["$defs"]["GovernanceConfig"];
    assert_eq!(gov_def["additionalProperties"], false);
    let props: Vec<&str> = gov_def["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert!(props.contains(&"verify_against"));
    assert!(props.contains(&"allow_relax"));
    assert!(props.contains(&"protected_keys"));

    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("cfg.toml");
    std::fs::write(
        &cfg,
        "[governance]\nverify_against = \"origin/main\"\nallow_relax = false\nprotected_keys = [\"min_line_coverage\"]\n",
    )
    .unwrap();
    let out = bin_in(dir.path())
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--print-effective-config",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let parsed: rustmetrics::Config = toml::from_str(&text).unwrap();
    assert_eq!(
        parsed.governance.verify_against.as_deref(),
        Some("origin/main")
    );
    assert_eq!(parsed.governance.protected_keys, vec!["min_line_coverage"]);
}
