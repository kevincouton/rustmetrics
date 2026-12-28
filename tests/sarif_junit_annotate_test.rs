use assert_cmd::Command;
use rustmetrics::model::{
    CoverageSummary, DeadCodeItem, FunctionMetric, ProviderErrorInfo, Report, ThresholdViolation,
    UnusedDependency,
};
use rustmetrics::reporter::reporter_for;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

fn rich_report() -> Report {
    let mut r = Report::new(PathBuf::from("/var/tmp/build-root/demo"));
    r.coverage = Some(CoverageSummary {
        line_rate: 0.5,
        branch_rate: None,
        function_rate: Some(0.6),
        lines_covered: 50,
        lines_total: 100,
    });
    r.diff_coverage = Some(rustmetrics::model::DiffCoverage {
        base_ref: "origin/main".into(),
        lines_changed: 20,
        lines_covered: 5,
        line_rate: 0.25,
    });
    r.function_sizes.push(FunctionMetric {
        file: PathBuf::from("src/lib.rs"),
        name: "big_fn".into(),
        line_start: 20,
        line_end: 145,
        line_count: 126,
        statement_count: 60,
    });
    r.dead_code.push(DeadCodeItem {
        file: PathBuf::from("/var/tmp/build-root/demo/src/old.rs"),
        name: "stale_fn".into(),
        item_kind: "function".into(),
        line: 12,
        column: 4,
    });
    r.unused_deps.push(UnusedDependency {
        manifest_path: PathBuf::from("Cargo.toml"),
        package_name: "demo".into(),
        name: "unused-crate".into(),
    });
    r.threshold_violations = vec![
        ThresholdViolation {
            threshold: "max_function_lines".into(),
            actual: 126.0,
            limit: 100.0,
            detail: "big_fn has 126 lines".into(),
            file: Some(PathBuf::from("/var/tmp/build-root/demo/src/lib.rs")),
            line: Some(20),
            member: None,
        },
        ThresholdViolation {
            threshold: "min_line_coverage".into(),
            actual: 0.5,
            limit: 0.8,
            detail: "line coverage 50% is below 80%".into(),
            file: None,
            line: None,
            member: None,
        },
        ThresholdViolation {
            threshold: "min_diff_coverage".into(),
            actual: 0.25,
            limit: 0.8,
            detail: "diff line coverage 25% is below 80%".into(),
            file: None,
            line: None,
            member: None,
        },
        // Future cross-track violation from B2b — must still resolve ruleId.
        ThresholdViolation {
            threshold: "gate_loosened".into(),
            actual: 70.0,
            limit: 80.0,
            detail: "gate loosened".into(),
            file: Some(PathBuf::from("src/lib.rs")),
            line: Some(10),
            member: None,
        },
    ];
    r.errors.push(ProviderErrorInfo {
        provider: "coverage".into(),
        kind: "execution_failed".into(),
        tool: "cargo-llvm-cov".into(),
        message: "summary failed with 100% & <tags>".into(),
        remediation: "install llvm-cov".into(),
        affected_thresholds: vec!["min_branch_coverage".into()],
    });
    r.errors.push(ProviderErrorInfo {
        provider: "coverage".into(),
        kind: "execution_failed".into(),
        tool: "cargo llvm-cov --lcov".into(),
        message: "diff lcov failed".into(),
        remediation: "check git diff".into(),
        affected_thresholds: vec!["min_diff_coverage".into()],
    });
    r
}

fn assert_16_hex(s: &str) {
    assert_eq!(s.len(), 16, "expected 16 hex chars: {s}");
    assert!(s
        .chars()
        .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
}

fn python_has_jsonschema() -> bool {
    StdCommand::new("python3")
        .arg("-c")
        .arg("import jsonschema")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn script_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/validate_sarif.py")
}

/// Always asserts structural validation passes when `python3` is available.
/// Returns `true` only when full official schema validation also ran and passed.
/// Never fails solely because Python `jsonschema` (or `python3`) is absent — CI's
/// `site` job runs `validate_sarif.py --require-jsonschema` in a pinned venv.
fn run_official_schema_validation(sarif_text: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out.sarif");
    std::fs::write(&path, sarif_text).unwrap();
    let script = script_path();
    let has_jsonschema = python_has_jsonschema();
    let mut cmd = StdCommand::new("python3");
    cmd.arg(&script);
    if has_jsonschema {
        cmd.arg("--require-jsonschema");
    }
    let out = match cmd.arg(&path).output() {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("NOTE: python3 not found; skipping script-based SARIF check");
            return false;
        }
        Err(e) => panic!("unexpected python3 spawn error: {e}"),
    };
    assert!(
        out.status.success(),
        "SARIF validation failed (jsonschema={has_jsonschema}):\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    if has_jsonschema {
        assert!(
            stdout.contains("SCHEMA_VALIDATED_FULL"),
            "expected full schema validation output, got: {stdout}"
        );
        true
    } else {
        assert!(
            stdout.contains("STRUCTURAL_ONLY"),
            "expected structural-only output, got: {stdout}"
        );
        eprintln!(
            "NOTE: python `jsonschema` not importable — SARIF structural checks passed; full schema validation runs in CI `site` job"
        );
        false
    }
}

#[test]
fn sarif_rich_fixture_passes_schema_and_invariants() {
    let report = rich_report();
    let text = reporter_for("sarif").render(&report);
    assert!(!text.contains('\u{1b}'));
    if !run_official_schema_validation(&text) {
        eprintln!(
            "NOTE: full official SARIF JSON Schema check not run locally; structural invariants asserted below"
        );
    }

    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["version"], "2.1.0");
    assert!(v["$schema"].as_str().unwrap().contains("sarif-2.1.0"));
    let driver = &v["runs"][0]["tool"]["driver"];
    assert_eq!(driver["name"], "rustmetrics");
    assert!(driver["informationUri"]
        .as_str()
        .unwrap()
        .starts_with("https://"));
    assert_eq!(driver["version"], env!("CARGO_PKG_VERSION"));

    let rules = driver["rules"].as_array().unwrap();
    let rule_ids: Vec<&str> = rules.iter().map(|r| r["id"].as_str().unwrap()).collect();
    let mut unique = std::collections::BTreeSet::new();
    for id in &rule_ids {
        assert!(unique.insert(*id), "duplicate rule id {id}");
    }
    for rule in rules {
        assert_eq!(rule["id"], rule["name"]);
        assert!(rule["name"].as_str().is_some_and(|s| !s.is_empty()));
        assert_eq!(
            rule["helpUri"],
            "https://kevincouton.github.io/rustmetrics/#rules"
        );
        assert!(rule["shortDescription"]["text"].is_string());
        assert!(rule["fullDescription"]["text"].is_string());
        assert!(rule["defaultConfiguration"]["level"].is_string());
        assert!(rule["properties"]["tags"].is_array());
    }

    let results = v["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 4 + 2 + 2);
    let mut fps = Vec::new();
    for r in results {
        let rid = r["ruleId"].as_str().unwrap();
        assert!(
            rule_ids.contains(&rid),
            "ruleId {rid} missing from driver.rules"
        );
        assert!(r["ruleIndex"].is_number());
        let r_idx = r["ruleIndex"].as_u64().unwrap() as usize;
        assert_eq!(
            rules[r_idx]["id"].as_str().unwrap(),
            rid,
            "ruleIndex must point to matching rule id"
        );
        let expected_level = match rid {
            "dead_code" | "unused_deps" => "warning",
            _ => "error",
        };
        assert_eq!(r["level"], expected_level, "level for {rid}");
        let fp = r["partialFingerprints"]["rustmetrics/v1"].as_str().unwrap();
        assert_16_hex(fp);
        fps.push(fp);

        let locs = r["locations"]
            .as_array()
            .expect("every result has locations");
        assert!(!locs.is_empty());
        let phys = &locs[0]["physicalLocation"];
        let uri = phys["artifactLocation"]["uri"].as_str().unwrap();
        assert!(!uri.starts_with('/'), "absolute uri leaked: {uri}");
        assert!(
            !uri.contains('\\') && !uri.contains("://"),
            "bad uri: {uri}"
        );
        assert!(!uri.starts_with("./"), "unstripped ./ uri: {uri}");
        assert!(phys["region"]["startLine"].as_u64().unwrap() >= 1);
        assert!(phys["region"]["startColumn"].as_u64().unwrap() >= 1);
        assert!(r.get("ruleId").is_some());
    }
    // Distinct provider errors for same provider (`coverage`) must not share fingerprints.
    let err_fps: Vec<&str> = results
        .iter()
        .filter(|r| r["ruleId"] == "provider_error")
        .map(|r| r["partialFingerprints"]["rustmetrics/v1"].as_str().unwrap())
        .collect();
    assert_eq!(err_fps.len(), 2);
    assert_ne!(
        err_fps[0], err_fps[1],
        "provider error fingerprints must differ"
    );

    // Project-wide coverage violation falls back to Cargo.toml line 1.
    let line_cov = results
        .iter()
        .find(|r| r["ruleId"] == "min_line_coverage")
        .unwrap();
    assert_eq!(
        line_cov["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "Cargo.toml"
    );
    // Function-size violation uses structured file/line, never string-matched detail.
    let fn_v = results
        .iter()
        .find(|r| r["ruleId"] == "max_function_lines")
        .unwrap();
    assert_eq!(
        fn_v["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "src/lib.rs"
    );
    assert_eq!(
        fn_v["locations"][0]["physicalLocation"]["region"]["startLine"],
        20
    );
}

#[test]
fn sarif_fingerprints_survive_line_shifts_not_renames_or_rule_changes() {
    let mut r1 = Report::new(PathBuf::from("/repo"));
    r1.function_sizes.push(FunctionMetric {
        file: PathBuf::from("src/a.rs"),
        name: "shift_me".into(),
        line_start: 20,
        line_end: 140,
        line_count: 120,
        statement_count: 10,
    });
    r1.threshold_violations.push(ThresholdViolation {
        threshold: "max_function_lines".into(),
        actual: 120.0,
        limit: 100.0,
        detail: "shift_me has 120 lines".into(),
        file: Some(PathBuf::from("src/a.rs")),
        line: Some(20),
        member: None,
    });

    let mut r2 = r1.clone();
    r2.function_sizes[0].line_start = 80;
    r2.function_sizes[0].line_end = 200;
    r2.threshold_violations[0].line = Some(80);

    let v1: Value = serde_json::from_str(&reporter_for("sarif").render(&r1)).unwrap();
    let v2: Value = serde_json::from_str(&reporter_for("sarif").render(&r2)).unwrap();
    let res1 = &v1["runs"][0]["results"][0];
    let res2 = &v2["runs"][0]["results"][0];
    assert_eq!(res1["ruleId"], res2["ruleId"]);
    assert_eq!(res1["partialFingerprints"], res2["partialFingerprints"]);

    let mut r3 = r2.clone();
    r3.function_sizes[0].name = "renamed_fn".into();
    r3.threshold_violations[0].detail = "renamed_fn has 120 lines".into();
    let v3: Value = serde_json::from_str(&reporter_for("sarif").render(&r3)).unwrap();
    assert_ne!(
        res1["partialFingerprints"],
        v3["runs"][0]["results"][0]["partialFingerprints"]
    );

    let mut r4 = r2.clone();
    r4.threshold_violations[0].threshold = "max_function_statements".into();
    let v4: Value = serde_json::from_str(&reporter_for("sarif").render(&r4)).unwrap();
    assert_ne!(
        res1["partialFingerprints"],
        v4["runs"][0]["results"][0]["partialFingerprints"]
    );
}

const JUNIT_PY: &str = r#"
import json, sys, xml.etree.ElementTree as ET
root = ET.parse(sys.argv[1]).getroot()
if root.tag not in ("testsuites", "testsuite"):
    print("bad root: " + root.tag, file=sys.stderr)
    sys.exit(1)
cases = root.findall(".//testcase")
failures = root.findall(".//failure")
errors = root.findall(".//error")
skipped = root.findall(".//skipped")
suite = root if root.tag == "testsuite" else root.find("testsuite")
if suite is None:
    print("missing inner testsuite", file=sys.stderr)
    sys.exit(1)
attrs = suite.attrib
for a in ("tests", "failures", "errors", "skipped"):
    if root.attrib[a] != attrs[a]:
        print("root vs suite attr mismatch", a, root.attrib, attrs, file=sys.stderr)
        sys.exit(1)
if int(root.attrib["tests"]) != len(cases) or int(attrs["tests"]) != len(cases):
    print("tests attr mismatch", root.attrib, attrs, len(cases), file=sys.stderr)
    sys.exit(1)
if int(attrs["failures"]) != len(failures) or int(attrs["errors"]) != len(errors):
    print("failure/error count mismatch", attrs, len(failures), len(errors), file=sys.stderr)
    sys.exit(1)
if int(attrs["skipped"]) != len(skipped):
    print("skipped count mismatch", attrs, len(skipped), file=sys.stderr)
    sys.exit(1)
# No testcase may combine pass and failure/skip in contradictory ways.
for tc in cases:
    if tc.find("skipped") is not None and (tc.find("failure") is not None or tc.find("error") is not None):
        print("skipped testcase also has failure/error", tc.attrib, file=sys.stderr)
        sys.exit(1)
print(json.dumps({"tests": len(cases), "failures": len(failures), "errors": len(errors), "skipped": len(skipped)}))
"#;

fn junit_python_counts(xml_text: &str) -> Option<Value> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("junit.xml");
    std::fs::write(&path, xml_text).unwrap();
    match StdCommand::new("python3")
        .arg("-c")
        .arg(JUNIT_PY)
        .arg(&path)
        .output()
    {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Ok(out) => {
            assert!(
                out.status.success(),
                "JUnit ElementTree validation failed:\nstdout: {}\nstderr: {}\nxml: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr),
                xml_text
            );
            Some(serde_json::from_slice(&out.stdout).unwrap())
        }
        Err(e) => panic!("unexpected python3 error: {e}"),
    }
}

fn assert_rust_xml_structure(xml: &str) {
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(xml.trim_end().ends_with("</testsuites>"));
    assert!(!xml.contains('\u{1b}'));
    assert!(!xml.contains("<failure") || xml.contains("failures=\""));
}

#[test]
fn junit_direct_render_escapes_and_parses_with_elementtree() {
    let mut r = rich_report();
    r.threshold_violations[0].detail = "100% & <tag> \"quote\" 'apos' \u{0}\u{b}\u{1f} é🚀".into();
    r.errors[0].message = "err & <bad>\r\nnext".into();
    let xml = reporter_for("junit").render(&r);
    assert_rust_xml_structure(&xml);
    assert!(!xml.contains("\u{0}") && !xml.contains('\u{b}'));
    assert!(xml.contains("&lt;tag&gt;") && xml.contains("&amp;"));
    if let Some(counts) = junit_python_counts(&xml) {
        assert_eq!(counts["failures"], r.threshold_violations.len());
        assert_eq!(counts["errors"], r.errors.len());
        assert!(counts["tests"].as_u64().unwrap() > 0);
    }

    let clean = Report::new(PathBuf::from("clean"));
    let clean_xml = reporter_for("junit").render(&clean);
    assert_rust_xml_structure(&clean_xml);
    assert!(clean_xml.contains("failures=\"0\"") && clean_xml.contains("tests=\"5\""));
    if let Some(counts) = junit_python_counts(&clean_xml) {
        assert_eq!(
            counts["skipped"], 3,
            "default flags skip unconfigured groups"
        );
    }
}

#[test]
fn sarif_gate_loosened_fingerprints_distinct_per_key_and_shift_stable() {
    let make = |line_a: usize, line_b: usize| {
        let mut r = Report::new(PathBuf::from("/repo"));
        for (line, detail) in [
            (line_a, "min_line_coverage: base 0.8 -> current 0.5"),
            (line_b, "max_function_lines: base 100 -> current 200"),
        ] {
            r.threshold_violations.push(ThresholdViolation {
                threshold: "gate_loosened".into(),
                actual: 0.5,
                limit: 0.8,
                detail: detail.into(),
                file: Some(PathBuf::from("rustmetrics.toml")),
                line: Some(line),
                member: None,
            });
        }
        let v: Value = serde_json::from_str(&reporter_for("sarif").render(&r)).unwrap();
        v["runs"][0]["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| {
                x["partialFingerprints"]["rustmetrics/v1"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect::<Vec<_>>()
    };
    let base = make(5, 12);
    let shifted = make(55, 112);
    assert_ne!(
        base[0], base[1],
        "distinct config keys must not share fingerprint"
    );
    assert_eq!(
        base, shifted,
        "config-key fingerprints are line-shift stable"
    );
}

fn bin() -> Command {
    let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
    cmd.env_remove("GIT_DIR");
    cmd.env_remove("GIT_WORK_TREE");
    cmd.env_remove("GITHUB_BASE_REF");
    cmd
}

/// Write a tiny crate with a function placed at a controllable starting line.
fn write_big_fn_crate(root: &Path, leading_blanks: usize, fn_name: &str) {
    std::fs::create_dir_all(root.join("src")).unwrap();
    let mut src = "\n".repeat(leading_blanks);
    src.push_str(&format!("pub fn {fn_name}() -> i32 {{\n"));
    for i in 0..15 {
        src.push_str(&format!("    let x{i} = {i};\n"));
    }
    src.push_str("    x14\n}\n");
    std::fs::write(root.join("src/lib.rs"), src).unwrap();
    std::fs::write(
        root.join("rustmetrics.toml"),
        "[providers.coverage]\nenabled = false\n[providers.dead_code]\nenabled = false\n[providers.function_size]\nenabled = true\n[thresholds]\nmax_function_lines = 5\n",
    )
    .unwrap();
}

#[test]
fn binary_sarif_and_json_have_relative_locations_and_stable_fingerprints() {
    let tmp1 = tempfile::tempdir().unwrap();
    let tmp2 = tempfile::tempdir().unwrap();
    write_big_fn_crate(tmp1.path(), 18, "shift_me");
    write_big_fn_crate(tmp2.path(), 78, "shift_me");

    let run = |root: &Path, fmt: &str| {
        let out = bin()
            .arg(root)
            .args([
                "--no-coverage",
                "--no-dead-code",
                "--no-unused-deps",
                "--format",
                fmt,
            ])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(1),
            "expected exit 1: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };

    let j1: Value = serde_json::from_slice(&run(tmp1.path(), "json")).unwrap();
    let v = &j1["threshold_violations"][0];
    assert_eq!(
        v["file"], "src/lib.rs",
        "JSON file must be repo-relative: {v}"
    );
    let line1 = v["line"].as_u64().unwrap();
    assert!(line1 >= 1);

    let s1: Value = serde_json::from_slice(&run(tmp1.path(), "sarif")).unwrap();
    let s2: Value = serde_json::from_slice(&run(tmp2.path(), "sarif")).unwrap();
    let res1 = &s1["runs"][0]["results"][0];
    let res2 = &s2["runs"][0]["results"][0];
    assert_eq!(res1["ruleId"], "max_function_lines");
    let uri1 = res1["locations"][0]["physicalLocation"]["artifactLocation"]["uri"]
        .as_str()
        .unwrap();
    assert_eq!(uri1, "src/lib.rs");
    let sl1 = res1["locations"][0]["physicalLocation"]["region"]["startLine"]
        .as_u64()
        .unwrap();
    let sl2 = res2["locations"][0]["physicalLocation"]["region"]["startLine"]
        .as_u64()
        .unwrap();
    assert!(
        sl2 > sl1 + 50,
        "line numbers actually shifted: {sl1} -> {sl2}"
    );
    assert_eq!(res1["partialFingerprints"], res2["partialFingerprints"]);
    run_official_schema_validation(&String::from_utf8(run(tmp1.path(), "sarif")).unwrap());
}

#[test]
fn binary_junit_exit_codes_purity_and_elementtree_parsing() {
    let tmp = tempfile::tempdir().unwrap();
    write_big_fn_crate(tmp.path(), 0, "big_fn");
    // Failing JUnit -> exit 1 with pure XML stdout.
    let out = bin()
        .arg(tmp.path())
        .args(["--format", "junit"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8(out.stdout).unwrap();
    assert_rust_xml_structure(&text);
    if let Some(c) = junit_python_counts(&text) {
        assert!(c["failures"].as_u64().unwrap() >= 1);
        assert_eq!(c["errors"], 0);
    }

    // Clean JUnit with only function_size enabled -> 1 pass + 4 skipped, never 4 fake passes.
    std::fs::write(
        tmp.path().join("rustmetrics.toml"),
        "[providers.coverage]\nenabled = false\n[providers.dead_code]\nenabled = false\n[providers.function_size]\nenabled = true\n[thresholds]\nmax_function_lines = 500\n",
    )
    .unwrap();
    let clean = bin()
        .arg(tmp.path())
        .args(["--format", "junit"])
        .output()
        .unwrap();
    assert_eq!(clean.status.code(), Some(0));
    let clean_text = String::from_utf8(clean.stdout).unwrap();
    assert!(clean_text.contains("failures=\"0\"") && clean_text.contains("tests=\"5\""));
    assert!(clean_text.contains("skipped=\"4\""), "{clean_text}");
    assert!(
        clean_text.contains("name=\"function_size_gate\" time=\"0\" />"),
        "{clean_text}"
    );
    assert!(clean_text.contains("gate not configured or provider disabled"));
    if let Some(c) = junit_python_counts(&clean_text) {
        assert_eq!(c["tests"], 5);
        assert_eq!(c["failures"], 0);
        assert_eq!(c["skipped"], 4);
    }
}

#[cfg(unix)]
#[test]
fn binary_junit_partial_failed_coverage_skips_gate_and_counts_match() {
    let tmp = tempfile::tempdir().unwrap();
    write_big_fn_crate(tmp.path(), 0, "big_fn");
    std::fs::write(
        tmp.path().join("rustmetrics.toml"),
        "[providers.coverage]\nenabled = true\ncommand = '/nonexistent/coverage-junit-b2a'\n[providers.dead_code]\nenabled = false\n[providers.function_size]\nenabled = true\n[thresholds]\nmin_line_coverage = 0.9\nmax_function_lines = 500\n",
    )
    .unwrap();
    let out = bin()
        .arg(tmp.path())
        .args(["--format", "junit", "--partial-on-error"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(3),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert_rust_xml_structure(&text);
    assert!(text.contains("name=\"coverage_gate\" time=\"0\"><skipped message=\"unevaluated due to provider failure\"/>"), "{text}");
    assert!(!text.contains("name=\"coverage_gate\" />"), "{text}");
    assert!(
        text.contains("name=\"function_size_gate\" time=\"0\" />"),
        "{text}"
    );
    if let Some(c) = junit_python_counts(&text) {
        assert_eq!(c["errors"], 1);
        assert_eq!(c["failures"], 0);
        assert_eq!(c["skipped"], 4);
        assert_eq!(c["tests"], 6);
    }
}

#[cfg(unix)]
#[test]
fn binary_junit_partial_provider_error_uses_error_element_and_exit_3() {
    let tmp = tempfile::tempdir().unwrap();
    write_big_fn_crate(tmp.path(), 0, "big_fn");
    std::fs::write(
        tmp.path().join("rustmetrics.toml"),
        "[providers.coverage]\nenabled = false\n[providers.dead_code]\nenabled = false\n[providers.function_size]\nenabled = false\n[providers.unused_deps]\nenabled = true\ncommand = '/nonexistent/machete-junit-b2a'\n[thresholds]\nmax_unused_deps = 0\n",
    )
    .unwrap();
    let out = bin()
        .arg(tmp.path())
        .args(["--format", "junit", "--partial-on-error"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    let text = String::from_utf8(out.stdout).unwrap();
    assert_rust_xml_structure(&text);
    assert!(text.contains("<error ") && text.contains("errors=\"1\""));
    // Never emit a fake green unused_deps_gate when max_unused_deps was unevaluated.
    assert!(text.contains("<skipped ") && !text.contains("name=\"unused_deps_gate\" />"));
    if let Some(c) = junit_python_counts(&text) {
        assert_eq!(c["errors"], 1);
        assert_eq!(c["failures"], 0);
    }
}

#[cfg(unix)]
#[test]
fn binary_annotate_stderr_only_cap_and_stdout_identical() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("src")).unwrap();
    let mut src = String::new();
    for i in 0..14 {
        src.push_str(&format!(
            "pub fn f{i}() -> usize {{\n    let a = {i};\n    a\n}}\n\n"
        ));
    }
    std::fs::write(tmp.path().join("src/lib.rs"), src).unwrap();
    std::fs::write(
        tmp.path().join("rustmetrics.toml"),
        "[providers.coverage]\nenabled = false\n[providers.dead_code]\nenabled = false\n[providers.function_size]\nenabled = true\n[thresholds]\nmax_function_lines = 1\n",
    )
    .unwrap();

    let run_plain = bin()
        .arg(tmp.path())
        .args(["--format", "json"])
        .output()
        .unwrap();
    let run_annot = bin()
        .arg(tmp.path())
        .args(["--format", "json", "--annotate"])
        .output()
        .unwrap();
    assert_eq!(run_plain.status.code(), Some(1));
    assert_eq!(run_annot.status.code(), Some(1));
    assert_eq!(
        run_plain.stdout, run_annot.stdout,
        "stdout payload unchanged by --annotate"
    );
    assert!(serde_json::from_slice::<Value>(&run_plain.stdout).is_ok());

    let err_plain = String::from_utf8_lossy(&run_plain.stderr);
    assert!(!err_plain.lines().any(|l| l.starts_with("::")));
    let err_annot = String::from_utf8_lossy(&run_annot.stderr);
    let cmds: Vec<&str> = err_annot.lines().filter(|l| l.starts_with("::")).collect();
    assert_eq!(
        cmds.len(),
        11,
        "expected 10 annotations + 1 notice: {cmds:?}"
    );
    assert_eq!(
        cmds.iter()
            .filter(|l| l.starts_with("::error file=src/lib.rs,line="))
            .count(),
        10
    );
    assert!(cmds[10].starts_with("::notice::") && cmds[10].contains("4 more findings"));

    // JUnit with --annotate also keeps pure XML stdout and same exit code.
    let j_plain = bin()
        .arg(tmp.path())
        .args(["--format", "junit"])
        .output()
        .unwrap();
    let j_annot = bin()
        .arg(tmp.path())
        .args(["--format", "junit", "--annotate"])
        .output()
        .unwrap();
    assert_eq!(j_plain.stdout, j_annot.stdout);
    assert_eq!(j_plain.status.code(), j_annot.status.code());

    // Partial run provider errors still annotated to stderr on exit 3.
    let partial_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        partial_dir.path().join("rustmetrics.toml"),
        "[providers.coverage]\nenabled = false\n[providers.dead_code]\nenabled = false\n[providers.function_size]\nenabled = false\n[providers.unused_deps]\nenabled = true\ncommand = '/nonexistent/machete-annot-b2a'\n",
    )
    .unwrap();
    let p_plain = bin()
        .arg(partial_dir.path())
        .args(["--format", "json", "--partial-on-error"])
        .output()
        .unwrap();
    let p_annot = bin()
        .arg(partial_dir.path())
        .args(["--format", "json", "--partial-on-error", "--annotate"])
        .output()
        .unwrap();
    assert_eq!(p_plain.status.code(), Some(3));
    assert_eq!(p_annot.status.code(), Some(3));
    assert_eq!(p_plain.stdout, p_annot.stdout);
    let pe = String::from_utf8_lossy(&p_annot.stderr);
    assert!(
        pe.lines()
            .any(|l| l.starts_with("::error title=rustmetrics")),
        "{pe}"
    );
    let pe_plain = String::from_utf8_lossy(&p_plain.stderr);
    assert!(!pe_plain.lines().any(|l| l.starts_with("::")));
}

#[test]
fn binary_color_rules_machine_formats_never_ansi_invalid_value_exit_2() {
    let tmp = tempfile::tempdir().unwrap();
    write_big_fn_crate(tmp.path(), 0, "big_fn");
    for fmt in ["json", "sarif", "junit"] {
        let out = bin()
            .arg(tmp.path())
            .args(["--format", fmt, "--color", "always"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(!out.stdout.contains(&0x1b), "ANSI leaked into {fmt}");
        let s = String::from_utf8(out.stdout).unwrap();
        if fmt != "junit" {
            assert!(serde_json::from_str::<Value>(&s).is_ok());
        } else {
            assert_rust_xml_structure(&s);
        }
    }
    let always_h = bin()
        .arg(tmp.path())
        .args(["--format", "human", "--color", "always"])
        .output()
        .unwrap();
    assert!(always_h.stdout.contains(&0x1b));
    let never_h = bin()
        .arg(tmp.path())
        .args(["--format", "human", "--color", "never"])
        .output()
        .unwrap();
    assert!(!never_h.stdout.contains(&0x1b));
    // Default auto on piped non-TTY stdout has no ANSI; NO_COLOR also respected.
    let auto_h = bin()
        .arg(tmp.path())
        .args(["--format", "human"])
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert!(!auto_h.stdout.contains(&0x1b));

    bin().args(["--color", "bogus"]).assert().code(2);
}

fn run_validate_script(
    path: &Path,
    require: bool,
    path_env: Option<&std::ffi::OsStr>,
) -> std::process::Output {
    let mut cmd = StdCommand::new("python3");
    cmd.arg(script_path());
    if require {
        cmd.arg("--require-jsonschema");
    }
    cmd.arg(path);
    if let Some(pe) = path_env {
        cmd.env("PATH", pe);
    }
    cmd.output().expect("spawn python3 validate_sarif.py")
}

#[test]
fn validate_sarif_script_strict_checks_and_require_modes() {
    if StdCommand::new("python3")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("NOTE: python3 unavailable; skipping validate_sarif.py CLI test");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let valid_path = dir.path().join("valid.sarif");
    let base_text = reporter_for("sarif").render(&rich_report());
    std::fs::write(&valid_path, &base_text).unwrap();

    // Default mode always exits 0 on valid SARIF (structural-only or full).
    let ok = run_validate_script(&valid_path, false, None);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );

    // Positive --require-jsonschema path only asserted where jsonschema exists.
    if python_has_jsonschema() {
        let full = run_validate_script(&valid_path, true, None);
        assert!(full.status.success());
        assert!(String::from_utf8_lossy(&full.stdout).contains("SCHEMA_VALIDATED_FULL"));
    }

    let base_json: Value = serde_json::from_str(&base_text).unwrap();
    let mut bad_cases: Vec<Value> = Vec::new();
    for bad_uri in ["../outside.rs", "src/../evil.rs", "src/..", "src/a b.rs"] {
        let mut v = base_json.clone();
        v["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"] =
            Value::String(bad_uri.to_string());
        bad_cases.push(v);
    }
    let first_idx = base_json["runs"][0]["results"][0]["ruleIndex"]
        .as_u64()
        .unwrap() as usize;
    let wrong_idx = (first_idx + 1)
        % base_json["runs"][0]["tool"]["driver"]["rules"]
            .as_array()
            .unwrap()
            .len();
    for bad_idx in [
        serde_json::json!(999_999),
        serde_json::json!(true),
        serde_json::json!(wrong_idx),
    ] {
        let mut v = base_json.clone();
        v["runs"][0]["results"][0]["ruleIndex"] = bad_idx;
        bad_cases.push(v);
    }

    let mut traversal_path: Option<PathBuf> = None;
    for (i, v) in bad_cases.iter().enumerate() {
        let p = dir.path().join(format!("bad-{i}.sarif"));
        std::fs::write(&p, serde_json::to_string(v).unwrap()).unwrap();
        if i == 0 {
            traversal_path = Some(p.clone());
        }
        let out = run_validate_script(&p, false, None);
        assert_eq!(
            out.status.code(),
            Some(1),
            "case {i} should fail validation with exit 1, stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!String::from_utf8_lossy(&out.stderr).contains("Traceback"));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Real interpreter path, re-invoked with `-S` (no site-packages) from a
        // stub `python3` on PATH so global `jsonschema` is provably hidden.
        let py_out = StdCommand::new("python3")
            .args(["-c", "import sys; print(sys.executable)"])
            .output()
            .unwrap();
        let real_py = String::from_utf8(py_out.stdout).unwrap().trim().to_string();
        let stub_dir = dir.path().join("stub-bin");
        std::fs::create_dir_all(&stub_dir).unwrap();
        let stub_py = stub_dir.join("python3");
        let quoted_py = format!("'{}'", real_py.replace('\'', "'\\''"));
        std::fs::write(&stub_py, format!("#!/bin/sh\nexec {quoted_py} -S \"$@\"\n")).unwrap();
        std::fs::set_permissions(&stub_py, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut path_entries = vec![stub_dir.clone()];
        if let Some(orig) = std::env::var_os("PATH") {
            path_entries.extend(std::env::split_paths(&orig));
        }
        let path_env = std::env::join_paths(path_entries).unwrap();

        let probe = StdCommand::new("python3")
            .args(["-c", "import jsonschema"])
            .env("PATH", &path_env)
            .output()
            .unwrap();
        assert!(!probe.status.success(), "stub python3 must hide jsonschema");

        // --require-jsonschema must exit 2 cleanly (no traceback, empty stdout).
        let req = run_validate_script(&valid_path, true, Some(path_env.as_os_str()));
        assert_eq!(
            req.status.code(),
            Some(2),
            "stderr: {}",
            String::from_utf8_lossy(&req.stderr)
        );
        assert!(req.stdout.is_empty());
        let req_err = String::from_utf8_lossy(&req.stderr);
        assert!(
            !req_err.contains("Traceback") && !req_err.trim().is_empty(),
            "{req_err}"
        );

        // Without the flag: structural fallback exits 0 with STRUCTURAL_ONLY.
        let structural = run_validate_script(&valid_path, false, Some(path_env.as_os_str()));
        assert!(structural.status.success());
        assert!(String::from_utf8_lossy(&structural.stdout).contains("STRUCTURAL_ONLY"));

        // Structural strict checks still reject traversal URIs without jsonschema.
        let bad = run_validate_script(
            traversal_path.as_ref().unwrap(),
            false,
            Some(path_env.as_os_str()),
        );
        assert_eq!(bad.status.code(), Some(1));
    }
}
