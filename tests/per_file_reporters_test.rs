use rustmetrics::model::{FileCoverage, Report};
use rustmetrics::reporter::html::HtmlReporter;
use rustmetrics::reporter::markdown::MarkdownReporter;
use rustmetrics::reporter::reporter_for;
use std::path::PathBuf;

fn report_with_files() -> Report {
    let mut report = Report::new(PathBuf::from("."));
    report.file_coverage = vec![
        FileCoverage {
            file: PathBuf::from("src/<mod>.rs"),
            lines_covered: 20,
            lines_total: 50,
            line_rate: 0.40,
            uncovered_lines: vec![10, 11, 12, 20],
        },
        FileCoverage {
            file: PathBuf::from("src/tiny.rs"),
            lines_covered: 0,
            lines_total: 1,
            line_rate: 0.0,
            uncovered_lines: vec![1],
        },
        FileCoverage {
            file: PathBuf::from("src/high.rs"),
            lines_covered: 19,
            lines_total: 20,
            line_rate: 0.95,
            uncovered_lines: vec![4],
        },
    ];
    report
}

#[test]
fn markdown_lowest_section_renders_ranges_min_lines_and_escapes_cells() {
    let report = report_with_files();
    let md = MarkdownReporter.render_with_min_lines(&report, 10);
    assert!(
        md.contains("Lowest coverage files (bottom 10 by line coverage, min 10 executable lines)")
    );
    assert!(md.contains("`src/<mod>.rs`"));
    assert!(md.contains("10-12, 20"), "{md}");
    assert!(
        !md.contains("src/tiny.rs"),
        "1-line file must not crowd bottom-N: {md}"
    );
    let html = HtmlReporter.render_with_min_lines(&report, 10);
    assert!(html
        .contains("Lowest coverage files (bottom 10 by line coverage, min 10 executable lines)"));
    assert!(html.contains("<code>src/&lt;mod&gt;.rs</code>"), "{html}");
    assert!(!html.contains("<code>src/<mod>.rs</code>"));
    assert!(!html.contains("__LOWEST_COVERAGE_SECTION__"));
    assert!(html.contains("10-12, 20"));
    assert!(!html.contains("src/tiny.rs"));
}

#[test]
fn min_lines_for_lowest_is_configurable() {
    let report = report_with_files();
    let md5 = MarkdownReporter.render_with_min_lines(&report, 5);
    assert!(md5.contains("min 5 executable lines"));
    assert!(!md5.contains("src/tiny.rs"));
}

#[test]
fn lowest_omitted_when_per_file_empty_and_branch_none_na() {
    let report = Report::new(PathBuf::from("/tmp/x"));
    assert!(!reporter_for("markdown")
        .render(&report)
        .contains("Lowest coverage files"));
    assert!(!reporter_for("html")
        .render(&report)
        .contains("Lowest coverage files"));
    assert!(!reporter_for("human")
        .render(&report)
        .contains("File coverage"));
    assert!(!serde_json::to_string(&report)
        .unwrap()
        .contains("file_coverage"));
}

#[test]
fn human_and_default_trait_render_ranges_for_file_coverage() {
    let report = report_with_files();
    let human = reporter_for("human").render(&report);
    assert!(human.contains("10-12, 20"), "{human}");
    let md_default = reporter_for("markdown").render(&report);
    assert!(md_default.contains("min 10 executable lines"));
}

#[test]
fn min_lines_ten_boundary_excludes_nine_includes_ten_everywhere() {
    use rustmetrics::model::lowest_coverage_files;
    use rustmetrics::reporter::human::HumanReporter;
    use rustmetrics::reporter::Reporter;

    let mut report = Report::new(PathBuf::from("."));
    report.file_coverage = vec![
        FileCoverage {
            file: PathBuf::from("src/nine.rs"),
            lines_covered: 0,
            lines_total: 9,
            line_rate: 0.0,
            uncovered_lines: vec![1],
        },
        FileCoverage {
            file: PathBuf::from("src/ten.rs"),
            lines_covered: 0,
            lines_total: 10,
            line_rate: 0.0,
            uncovered_lines: vec![1],
        },
    ];

    let lowest = lowest_coverage_files(&report.file_coverage, 10, 10);
    assert_eq!(lowest.len(), 1);
    assert_eq!(lowest[0].file, PathBuf::from("src/ten.rs"));

    let md = MarkdownReporter.render_with_min_lines(&report, 10);
    assert!(md.contains("src/ten.rs"), "{md}");
    assert!(!md.contains("src/nine.rs"), "{md}");

    let html = HtmlReporter.render_with_min_lines(&report, 10);
    assert!(html.contains("src/ten.rs"), "{html}");
    assert!(!html.contains("src/nine.rs"), "{html}");

    let human_ten = HumanReporter.render_with_min_lines(&report, 10);
    assert!(human_ten.contains("src/ten.rs"), "{human_ten}");
    assert!(!human_ten.contains("src/nine.rs"), "{human_ten}");

    // Default trait render uses DEFAULT_MIN_LINES_FOR_LOWEST (10), not 1.
    let human_default = HumanReporter.render(&report);
    assert!(human_default.contains("src/ten.rs"), "{human_default}");
    assert!(!human_default.contains("src/nine.rs"), "{human_default}");
    assert!(reporter_for("human").render(&report).contains("src/ten.rs"));

    let human_one = HumanReporter.render_with_min_lines(&report, 1);
    assert!(human_one.contains("src/nine.rs"), "{human_one}");
}

#[test]
fn empty_ranges_with_uncovered_summary_lines_show_ranges_unavailable_label() {
    use rustmetrics::reporter::agent::{AgentOptions, AgentReporter};
    use rustmetrics::reporter::human::HumanReporter;
    use rustmetrics::reporter::Reporter;

    let mut report = Report::new(PathBuf::from("."));
    report.file_coverage = vec![
        FileCoverage {
            file: PathBuf::from("src/partial.rs"),
            lines_covered: 3,
            lines_total: 4,
            line_rate: 0.75,
            uncovered_lines: vec![],
        },
        FileCoverage {
            file: PathBuf::from("src/full.rs"),
            lines_covered: 4,
            lines_total: 4,
            line_rate: 1.0,
            uncovered_lines: vec![],
        },
    ];
    report
        .threshold_violations
        .push(rustmetrics::model::ThresholdViolation {
            threshold: "min_line_coverage".to_string(),
            actual: 0.8,
            limit: 0.9,
            detail: "line coverage below threshold".to_string(),
            file: None,
            line: None,
            member: None,
        });

    let md = MarkdownReporter.render_with_min_lines(&report, 1);
    let md_partial = md.lines().find(|l| l.contains("src/partial.rs")).unwrap();
    let md_full = md.lines().find(|l| l.contains("src/full.rs")).unwrap();
    assert!(md_partial.contains("ranges unavailable"), "{md_partial}");
    assert!(!md_partial.contains('—'), "{md_partial}");
    assert!(md_full.contains('—'), "{md_full}");

    let html = HtmlReporter.render_with_min_lines(&report, 1);
    let html_partial = html
        .split("<tr>")
        .find(|r| r.contains("src/partial.rs"))
        .unwrap();
    assert!(
        html_partial.contains("ranges unavailable"),
        "{html_partial}"
    );
    assert!(!html_partial.contains('—'), "{html_partial}");

    let human = HumanReporter.render_with_min_lines(&report, 1);
    let human_partial = human
        .lines()
        .find(|l| l.contains("src/partial.rs"))
        .unwrap();
    assert!(
        human_partial.contains("ranges unavailable"),
        "{human_partial}"
    );

    let agent = AgentReporter::new(AgentOptions::default()).render(&report);
    assert!(
        agent.contains("src/partial.rs: ranges unavailable"),
        "{agent}"
    );
    assert!(!agent.contains("src/full.rs: "), "{agent}");
}
