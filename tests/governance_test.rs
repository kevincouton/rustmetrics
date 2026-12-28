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

#[test]
fn i2_protected_keys_typo_fails_closed_with_exit_2_and_legacy_1() {
    let dir = setup_repo_with_base(BASE_CFG);
    let loosened = BASE_CFG
        .replace("min_line_coverage = 0.85", "min_line_coverage = 0.50")
        .replace("max_function_lines = 100", "max_function_lines = 400");

    for bad_list in [
        "[\"min_line_coverge\"]",
        "[\"\"]",
        "[\"nonexistent_group\"]",
    ] {
        let cfg = format!(
            "{loosened}\n[governance]\nverify_against = \"main\"\nprotected_keys = {bad_list}\n"
        );
        std::fs::write(dir.path().join("rustmetrics.toml"), cfg).unwrap();

        // Standard mode: config error exit 2 (never exit 0 or pass).
        let out = bin_in(dir.path())
            .args([
                "--verify-gates-against",
                "main",
                "--no-coverage",
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "bad_list={bad_list}");
        assert!(out.stdout.is_empty());
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains("protected_keys"), "{err}");
        if bad_list.contains("min_line_coverge") {
            assert!(err.contains("min_line_coverge"), "{err}");
            assert!(
                err.contains("min_line_coverage"),
                "suggests valid key: {err}"
            );
        }

        // Legacy mode via CLI -> exit 1.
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

        // --check-config also rejects it with exit 2.
        bin_in(dir.path()).args(["--check-config"]).assert().code(2);
    }

    // Legacy mode from TOML [exit_codes].mode = "legacy" is also honored.
    let cfg = format!(
        "{loosened}\n[exit_codes]\nmode = \"legacy\"\n[governance]\nprotected_keys = [\"min_line_coverge\"]\n"
    );
    std::fs::write(dir.path().join("rustmetrics.toml"), cfg).unwrap();
    let out = bin_in(dir.path())
        .args([
            "--verify-gates-against",
            "main",
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));

    // Even allow_relax = true cannot mask an invalid protected_keys entry.
    let cfg_relax = format!(
        "{loosened}\n[governance]\nallow_relax = true\nprotected_keys = [\"min_line_coverge\"]\n"
    );
    std::fs::write(dir.path().join("rustmetrics.toml"), cfg_relax).unwrap();
    bin_in(dir.path())
        .args([
            "--verify-gates-against",
            "main",
            "--no-coverage",
            "--no-dead-code",
            "--no-function-size",
            dir.path().to_str().unwrap(),
        ])
        .assert()
        .code(2);
}

#[test]
fn i2_protected_keys_unset_explicit_empty_and_alias_forms() {
    let dir = setup_repo_with_base(BASE_CFG);
    // Loosen two thresholds AND dead_code.enabled to verify whitelist filtering.
    let loosened = BASE_CFG
        .replace("min_line_coverage = 0.85", "min_line_coverage = 0.50")
        .replace("max_function_lines = 100", "max_function_lines = 400")
        .replace(
            "dead_code = { enabled = true, rustflags = \"-W dead_code\" }",
            "dead_code = { enabled = false, rustflags = \"-A dead_code\" }",
        );

    // 1. protected_keys unset -> protect ALL (brief default `[]` = protect all).
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        format!("{loosened}\n[governance]\nverify_against = \"main\"\n"),
    )
    .unwrap();
    let (code, json, _) = run_json(dir.path(), &[]);
    assert_eq!(code, 1);
    assert_eq!(gov_violations(&json).len(), 4);

    // 2. Explicit protected_keys = [] -> ALSO protect ALL (brief: "empty = protect ALL").
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        format!("{loosened}\n[governance]\nverify_against = \"main\"\nprotected_keys = []\n"),
    )
    .unwrap();
    let (code, json, _) = run_json(dir.path(), &[]);
    assert_eq!(code, 1);
    assert_eq!(gov_violations(&json).len(), 4);

    // 3. Group name "thresholds" protects all thresholds only (not providers).
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        format!("{loosened}\n[governance]\nverify_against = \"main\"\nprotected_keys = [\"thresholds\"]\n"),
    )
    .unwrap();
    let (code, json, _) = run_json(dir.path(), &[]);
    assert_eq!(code, 1);
    let v = gov_violations(&json);
    assert_eq!(v.len(), 2);
    assert!(v
        .iter()
        .all(|item| item["detail"].as_str().unwrap().contains("thresholds.")));

    // 4. Bare "rustflags", short "dead_code.enabled", and full dotted aliases all valid.
    for (entry, needle, count) in [
        ("\"rustflags\"", "providers.dead_code.rustflags", 1),
        ("\"dead_code.enabled\"", "providers.dead_code.enabled", 1),
        (
            "\"providers.dead_code.enabled\"",
            "providers.dead_code.enabled",
            1,
        ),
        ("\"providers\"", "providers.", 2),
    ] {
        std::fs::write(
            dir.path().join("rustmetrics.toml"),
            format!(
                "{loosened}\n[governance]\nverify_against = \"main\"\nprotected_keys = [{entry}]\n"
            ),
        )
        .unwrap();
        let (code, json, stderr) = run_json(dir.path(), &[]);
        assert_eq!(code, 1, "entry={entry} stderr={stderr}");
        let v = gov_violations(&json);
        assert_eq!(v.len(), count, "entry={entry}");
        assert!(v
            .iter()
            .any(|item| item["detail"].as_str().unwrap().contains(needle)));
    }
}

#[test]
fn i3_deleted_custom_base_config_path_detected_and_unrelated_toml_ignored() {
    // Case A: custom configs/gate.toml committed at base, deleted on PR.
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(dir.path().join("configs")).unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn x() {}\n").unwrap();
    let base_custom = BASE_CFG
        .replace("max_function_lines = 100", "max_function_lines = 50")
        .replace("min_line_coverage = 0.85", "min_line_coverage = 0.90");
    std::fs::write(dir.path().join("configs/gate.toml"), base_custom).unwrap();
    commit_all(dir.path(), "base with custom config path");

    std::fs::remove_file(dir.path().join("configs/gate.toml")).unwrap();
    let (code, json, stderr) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1, "stderr={stderr}");
    let v = gov_violations(&json);
    assert!(v.iter().any(|item| item["detail"]
        .as_str()
        .unwrap()
        .contains("thresholds.max_function_lines: 50 ->")));
    assert!(stderr.contains("configs/gate.toml"), "{stderr}");
    assert!(v.iter().all(|item| item["line"].is_number()));

    // Case B: config moved to a different path on PR, base config at configs/gate.toml.
    git(dir.path(), &["checkout", "--", "configs/gate.toml"]);
    std::fs::remove_file(dir.path().join("configs/gate.toml")).unwrap();
    std::fs::create_dir_all(dir.path().join("custom")).unwrap();
    std::fs::write(dir.path().join("custom/moved.toml"), base_custom_for_move()).unwrap();
    let (code2, json2, stderr2) = run_json(
        dir.path(),
        &[
            "--verify-gates-against",
            "main",
            "--config",
            "custom/moved.toml",
        ],
    );
    assert_eq!(code2, 1, "stderr={stderr2}");
    let v2 = gov_violations(&json2);
    assert_eq!(v2.len(), 1);
    assert!(v2[0]["detail"]
        .as_str()
        .unwrap()
        .contains("thresholds.min_line_coverage: 0.9 -> 0.5"));
    assert_eq!(v2[0]["file"], "custom/moved.toml");

    // Case C: unrelated TOML files in base tree must NOT be picked as config or error.
    let clean_dir = tempfile::tempdir().unwrap();
    git(clean_dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(
        clean_dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        clean_dir.path().join("rustfmt.toml"),
        "edition = \"2021\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(clean_dir.path().join("tests/fixtures")).unwrap();
    std::fs::write(
        clean_dir.path().join("tests/fixtures/broken.toml"),
        "not = [valid = toml\n",
    )
    .unwrap();
    commit_all(clean_dir.path(), "only unrelated toml files");
    std::fs::write(
        clean_dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmin_line_coverage = 0.90\n",
    )
    .unwrap();
    let (code3, json3, stderr3) = run_json(clean_dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code3, 0, "stderr={stderr3}");
    assert!(gov_violations(&json3).is_empty());
    assert!(stderr3.contains("built-in Config::default()"), "{stderr3}");
}

fn base_custom_for_move() -> String {
    BASE_CFG
        .replace("max_function_lines = 100", "max_function_lines = 50")
        .replace("min_line_coverage = 0.85", "min_line_coverage = 0.5")
}

#[test]
fn m4_governance_ref_preflight_fails_before_spawning_providers() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let marker = dir.path().join("cov-ran.marker");
    let script = dir.path().join("fake-cov.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ntouch '{}'\nprintf '%s' '{{\"data\":[{{\"totals\":{{\"lines\":{{\"count\":100,\"covered\":95,\"percent\":95.0}},\"branches\":{{\"count\":0,\"covered\":0,\"percent\":0.0}},\"functions\":{{\"count\":10,\"covered\":10,\"percent\":100.0}}}}}}]}}'\n",
            marker.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let base_cfg = format!(
        "[providers]\ncoverage = {{ enabled = true, command = \"{}\", branch = false }}\n\n[thresholds]\nmin_line_coverage = 0.80\n",
        script.display()
    );
    std::fs::write(dir.path().join("rustmetrics.toml"), &base_cfg).unwrap();
    commit_all(dir.path(), "base");

    // Missing base ref commit -> exit 3 BEFORE coverage provider runs.
    let out = bin_in(dir.path())
        .args([
            "--verify-gates-against",
            "no-such-branch-xyz",
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(out.stdout.is_empty());
    assert!(
        !marker.exists(),
        "providers must not run when base ref is missing"
    );

    // Invalid ref syntax from TOML config -> exit 2 BEFORE providers run.
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        format!("{base_cfg}\n[governance]\nverify_against = \"bad ref\"\n"),
    )
    .unwrap();
    let out2 = bin_in(dir.path())
        .args([
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out2.status.code(), Some(2));
    assert!(
        !marker.exists(),
        "providers must not run on invalid ref syntax"
    );

    // Sanity check: valid ref DOES run the fake coverage script (marker exists).
    let out3 = bin_in(dir.path())
        .args([
            "--verify-gates-against",
            "main",
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out3.status.success(),
        "{}",
        String::from_utf8_lossy(&out3.stderr)
    );
    assert!(
        marker.exists(),
        "fake coverage script must run on valid ref"
    );
}

#[test]
fn m7_measurement_weakening_branch_and_command_flagged_and_protectable() {
    let dir = setup_repo_with_base(BASE_CFG);

    // coverage.branch true -> false weakens measurement.
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        BASE_CFG.replace("branch = true", "branch = false"),
    )
    .unwrap();
    let (code, json, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1);
    assert!(gov_violations(&json)[0]["detail"]
        .as_str()
        .unwrap()
        .contains("providers.coverage.branch: true -> false"));

    // coverage.command change flagged; scoped protected_keys can opt out.
    let cmd_changed = BASE_CFG.replace(
        "command = \"cargo-llvm-cov\"",
        "command = \"fake-cov-wrapper\"",
    );
    std::fs::write(dir.path().join("rustmetrics.toml"), &cmd_changed).unwrap();
    let (code2, json2, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code2, 1);
    assert!(gov_violations(&json2)[0]["detail"]
        .as_str()
        .unwrap()
        .contains("providers.coverage.command"));

    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        format!("{cmd_changed}\n[governance]\nprotected_keys = [\"min_line_coverage\"]\n"),
    )
    .unwrap();
    let (code3, json3, _) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code3, 0);
    assert!(gov_violations(&json3).is_empty());
}

fn init_repo_with_files(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("lib.rs"), "pub fn x() {}\n").unwrap();
    for (rel, content) in files {
        let full = dir.path().join(rel);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }
    commit_all(dir.path(), "base commit");
    dir
}

#[test]
fn n1_added_config_never_compared_against_unrelated_example_toml() {
    // Base has no rustmetrics.toml at candidate paths, only an example fixture TOML.
    let dir = init_repo_with_files(&[(
        "examples/configs/relaxed.toml",
        "[thresholds]\nmax_function_lines = 40\n",
    )]);
    // PR adds a default-valued rustmetrics.toml (committed on branch pr -> status `A`).
    git(dir.path(), &["checkout", "-q", "-b", "pr"]);
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmin_line_coverage = 0.80\nmax_function_lines = 100\nmax_dead_code_items = 0\n",
    )
    .unwrap();
    commit_all(dir.path(), "add default rustmetrics.toml");

    let (code, json, stderr) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(gov_violations(&json).is_empty(), "json={json}");
    assert!(stderr.contains("built-in Config::default()"), "{stderr}");
}

#[test]
fn n1_deleted_or_renamed_custom_config_at_base_still_caught() {
    // Case A: custom configs/team.toml deleted on PR (committed `D`), default config added (`A`).
    let dir = init_repo_with_files(&[(
        "configs/team.toml",
        "[thresholds]\nmax_function_lines = 40\nmin_line_coverage = 0.80\n",
    )]);
    git(dir.path(), &["checkout", "-q", "-b", "pr"]);
    std::fs::remove_file(dir.path().join("configs/team.toml")).unwrap();
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmax_function_lines = 100\nmin_line_coverage = 0.80\n",
    )
    .unwrap();
    commit_all(dir.path(), "replace custom team config with default config");

    let (code, json, stderr) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1, "stderr={stderr}");
    let v = gov_violations(&json);
    assert!(v.iter().any(|item| item["detail"]
        .as_str()
        .unwrap()
        .contains("thresholds.max_function_lines: 40 -> 100")));
    assert!(stderr.contains("configs/team.toml"), "{stderr}");

    // Case B: git mv rename to a new custom path (committed `R100`), current run uses defaults.
    git(dir.path(), &["checkout", "-q", "main"]);
    git(dir.path(), &["checkout", "-q", "-b", "rename-pr"]);
    std::fs::create_dir_all(dir.path().join("renamed")).unwrap();
    git(
        dir.path(),
        &["mv", "configs/team.toml", "renamed/team-moved.toml"],
    );
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmax_function_lines = 100\nmin_line_coverage = 0.80\n",
    )
    .unwrap();
    commit_all(dir.path(), "rename custom config and add default config");

    let (code2, json2, stderr2) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code2, 1, "stderr={stderr2}");
    assert!(gov_violations(&json2).iter().any(|item| item["detail"]
        .as_str()
        .unwrap()
        .contains("thresholds.max_function_lines: 40 -> 100")));
}

#[test]
fn n1_rename_and_delete_with_spaces_and_non_ascii_paths() {
    // Committed rename (`R100`) of a path containing spaces and non-ASCII UTF-8.
    let dir = init_repo_with_files(&[(
        "configs/équipe gate.toml",
        "[thresholds]\nmax_function_lines = 40\n",
    )]);
    git(dir.path(), &["checkout", "-q", "-b", "pr"]);
    git(
        dir.path(),
        &[
            "mv",
            "configs/équipe gate.toml",
            "configs/équipe moved.toml",
        ],
    );
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmax_function_lines = 100\n",
    )
    .unwrap();
    commit_all(dir.path(), "rename config with spaces and accents");

    let (code, json, stderr) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 1, "stderr={stderr}");
    assert!(stderr.contains("équipe gate.toml"), "{stderr}");
    assert!(gov_violations(&json).iter().any(|item| item["detail"]
        .as_str()
        .unwrap()
        .contains("thresholds.max_function_lines: 40 -> 100")));

    // Uncommitted deletion of a path containing spaces (status `D` in worktree diff).
    std::fs::remove_file(dir.path().join("configs/équipe moved.toml")).unwrap();
    let (code2, json2, stderr2) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code2, 1, "stderr={stderr2}");
    assert!(gov_violations(&json2).iter().any(|item| item["detail"]
        .as_str()
        .unwrap()
        .contains("thresholds.max_function_lines: 40 -> 100")));
}

#[test]
fn n1_multiple_unrelated_deleted_tomls_never_cause_false_positive() {
    // Case A: several deleted non-policy TOMLs (incl. Cargo.toml excluded + invalid TOML).
    let dir = init_repo_with_files(&[
        (
            "Cargo.toml",
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\n",
        ),
        ("rustfmt.toml", "edition = \"2021\"\n"),
        ("clippy.toml", "msrv = \"1.85.0\"\n"),
        ("broken dir/bad.toml", "not = [valid = toml\n"),
    ]);
    git(dir.path(), &["checkout", "-q", "-b", "pr"]);
    for rel in [
        "Cargo.toml",
        "rustfmt.toml",
        "clippy.toml",
        "broken dir/bad.toml",
    ] {
        std::fs::remove_file(dir.path().join(rel)).unwrap();
    }
    std::fs::write(
        dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmin_line_coverage = 0.80\nmax_function_lines = 100\n",
    )
    .unwrap();
    commit_all(
        dir.path(),
        "delete tooling tomls and add default rustmetrics config",
    );

    let (code, json, stderr) = run_json(dir.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(gov_violations(&json).is_empty(), "json={json}");
    assert!(stderr.contains("built-in Config::default()"), "{stderr}");

    // Case B: two distinct deleted policy configs are ambiguous -> deterministic Config::default().
    let amb = init_repo_with_files(&[
        ("configs/a.toml", "[thresholds]\nmax_function_lines = 30\n"),
        ("configs/b.toml", "[thresholds]\nmax_function_lines = 45\n"),
    ]);
    git(amb.path(), &["checkout", "-q", "-b", "pr"]);
    std::fs::remove_file(amb.path().join("configs/a.toml")).unwrap();
    std::fs::remove_file(amb.path().join("configs/b.toml")).unwrap();
    std::fs::write(
        amb.path().join("rustmetrics.toml"),
        "[thresholds]\nmax_function_lines = 100\n",
    )
    .unwrap();
    commit_all(
        amb.path(),
        "delete two custom configs and add default config",
    );

    let (code2, json2, stderr2) = run_json(amb.path(), &["--verify-gates-against", "main"]);
    assert_eq!(code2, 0, "stderr={stderr2}");
    assert!(gov_violations(&json2).is_empty(), "json={json2}");
    assert!(stderr2.contains("multiple distinct"), "{stderr2}");
    assert!(stderr2.contains("built-in Config::default()"), "{stderr2}");
}
