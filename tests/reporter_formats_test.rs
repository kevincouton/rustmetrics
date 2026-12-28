use rustmetrics::model::{
    CoverageSummary, DeadCodeItem, FunctionMetric, ProviderErrorInfo, Report, ThresholdViolation,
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
        member: None,
    });
    report
}

use std::path::PathBuf;

#[test]
fn supported_formats_are_recognized() {
    for f in ["human", "json", "junit", "markdown", "md", "html", "sarif"] {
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
fn reporters_render_partial_errors_and_escape_html_and_pipes() {
    let mut report = Report::new(PathBuf::from("/tmp/partial"));
    report.errors.push(ProviderErrorInfo {
        provider: "unused_deps".into(),
        kind: "tool_not_found".into(),
        tool: "cargo-machete".into(),
        message: "tool `<script>` is missing | yes".into(),
        remediation: "install `cargo-machete` or pass --no-unused-deps".into(),
        affected_thresholds: vec!["max_unused_deps".into()],
    });

    let clean = Report::new(PathBuf::from("/tmp/clean"));
    assert!(!reporter_for("human")
        .render(&clean)
        .contains("Errors (incomplete"));
    assert!(!reporter_for("markdown")
        .render(&clean)
        .contains("Errors — partial"));
    assert!(!reporter_for("html")
        .render(&clean)
        .contains("Errors — partial"));
    let clean_sarif: serde_json::Value =
        serde_json::from_str(&reporter_for("sarif").render(&clean)).unwrap();
    assert!(clean_sarif["runs"][0]["results"]
        .as_array()
        .unwrap()
        .is_empty());

    let human = reporter_for("human").render(&report);
    assert!(human.contains("PARTIAL RESULTS"));
    assert!(human.contains("max_unused_deps"));
    assert!(human.contains("Remediation:"));

    let md = reporter_for("markdown").render(&report);
    assert!(md.contains("PARTIAL / INCOMPLETE"));
    assert!(md.contains("is missing \\| yes"), "{md}");
    assert!(md.contains("max_unused_deps"));
    assert!(!md.contains("| Branch coverage"));

    let html = reporter_for("html").render(&report);
    assert!(html.contains("Errors — partial results"));
    assert!(html.contains("&lt;script&gt;"));
    assert!(!html.contains("tool `<script>`"));

    let sarif: serde_json::Value =
        serde_json::from_str(&reporter_for("sarif").render(&report)).unwrap();
    let results = sarif["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["ruleId"], "provider_error");
    assert_eq!(results[0]["level"], "error");
}

#[test]
fn failed_providers_render_explicit_unevaluated_labels_not_zero() {
    let mut report = Report::new(PathBuf::from("/tmp/failed-labels"));
    for (provider, kind, tool, affected) in [
        (
            "dead_code",
            "tool_not_found",
            "cargo",
            vec!["max_dead_code_items"],
        ),
        (
            "function_size",
            "parse_failed",
            "tree-sitter",
            vec!["max_function_lines"],
        ),
        (
            "unused_deps",
            "tool_not_found",
            "cargo-machete",
            vec!["max_unused_deps"],
        ),
    ] {
        report.errors.push(ProviderErrorInfo {
            provider: provider.into(),
            kind: kind.into(),
            tool: tool.into(),
            message: "provider failed".into(),
            remediation: "check tool".into(),
            affected_thresholds: affected.into_iter().map(str::to_string).collect(),
        });
    }

    let human = reporter_for("human").render(&report);
    assert!(
        human.contains("(unevaluated — dead_code provider failed)"),
        "{human}"
    );
    assert!(
        human.contains("(unevaluated — function_size provider failed)"),
        "{human}"
    );
    assert!(
        human.contains("(unevaluated — unused_deps provider failed)"),
        "{human}"
    );

    let html = reporter_for("html").render(&report);
    assert!(html.contains("n/a (provider failed)"), "{html}");
    assert!(html.contains("provider failed — unevaluated"), "{html}");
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
