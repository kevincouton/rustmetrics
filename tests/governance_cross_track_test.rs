//! Cross-track integration gate (I-4): B2b governance `gate_loosened` findings on
//! the merged SARIF, agent, annotate, JUnit, partial-on-error, and baseline tracks.
#![cfg(unix)]

use assert_cmd::Command;
use rustmetrics::config::{Config, ExitCodeMode};
use rustmetrics::model::{ProviderErrorInfo, Report, ThresholdViolation};
use rustmetrics::partial;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Output};

const BASE_CFG: &str = "[providers]\ncoverage = { enabled = false, command = \"cargo-llvm-cov\" }\ndead_code = { enabled = false }\nfunction_size = { enabled = false }\n\n[thresholds]\nmin_line_coverage = 0.85\nmax_function_lines = 100\n";

fn loose_cfg() -> String {
    BASE_CFG
        .replace("min_line_coverage = 0.85", "min_line_coverage = 0.5")
        .replace("max_function_lines = 100", "max_function_lines = 140")
}

fn bin_in(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
    cmd.current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GITHUB_BASE_REF")
        .env_remove("RUSTC_WRAPPER");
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

fn setup_repo(base_cfg: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("lib.rs"), "pub fn x() {}\n").unwrap();
    std::fs::write(dir.path().join("rustmetrics.toml"), base_cfg).unwrap();
    commit_all(dir.path(), "base config");
    dir
}

fn run_raw(dir: &Path, args: &[&str]) -> Output {
    let mut full: Vec<&str> = vec!["--verify-gates-against", "main"];
    full.extend_from_slice(args);
    full.push(dir.to_str().unwrap());
    bin_in(dir).args(&full).output().unwrap()
}

fn key_line(text: &str, dotted: &str) -> usize {
    rustmetrics::config_lines::find_key_line(text, dotted).unwrap()
}

#[test]
fn sarif_gate_loosened_single_rule_exact_locations_and_stable_fingerprints() {
    let dir = setup_repo(BASE_CFG);
    let text = loose_cfg();
    std::fs::write(dir.path().join("rustmetrics.toml"), &text).unwrap();
    let l_cov = key_line(&text, "thresholds.min_line_coverage");
    let l_fn = key_line(&text, "thresholds.max_function_lines");
    assert_ne!(l_cov, l_fn);

    let out = run_raw(dir.path(), &["--format", "sarif"]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "sarif stderr: {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
    let sarif: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let run = &sarif["runs"][0];
    let rules = run["tool"]["driver"]["rules"].as_array().unwrap();
    let rule_ids: Vec<&str> = rules.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(
        rule_ids.iter().filter(|id| **id == "gate_loosened").count(),
        1
    );
    let unique: std::collections::BTreeSet<&&str> = rule_ids.iter().collect();
    assert_eq!(
        unique.len(),
        rule_ids.len(),
        "driver.rules must have unique ids"
    );
    for r in rules {
        assert_eq!(
            r["helpUri"],
            "https://kevincouton.github.io/rustmetrics/#rules"
        );
        assert_eq!(
            r["defaultConfiguration"]["level"],
            r["id"]
                .as_str()
                .map(|id| if id == "dead_code" || id == "unused_deps" {
                    "warning"
                } else {
                    "error"
                })
                .unwrap()
        );
    }

    let results: Vec<&serde_json::Value> = run["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["ruleId"] == "gate_loosened")
        .collect();
    assert_eq!(results.len(), 2);
    let mut fp_by_key: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for res in &results {
        let ri = res["ruleIndex"].as_u64().unwrap() as usize;
        assert_eq!(rules[ri]["id"], "gate_loosened");
        let phys = &res["locations"][0]["physicalLocation"];
        assert_eq!(phys["artifactLocation"]["uri"], "rustmetrics.toml");
        let msg = res["message"]["text"].as_str().unwrap();
        assert!(msg.contains("governance.allow_relax"), "{msg}");
        let key = msg.split_once(':').unwrap().0.to_string();
        let start = phys["region"]["startLine"].as_u64().unwrap();
        let expected = match key.as_str() {
            "thresholds.min_line_coverage" => l_cov as u64,
            "thresholds.max_function_lines" => l_fn as u64,
            other => panic!("unexpected loosened key {other}"),
        };
        assert_eq!(start, expected, "exact changed-key line for {key}");
        let fp = res["partialFingerprints"]["rustmetrics/v1"]
            .as_str()
            .unwrap()
            .to_string();
        fp_by_key.insert(key, (fp, start));
    }
    assert_ne!(
        fp_by_key["thresholds.min_line_coverage"].0,
        fp_by_key["thresholds.max_function_lines"].0
    );

    // Shift lines and verify partialFingerprints stay identical while startLine moves.
    let shifted = format!("# shifted header\n\n\n{text}");
    std::fs::write(dir.path().join("rustmetrics.toml"), &shifted).unwrap();
    let out2 = run_raw(dir.path(), &["--format", "sarif"]);
    assert_eq!(out2.status.code(), Some(1));
    let sarif2: serde_json::Value = serde_json::from_slice(&out2.stdout).unwrap();
    for res in sarif2["runs"][0]["results"].as_array().unwrap() {
        if res["ruleId"] != "gate_loosened" {
            continue;
        }
        let msg = res["message"]["text"].as_str().unwrap();
        let key = msg.split_once(':').unwrap().0.to_string();
        let start = res["locations"][0]["physicalLocation"]["region"]["startLine"]
            .as_u64()
            .unwrap();
        let (fp, old_start) = &fp_by_key[&key];
        assert_eq!(
            res["partialFingerprints"]["rustmetrics/v1"]
                .as_str()
                .unwrap(),
            fp.as_str(),
            "fingerprint stable across line shift for {key}"
        );
        assert_eq!(start, old_start + 3);
    }

    // Official SARIF script structural/schema validation must accept real output.
    let sarif_file = dir.path().join("gov.sarif");
    std::fs::write(&sarif_file, &out.stdout).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/validate_sarif.py");
    match StdCommand::new("python3")
        .arg(script)
        .arg(&sarif_file)
        .output()
    {
        Ok(o) => assert!(
            o.status.success(),
            "validate_sarif failed: {}",
            String::from_utf8_lossy(&o.stderr)
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("python3 unavailable; skipping validate_sarif")
        }
        Err(e) => panic!("spawn python3 failed: {e}"),
    }
}

#[test]
fn agent_format_and_legacy_mode_render_gate_loosened() {
    let dir = setup_repo(BASE_CFG);
    std::fs::write(dir.path().join("rustmetrics.toml"), loose_cfg()).unwrap();
    let out = run_raw(dir.path(), &["--format", "agent"]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "agent stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("gate_loosened"), "{text}");
    assert!(
        text.contains("thresholds.min_line_coverage: 0.85 -> 0.5"),
        "{text}"
    );
    assert!(text.contains("governance.allow_relax"), "{text}");
    assert!(
        text.contains("thresholds.max_function_lines: 100 -> 140"),
        "{text}"
    );

    let legacy = run_raw(
        dir.path(),
        &["--format", "agent", "--exit-code-mode", "legacy"],
    );
    assert_eq!(legacy.status.code(), Some(1));
}

#[test]
fn annotate_emits_stderr_annotations_without_altering_payloads() {
    let dir = setup_repo(BASE_CFG);
    let text = loose_cfg();
    std::fs::write(dir.path().join("rustmetrics.toml"), &text).unwrap();
    let l_cov = key_line(&text, "thresholds.min_line_coverage");

    let plain = run_raw(dir.path(), &["--format", "json"]);
    let ann = run_raw(dir.path(), &["--format", "json", "--annotate"]);
    assert_eq!(plain.status.code(), Some(1));
    assert_eq!(ann.status.code(), Some(1));
    assert_eq!(
        plain.stdout, ann.stdout,
        "stdout JSON bytes must be identical"
    );
    let stderr = String::from_utf8(ann.stderr).unwrap();
    assert!(
        stderr.contains(&format!("file=rustmetrics.toml,line={l_cov}")),
        "{stderr}"
    );
    assert!(stderr.contains("governance.allow_relax"), "{stderr}");

    let o1 = dir.path().join("a.json");
    let o2 = dir.path().join("b.json");
    let f1 = run_raw(
        dir.path(),
        &["--format", "json", "-o", o1.to_str().unwrap()],
    );
    let f2 = run_raw(
        dir.path(),
        &["--format", "json", "--annotate", "-o", o2.to_str().unwrap()],
    );
    assert_eq!(f1.status.code(), Some(1));
    assert_eq!(f2.status.code(), Some(1));
    assert_eq!(f1.stdout, f2.stdout);
    assert_eq!(std::fs::read(&o1).unwrap(), std::fs::read(&o2).unwrap());
}

const JUNIT_PARSE_PY: &str = r#"
import json, sys, xml.etree.ElementTree as ET
root = ET.fromstring(sys.argv[1])
cases = root.findall(".//testcase")
gov = [c for c in cases if c.find("failure") is not None and c.find("failure").get("type") == "gate_loosened"]
suite = root if root.tag == "testsuite" else root.find("testsuite")
print(json.dumps({
    "cases": len(cases),
    "gov": len(gov),
    "gov_msgs": [c.find("failure").text for c in gov],
    "tests_attr": int(suite.get("tests")),
    "failures_attr": int(suite.get("failures")),
}))
"#;

#[test]
fn junit_renders_gate_loosened_failure_testcases() {
    let dir = setup_repo(BASE_CFG);
    std::fs::write(dir.path().join("rustmetrics.toml"), loose_cfg()).unwrap();
    let out = run_raw(dir.path(), &["--format", "junit"]);
    assert_eq!(out.status.code(), Some(1));
    let xml_text = String::from_utf8(out.stdout.clone()).unwrap();
    match StdCommand::new("python3")
        .arg("-c")
        .arg(JUNIT_PARSE_PY)
        .arg(&xml_text)
        .output()
    {
        Ok(o) => {
            assert!(
                o.status.success(),
                "ET parse failed: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
            assert_eq!(
                v["gov"], 2,
                "two gate_loosened failure cases expected: {xml_text}"
            );
            assert_eq!(v["cases"], v["tests_attr"]);
            assert_eq!(v["failures_attr"], 2);
            for m in v["gov_msgs"].as_array().unwrap() {
                let m = m.as_str().unwrap();
                assert!(
                    m.contains("governance.allow_relax") && m.contains("->"),
                    "{m}"
                );
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            assert_eq!(xml_text.matches("<failure ").count(), 2);
            assert_eq!(xml_text.matches("type=\"gate_loosened\"").count(), 2);
        }
        Err(e) => panic!("spawn python3 failed: {e}"),
    }
}

#[test]
fn partial_exit_precedence_violations_beat_timeout_and_fail_open() {
    let mut r = Report::new(PathBuf::from("/tmp"));
    r.threshold_violations.push(ThresholdViolation {
        threshold: "gate_loosened".into(),
        actual: 0.5,
        limit: 0.85,
        detail: "thresholds.min_line_coverage: 0.85 -> 0.5".into(),
        file: Some(PathBuf::from("rustmetrics.toml")),
        line: Some(9),
        member: None,
    });
    r.errors.push(ProviderErrorInfo {
        provider: "coverage".into(),
        kind: "timeout".into(),
        tool: "cargo-llvm-cov".into(),
        message: "timed out".into(),
        remediation: "retry".into(),
        affected_thresholds: vec!["min_line_coverage".into()],
    });
    assert_eq!(
        partial::report_exit_code(&r, true, ExitCodeMode::Standard),
        1
    );
    assert_eq!(
        partial::resolve_partial_exit_code(true, true, true, ExitCodeMode::Standard),
        1
    );
}

#[test]
fn partial_on_error_renders_gate_loosened_and_keeps_exit_1() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("fake-cov.sh");
    let marker = dir.path().join("failcov");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nif [ -f '{}' ]; then echo cov-boom >&2; exit 42; fi\nprintf '%s\\n' '{{\"data\":[{{\"totals\":{{\"lines\":{{\"count\":100,\"covered\":95,\"percent\":95.0}}}}}}]}}'\n",
            marker.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let base = format!(
        "[providers.coverage]\nenabled = true\ncommand = \"{}\"\nbranch = false\n\n[thresholds]\nmin_line_coverage = 0.80\nmax_function_lines = 100\n",
        script.display()
    );
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("lib.rs"), "pub fn x() {}\n").unwrap();
    std::fs::write(dir.path().join("rustmetrics.toml"), &base).unwrap();
    commit_all(dir.path(), "base config");

    let cur = base.replace("max_function_lines = 100", "max_function_lines = 200");
    std::fs::write(dir.path().join("rustmetrics.toml"), cur).unwrap();
    std::fs::write(&marker, "fail").unwrap();

    let args = [
        "--verify-gates-against",
        "main",
        "--partial-on-error",
        "--no-dead-code",
        "--no-function-size",
        "--format",
        "json",
        dir.path().to_str().unwrap(),
    ];
    let out = bin_in(dir.path()).args(args).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let tvs = j["threshold_violations"].as_array().unwrap();
    assert!(tvs.iter().any(|v| v["threshold"] == "gate_loosened"));
    assert!(
        !tvs.iter().any(|v| v["threshold"] == "min_line_coverage"),
        "failed coverage gate must be unevaluated, not violated"
    );
    let errs = j["errors"].as_array().unwrap();
    assert!(!errs.is_empty());
    assert!(errs.iter().any(|e| e["affected_thresholds"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t == "min_line_coverage")));

    let agent_args = [
        "--verify-gates-against",
        "main",
        "--partial-on-error",
        "--no-dead-code",
        "--no-function-size",
        "--format",
        "agent",
        dir.path().to_str().unwrap(),
    ];
    let aout = bin_in(dir.path()).args(agent_args).output().unwrap();
    assert_eq!(
        aout.status.code(),
        Some(1),
        "violations must beat provider errors"
    );
    let text = String::from_utf8(aout.stdout).unwrap();
    assert!(
        text.contains("gate_loosened") && text.contains("governance.allow_relax"),
        "{text}"
    );
    assert!(text.contains("unevaluated"), "{text}");
}

#[test]
fn baseline_update_preserves_b1_coverage_runner_and_governance_keys() {
    let dir = tempfile::tempdir().unwrap();
    let cov_script = dir.path().join("fake-llvm-cov.sh");
    std::fs::write(
        &cov_script,
        "#!/bin/sh\n\nprintf '%s' '{\"data\":[{\"totals\":{\"lines\":{\"count\":10000,\"covered\":9352,\"percent\":93.52},\"branches\":{\"count\":100,\"covered\":80,\"percent\":80.0},\"functions\":{\"count\":10,\"covered\":9,\"percent\":90.0}}}]}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&cov_script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cfg = format!(
        "# keep header\n[providers.coverage]\nenabled = true\ncommand = \"{}\"\nper_file = true\nuncovered_lines = true\nmin_lines_for_lowest = 12\n\n[providers.dead_code]\nenabled = false\n\n[thresholds]\nmin_line_coverage = 0.50\nmax_function_lines = 100\n\n[runner]\npartial_on_error = true\n\n[governance]\nprotected_keys = []\n",
        cov_script.display()
    );
    let path = dir.path().join("rustmetrics.toml");
    std::fs::write(&path, &cfg).unwrap();

    let out = bin_in(dir.path())
        .args([
            "--update-baseline",
            "--config",
            path.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "baseline stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let updated = std::fs::read_to_string(&path).unwrap();
    let expected = cfg.replace("min_line_coverage = 0.50", "min_line_coverage = 0.93");
    assert_eq!(updated, expected, "only numeric value token may change");

    let parsed = Config::from_toml_str(&updated).unwrap();
    assert_eq!(parsed.providers.coverage.min_lines_for_lowest, 12);
    assert!(parsed.providers.coverage.per_file);
    assert!(parsed.providers.coverage.uncovered_lines);
    assert!(parsed.runner.partial_on_error);
    assert!(parsed.governance.protected_keys.is_empty());
    assert_eq!(parsed.thresholds.min_line_coverage, Some(0.93));

    let check = bin_in(dir.path())
        .args([
            "--check-config",
            "--config",
            path.to_str().unwrap(),
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "strict check-config must pass: {}",
        String::from_utf8_lossy(&check.stderr)
    );
}
