pub mod agent;
pub mod html;
pub mod human;
pub mod json;
pub mod junit;
pub mod markdown;
pub mod sarif;

use crate::model::Report;
use std::path::Path;

pub trait Reporter {
    fn render(&self, report: &Report) -> String;
}

/// One row of the workspace Per-crate gate summary table.
pub(crate) struct MemberSummaryRow {
    pub name: String,
    pub line_cov: String,
    pub dead_code: String,
    pub size_fails: usize,
    pub unused_deps: String,
    pub status: &'static str,
}

/// Per-crate summary rows sorted failing-first (`passed == false` before `true`), then name.
pub(crate) fn member_summary_rows(report: &Report) -> Vec<MemberSummaryRow> {
    let mut members: Vec<&crate::model::MemberReport> = report.members.iter().collect();
    members.sort_by(|a, b| a.passed.cmp(&b.passed).then_with(|| a.name.cmp(&b.name)));
    members
        .into_iter()
        .map(|m| {
            let line_cov = match (&m.coverage, m.thresholds.min_line_coverage) {
                (Some(c), Some(g)) => {
                    format!("{:.1}% (>= {:.1}%)", c.line_rate * 100.0, g * 100.0)
                }
                (Some(c), None) => format!("{:.1}% (no gate)", c.line_rate * 100.0),
                (None, _) => "n/a".to_string(),
            };
            let size_fails = m
                .violations
                .iter()
                .filter(|v| {
                    v.threshold == "max_function_lines" || v.threshold == "max_function_statements"
                })
                .count();
            let status = if !m.violations.is_empty() {
                "FAIL"
            } else if !m.passed {
                "PARTIAL"
            } else {
                "PASS"
            };
            MemberSummaryRow {
                name: m.name.clone(),
                line_cov,
                dead_code: m.dead_code.len().to_string(),
                size_fails,
                unused_deps: m.unused_deps.len().to_string(),
                status,
            }
        })
        .collect()
}

#[cfg(test)]
mod member_summary_tests {
    use super::*;
    use crate::config::Thresholds;
    use crate::model::{CoverageSummary, MemberReport, ThresholdViolation};

    #[test]
    fn rows_sorted_failing_first_and_render_metrics() {
        let mk = |name: &str, passed: bool, viol: usize, rate: Option<f64>| MemberReport {
            name: name.to_string(),
            manifest_dir: ".".into(),
            thresholds: Thresholds {
                min_line_coverage: Some(0.8),
                ..Thresholds::default()
            },
            coverage: rate.map(|r| CoverageSummary {
                line_rate: r,
                branch_rate: None,
                function_rate: None,
                lines_covered: 1,
                lines_total: 2,
            }),
            dead_code: Vec::new(),
            function_sizes: Vec::new(),
            unused_deps: Vec::new(),
            diff_coverage: None,
            violations: (0..viol)
                .map(|_| ThresholdViolation {
                    threshold: "max_function_lines".into(),
                    actual: 120.0,
                    limit: 100.0,
                    detail: "d".into(),
                    file: None,
                    line: None,
                    member: None,
                })
                .collect(),
            passed,
        };
        let mut report = Report::new(".".into());
        report.members = vec![
            mk("z-pass", true, 0, Some(1.0)),
            mk("b-fail", false, 2, Some(0.4)),
            mk("a-fail", false, 1, None),
        ];
        let rows = member_summary_rows(&report);
        assert_eq!(rows[0].name, "a-fail");
        assert_eq!(rows[0].status, "FAIL");
        assert_eq!(rows[0].line_cov, "n/a");
        assert_eq!(rows[1].name, "b-fail");
        assert_eq!(rows[1].size_fails, 2);
        assert_eq!(rows[1].line_cov, "40.0% (>= 80.0%)");
        assert_eq!(rows[2].name, "z-pass");
        assert_eq!(rows[2].status, "PASS");
        assert!(!rows[2].line_cov.contains("no gate"));

        let mut no_gate = Report::new(".".into());
        no_gate.members = vec![mk("c", true, 0, Some(0.9))];
        no_gate.members[0].thresholds.min_line_coverage = None;
        assert_eq!(member_summary_rows(&no_gate)[0].line_cov, "90.0% (no gate)");
    }
}

/// Shared `--max-rows` omission notice used by human, Markdown, and HTML.
pub fn cap_notice(shown: usize, total: usize) -> String {
    let omitted = total.saturating_sub(shown);
    format!(
        "showing {shown} of {total} ({omitted} more items omitted — raise --max-rows or use --format json)"
    )
}

/// Whether `--max-rows` omitted any rows in human/markdown/html sections.
pub(crate) fn max_rows_truncated(
    report: &Report,
    min_lines: usize,
    max_rows: Option<usize>,
) -> bool {
    let Some(n) = max_rows else {
        return false;
    };
    let lowest_total = report
        .file_coverage
        .iter()
        .filter(|fc| fc.lines_total >= min_lines as u64)
        .count();
    report.dead_code.len() > n
        || report.function_sizes.len() > n
        || report.unused_deps.len() > n
        || lowest_total > n
}

pub fn is_supported_format(format: &str) -> bool {
    matches!(
        format.trim().to_ascii_lowercase().as_str(),
        "human" | "json" | "junit" | "markdown" | "md" | "html" | "sarif" | "agent" | "llm"
    )
}

pub fn reporter_for(format: &str) -> Box<dyn Reporter> {
    match format.trim().to_ascii_lowercase().as_str() {
        "json" => Box::new(json::JsonReporter),
        "junit" => Box::new(junit::JUnitReporter::default()),
        "markdown" | "md" => Box::new(markdown::MarkdownReporter),
        "html" => Box::new(html::HtmlReporter),
        "sarif" => Box::new(sarif::SarifReporter),
        "agent" | "llm" => Box::new(agent::AgentReporter::default()),
        _ => Box::new(human::HumanReporter),
    }
}

fn strip_root_str(p: &str, root: &str) -> Option<String> {
    let root_trim = root.trim_end_matches('/');
    if root_trim.is_empty() || root_trim == "." {
        return None;
    }
    p.strip_prefix(root_trim).and_then(|rest| {
        if rest.is_empty() {
            Some(String::new())
        } else {
            rest.strip_prefix('/').map(str::to_string)
        }
    })
}

/// Infallible artifact-path helper for SARIF/JUnit URIs (always returns a clean
/// relative POSIX string, falling back to `Cargo.toml`). Distinct from
/// `crate::model::relative_posix_path`, which returns `Option<String>` and is the
/// canonical strict crate-relative helper for `Report` path fields.
pub fn relative_posix_artifact(path: &Path, crate_root: &Path) -> String {
    let mut candidate: Option<String> = None;
    if path.is_absolute() {
        if let (Ok(canon_p), Ok(canon_root)) = (path.canonicalize(), crate_root.canonicalize()) {
            if let Ok(rel) = canon_p.strip_prefix(&canon_root) {
                let s = rel.to_string_lossy().replace('\\', "/");
                if !s.is_empty() {
                    candidate = Some(s);
                }
            }
        }
    }
    let raw = path.to_string_lossy().replace('\\', "/");
    if candidate.is_none() {
        let root_str = crate_root.to_string_lossy().replace('\\', "/");
        candidate = strip_root_str(&raw, &root_str);
    }
    let mut s = candidate.unwrap_or(raw);
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    // Drop `.` and `..` path segments so artifact URIs can never traverse upward.
    let parts: Vec<&str> = s
        .split('/')
        .filter(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
        .collect();
    if parts.is_empty() {
        "Cargo.toml".to_string()
    } else {
        parts.join("/")
    }
}

/// Percent-encode a relative POSIX path as a strict RFC 3986 relative URI reference
/// suitable for SARIF `artifactLocation.uri` (no spaces, `<`, `>`, `#`, or leading `/`).
pub fn relative_posix_uri(path: &Path, crate_root: &Path) -> String {
    let rel = relative_posix_artifact(path, crate_root);
    let mut out = String::with_capacity(rel.len());
    for byte in rel.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(char::from(*byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod path_tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn relative_posix_path_strips_root_and_backslashes() {
        let root = PathBuf::from("/tmp/crate-root");
        assert_eq!(
            relative_posix_artifact(Path::new("/tmp/crate-root/src/lib.rs"), &root),
            "src/lib.rs"
        );
        assert_eq!(
            relative_posix_artifact(Path::new("./src\\mod.rs"), &root),
            "src/mod.rs"
        );
        assert_eq!(
            relative_posix_artifact(Path::new("src/a.rs"), Path::new(".")),
            "src/a.rs"
        );
        assert_eq!(
            relative_posix_uri(Path::new("src/<bad> name.rs"), &root),
            "src/%3Cbad%3E%20name.rs"
        );
        assert_eq!(
            relative_posix_artifact(Path::new("../outside/foo.rs"), &root),
            "outside/foo.rs"
        );
        assert_eq!(
            relative_posix_artifact(Path::new("src/./../a.rs"), &root),
            "src/a.rs"
        );
        assert_eq!(relative_posix_artifact(Path::new("."), &root), "Cargo.toml");
    }
}
