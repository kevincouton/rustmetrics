//! GitHub Actions workflow command (`--annotate`) formatting and escaping (#45).
//! All lines emitted by this module go to **stderr only** — stdout stays a pure report.

use crate::model::Report;
use crate::reporter::relative_posix_artifact as relative_posix_path;

pub const MAX_ANNOTATIONS: usize = 10;
const SUMMARY_TEMPLATE: &str = "…and {N} more findings; see Job Summary / report.html";

/// Escape workflow command message data per GitHub spec: `%` first, then CR/LF.
pub fn escape_data(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// Escape workflow command property values: data escaping plus `,` and `:`.
pub fn escape_property(text: &str) -> String {
    escape_data(text).replace(',', "%2C").replace(':', "%3A")
}

struct Annotation {
    level: &'static str,
    file: Option<String>,
    line: Option<usize>,
    col: Option<usize>,
    title: Option<String>,
    message: String,
}

impl Annotation {
    fn to_command(&self) -> String {
        let mut props: Vec<String> = Vec::new();
        if let Some(f) = self.file.as_deref().filter(|s| !s.is_empty()) {
            props.push(format!("file={}", escape_property(f)));
        }
        if let Some(l) = self.line.filter(|n| *n >= 1) {
            props.push(format!("line={l}"));
        }
        if let Some(c) = self.col.filter(|n| *n >= 1) {
            props.push(format!("col={c}"));
        }
        if let Some(t) = self.title.as_deref().filter(|s| !s.is_empty()) {
            props.push(format!("title={}", escape_property(t)));
        }
        if props.is_empty() {
            format!("::{}::{}", self.level, escape_data(&self.message))
        } else {
            format!(
                "::{} {}::{}",
                self.level,
                props.join(","),
                escape_data(&self.message)
            )
        }
    }
}

fn collect_annotations(report: &Report) -> Vec<Annotation> {
    let mut out = Vec::new();
    for v in &report.threshold_violations {
        let file = v
            .file
            .as_deref()
            .map(|p| relative_posix_path(p, &report.crate_root));
        let (title, message) = match &file {
            Some(_) => (None, format!("rustmetrics: {}", v.detail)),
            None => (
                Some("rustmetrics".to_string()),
                format!("{}: {}", v.threshold, v.detail),
            ),
        };
        out.push(Annotation {
            level: "error",
            file,
            line: v.line,
            col: None,
            title,
            message,
        });
    }
    for e in &report.errors {
        out.push(Annotation {
            level: "error",
            file: None,
            line: None,
            col: None,
            title: Some(format!("rustmetrics {}", e.provider)),
            message: format!(
                "provider `{}` failed (kind {}, tool {}): {}. Remediation: {}",
                e.provider, e.kind, e.tool, e.message, e.remediation
            ),
        });
    }
    for item in &report.dead_code {
        out.push(Annotation {
            level: "warning",
            file: Some(relative_posix_path(&item.file, &report.crate_root)),
            line: Some(item.line),
            col: Some(item.column),
            title: None,
            message: format!("rustmetrics: unused {} {}", item.item_kind, item.name),
        });
    }
    for d in &report.unused_deps {
        out.push(Annotation {
            level: "warning",
            file: Some(relative_posix_path(&d.manifest_path, &report.crate_root)),
            line: Some(1),
            col: None,
            title: None,
            message: format!(
                "rustmetrics: unused dependency {} in package {}",
                d.name, d.package_name
            ),
        });
    }
    out
}

/// Render capped GitHub workflow command lines (max 10 annotations plus at most
/// one `::notice` summary line when more findings were omitted). Pure and testable.
pub fn report_annotation_lines(report: &Report) -> Vec<String> {
    let annotations = collect_annotations(report);
    let total = annotations.len();
    let mut lines: Vec<String> = annotations
        .iter()
        .take(MAX_ANNOTATIONS)
        .map(Annotation::to_command)
        .collect();
    if total > MAX_ANNOTATIONS {
        let omitted = total - MAX_ANNOTATIONS;
        let summary = SUMMARY_TEMPLATE.replace("{N}", &omitted.to_string());
        lines.push(format!("::notice::{}", escape_data(&summary)));
    }
    lines
}

/// Emit workflow commands to stderr only.
pub fn emit_report_annotations(report: &Report) {
    for line in report_annotation_lines(report) {
        eprintln!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DeadCodeItem, ProviderErrorInfo, ThresholdViolation};
    use std::path::PathBuf;

    #[test]
    fn escaping_matches_github_spec_exactly() {
        assert_eq!(
            escape_data("100% done\r\nnext\n%25"),
            "100%25 done%0D%0Anext%0A%2525"
        );
        assert_eq!(
            escape_property("src/a,b:c.rs,100%:\n"),
            "src/a%2Cb%3Ac.rs%2C100%25%3A%0A"
        );
        assert_eq!(escape_data("::error:: literal"), "::error:: literal");
    }

    #[test]
    fn annotations_escape_properties_cap_at_10_and_emit_notice() {
        let mut report = Report::new(PathBuf::from("/tmp/crate"));
        for i in 0..13 {
            report.threshold_violations.push(ThresholdViolation {
                threshold: "max_function_lines".into(),
                actual: 150.0,
                limit: 100.0,
                detail: format!("fn_{i} has 150 lines, 100% (x:y)\nsecond"),
                file: Some(PathBuf::from(format!("/tmp/crate/src/m,{i}:{i}.rs"))),
                line: Some(20 + i),
                member: None,
            });
        }
        report.errors.push(ProviderErrorInfo {
            provider: "coverage".into(),
            kind: "execution_failed".into(),
            tool: "cargo-llvm-cov".into(),
            message: "100% boom\r\nline".into(),
            remediation: "fix: it".into(),
            affected_thresholds: vec!["min_line_coverage".into()],
        });
        let lines = report_annotation_lines(&report);
        assert_eq!(lines.len(), 11);
        assert_eq!(
            lines.iter().filter(|l| !l.starts_with("::notice")).count(),
            10
        );
        assert_eq!(
            lines[0],
            "::error file=src/m%2C0%3A0.rs,line=20::rustmetrics: fn_0 has 150 lines, 100%25 (x:y)%0Asecond"
        );
        assert_eq!(
            lines[10],
            "::notice::…and 4 more findings; see Job Summary / report.html"
        );
    }

    #[test]
    fn aggregate_and_error_and_dead_code_shapes_and_omission() {
        let mut report = Report::new(PathBuf::from("/tmp/crate"));
        report.threshold_violations.push(ThresholdViolation {
            threshold: "min_line_coverage".into(),
            actual: 0.5,
            limit: 0.8,
            detail: "line coverage 50% is below 80%".into(),
            file: None,
            line: None,
            member: None,
        });
        report.dead_code.push(DeadCodeItem {
            file: PathBuf::from("src/lib.rs"),
            name: "stale_cache".into(),
            item_kind: "function".into(),
            line: 44,
            column: 5,
        });
        let lines = report_annotation_lines(&report);
        assert_eq!(
            lines[0],
            "::error title=rustmetrics::min_line_coverage: line coverage 50%25 is below 80%25"
        );
        assert_eq!(
            lines[1],
            "::warning file=src/lib.rs,line=44,col=5::rustmetrics: unused function stale_cache"
        );
        assert!(lines
            .iter()
            .all(|l| !l.contains("file=") || !l.contains("file=,")));
    }

    #[test]
    fn future_gate_loosened_violation_annotates_generically_without_file() {
        let mut report = Report::new(PathBuf::from("/tmp/crate"));
        report.threshold_violations.push(ThresholdViolation {
            threshold: "gate_loosened".into(),
            actual: 70.0,
            limit: 80.0,
            detail: "min_line_coverage lowered from 0.8 to 0.7".into(),
            file: None,
            line: None,
            member: None,
        });
        let lines = report_annotation_lines(&report);
        assert_eq!(
            lines[0],
            "::error title=rustmetrics::gate_loosened: min_line_coverage lowered from 0.8 to 0.7"
        );
    }
}
