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
