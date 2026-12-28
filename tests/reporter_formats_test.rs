use rustmetrics::model::{
    CoverageSummary, DeadCodeItem, FunctionMetric, Report, ThresholdViolation,
};
use rustmetrics::reporter::{is_supported_format, reporter_for};

fn sample_report() -> Report {
    let mut report = Report::new(PathBuf::from("/tmp/demo"));
    report.coverage = Some(CoverageSummary {
        line_rate: 0.845,
        branch_rate: Some(0.70),
        function_rate: Some(0.91),
        lines_covered: 169,
        lines_total: 200,
    });
    report.dead_code.push(DeadCodeItem {
        file: PathBuf::from("src/<bad>.rs"),
        name: "<script>alert(1)</script>".to_string(),
        item_kind: "function".to_string(),
        line: 12,
        column: 4,
    });
    report.function_sizes.push(FunctionMetric {
        file: PathBuf::from("src/lib.rs"),
        name: "huge_fn".to_string(),
        line_start: 5,
        line_end: 130,
        line_count: 126,
        statement_count: 40,
    });
    report.threshold_violations.push(ThresholdViolation {
        threshold: "max_function_lines".to_string(),
        actual: 126.0,
        limit: 100.0,
        detail: "huge_fn has 126 lines".to_string(),
        file: None,
        line: None,
    });
    report
}

use std::path::PathBuf;

#[test]
fn supported_formats_are_recognized() {
    for f in ["human", "json", "markdown", "md", "html", "sarif"] {
        assert!(is_supported_format(f), "{f} should be supported");
    }
    assert!(!is_supported_format("xml"));
    assert!(!is_supported_format(""));
}

#[test]
fn markdown_reporter_has_summary_and_escapes_pipes() {
    let mut report = sample_report();
    report.dead_code[0].name = "pipe|name".to_string();
    let out = reporter_for("markdown").render(&report);
    assert!(out.contains("## rustmetrics report"));
    assert!(out.contains("84.5%"));
    assert!(out.contains("pipe\\|name"));
    assert!(out.contains("❌ 1 threshold violation(s)"));
}

#[test]
fn markdown_alias_md_renders_markdown() {
    let out = reporter_for("md").render(&sample_report());
    assert!(out.contains("## rustmetrics report"));
}

#[test]
fn html_reporter_is_self_contained_and_escaped() {
    let out = reporter_for("html").render(&sample_report());
    assert!(out.starts_with("\n<!doctype html>") || out.contains("<!doctype html>"));
    assert!(out.contains("84.5%"));
    assert!(out.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!out.contains("<script>alert(1)</script>"));
    assert!(!out.contains("__DEAD_ROWS__"));
}

#[test]
fn sarif_reporter_emits_valid_21_with_rules_and_locations() {
    let out = reporter_for("sarif").render(&sample_report());
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["version"], "2.1.0");
    let driver_rules = value["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap()
        .clone();
    let rule_ids: Vec<&str> = driver_rules
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect();
    let results = value["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 2); // 1 dead code + 1 threshold violation
    for result in results {
        let rule_id = result["ruleId"].as_str().unwrap();
        assert!(
            rule_ids.contains(&rule_id),
            "rule {rule_id} must be declared"
        );
    }
    let dead = results.iter().find(|r| r["ruleId"] == "dead_code").unwrap();
    assert_eq!(
        dead["locations"][0]["physicalLocation"]["region"]["startLine"],
        12
    );
}

#[test]
fn html_reporter_handles_skipped_coverage() {
    let report = Report::new(PathBuf::from("/tmp/empty"));
    let out = reporter_for("html").render(&report);
    assert!(out.contains("PASS"));
    assert!(out.contains("skipped"));
}

#[test]
fn branch_rate_none_renders_na_never_zero_percent() {
    let mut report = sample_report();
    report.coverage.as_mut().unwrap().branch_rate = None;
    let md = reporter_for("markdown").render(&report);
    assert!(md.contains("| Branch coverage | n/a |"), "{md}");
    assert!(!md.contains("| Branch coverage | 0.0%"), "{md}");
    let html = reporter_for("html").render(&report);
    assert!(
        html.contains("Branch coverage</div><div class=\"value\">n/a</div>"),
        "{html}"
    );
}
