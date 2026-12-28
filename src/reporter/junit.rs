use crate::model::Report;
use crate::reporter::{relative_posix_path, Reporter};
use std::collections::BTreeSet;
use std::path::Path;

pub struct JUnitReporter;

/// XML 1.0 valid characters: #x9 | #xA | #xD | [#x20-#xD7FF] | [#xE000-#xFFFD] | [#x10000-#x10FFFF].
fn is_valid_xml_char(ch: char) -> bool {
    matches!(ch, '\u{9}' | '\u{A}' | '\u{D}')
        || ('\u{20}'..='\u{D7FF}').contains(&ch)
        || ('\u{E000}'..='\u{FFFD}').contains(&ch)
        || ('\u{10000}'..='\u{10FFFF}').contains(&ch)
}

/// Escape `& < > " '` and replace XML 1.0-forbidden characters with a space.
/// Never emits numeric character references for forbidden control chars, and
/// drops ESC (`U+001B`) so ANSI color sequences cannot survive inside XML.
pub fn escape_xml(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if !is_valid_xml_char(ch) {
            out.push(' ');
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\r' if attribute => out.push_str("&#13;"),
            '\t' if attribute => out.push_str("&#9;"),
            _ => out.push(ch),
        }
    }
    out
}

const GATE_GROUPS: [&str; 5] = [
    "coverage_gate",
    "function_size_gate",
    "dead_code_gate",
    "unused_deps_gate",
    "diff_coverage_gate",
];

fn group_for_threshold(threshold: &str) -> Option<&'static str> {
    match threshold {
        "min_line_coverage" | "min_branch_coverage" | "min_function_coverage" => {
            Some("coverage_gate")
        }
        "max_function_lines" | "max_function_statements" => Some("function_size_gate"),
        "max_dead_code_items" => Some("dead_code_gate"),
        "max_unused_deps" => Some("unused_deps_gate"),
        "min_diff_coverage" => Some("diff_coverage_gate"),
        _ => None,
    }
}

fn tag_open_case(name: &str, class: &str, file: Option<&str>, line: Option<usize>) -> String {
    let mut attrs = format!(
        "classname=\"{}\" name=\"{}\" time=\"0\"",
        escape_xml(class, true),
        escape_xml(name, true)
    );
    if let Some(f) = file {
        attrs.push_str(&format!(" file=\"{}\"", escape_xml(f, true)));
    }
    if let Some(l) = line.filter(|n| *n >= 1) {
        attrs.push_str(&format!(" line=\"{l}\""));
    }
    format!("<testcase {attrs}")
}

fn failure_case(v: &crate::model::ThresholdViolation, crate_root: &Path) -> String {
    let rel_file = v
        .file
        .as_deref()
        .map(|p| relative_posix_path(p, crate_root));
    let mut body = v.detail.clone();
    if let Some(f) = &rel_file {
        match v.line {
            Some(l) => body.push_str(&format!(" ({f}:{l})")),
            None => body.push_str(&format!(" ({f})")),
        }
    }
    format!(
        "{open}><failure message=\"{msg}\" type=\"{ty}\">{body}</failure></testcase>",
        open = tag_open_case(&v.threshold, "rustmetrics", rel_file.as_deref(), v.line),
        msg = escape_xml(&v.detail, true),
        ty = escape_xml(&v.threshold, true),
        body = escape_xml(&body, false),
    )
}

fn error_case(e: &crate::model::ProviderErrorInfo) -> String {
    let gates = if e.affected_thresholds.is_empty() {
        "none configured".to_string()
    } else {
        e.affected_thresholds.join(", ")
    };
    let body = format!(
        "remediation: {}\naffected thresholds: {}\nkind: {}\ntool: {}",
        e.remediation, gates, e.kind, e.tool
    );
    format!(
        "{open}><error message=\"{msg}\" type=\"{ty}\">{body}</error></testcase>",
        open = tag_open_case(
            &format!("provider_error: {}", e.provider),
            "rustmetrics.errors",
            None,
            None,
        ),
        msg = escape_xml(&e.message, true),
        ty = escape_xml(&e.kind, true),
        body = escape_xml(&body, false),
    )
}

struct Counts {
    tests: usize,
    failures: usize,
    errors: usize,
    skipped: usize,
}

impl Reporter for JUnitReporter {
    fn render(&self, report: &Report) -> String {
        let mut cases: Vec<String> = Vec::new();
        let mut failed_groups: BTreeSet<&str> = BTreeSet::new();
        let mut uneval_groups: BTreeSet<&str> = BTreeSet::new();

        for v in &report.threshold_violations {
            if let Some(g) = group_for_threshold(&v.threshold) {
                failed_groups.insert(g);
            }
            cases.push(failure_case(v, &report.crate_root));
        }
        for e in &report.errors {
            for t in &e.affected_thresholds {
                if let Some(g) = group_for_threshold(t) {
                    uneval_groups.insert(g);
                }
            }
            cases.push(error_case(e));
        }

        let mut counts = Counts {
            tests: cases.len(),
            failures: report.threshold_violations.len(),
            errors: report.errors.len(),
            skipped: 0,
        };

        for g in GATE_GROUPS {
            if failed_groups.contains(g) || uneval_groups.contains(g) {
                continue;
            }
            cases.push(format!(
                "{} />",
                tag_open_case(g, "rustmetrics", None, None)
            ));
            counts.tests += 1;
        }
        // Gates skipped only due to unevaluated provider failure (never fake pass).
        for g in GATE_GROUPS {
            if !failed_groups.contains(g) && uneval_groups.contains(g) {
                cases.push(format!(
                    "{}><skipped message=\"unevaluated due to provider failure\"/></testcase>",
                    tag_open_case(g, "rustmetrics", None, None)
                ));
                counts.tests += 1;
                counts.skipped += 1;
            }
        }
        let skipped = counts.skipped;

        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites name=\"rustmetrics\" tests=\"{t}\" failures=\"{f}\" errors=\"{e}\" skipped=\"{s}\" time=\"0\"><testsuite name=\"rustmetrics\" tests=\"{t}\" failures=\"{f}\" errors=\"{e}\" skipped=\"{s}\" time=\"0\">{body}</testsuite></testsuites>",
            t = counts.tests,
            f = counts.failures,
            e = counts.errors,
            s = skipped,
            body = cases.join("")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_xml_strips_control_chars_and_escapes_entities() {
        let raw = "a&b<c>d\"e'f\u{0}\u{1}\u{8}\u{b}\u{c}\u{e}\u{1f}\x1b[31mRED\x1b[0m é🚀\nline2";
        let out = escape_xml(raw, true);
        assert!(out.contains("a&amp;b&lt;c&gt;d&quot;e&apos;f"));
        assert!(out.contains("é🚀"));
        assert!(out.contains("&#10;line2"));
        assert!(!out.contains('\u{1b}'));
        assert!(!out.contains("&#0;") && !out.contains("&#11;") && !out.contains("&#27;"));
        for ch in out.chars() {
            assert!(is_valid_xml_char(ch));
        }
        let text_out = escape_xml("a\nb\rc", false);
        assert!(text_out.contains("a\nb\rc"));
    }

    #[test]
    fn junit_clean_report_has_passing_cases_and_deterministic_time() {
        let r = Report::new("demo".into());
        let xml = JUnitReporter.render(&r);
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(xml.contains("tests=\"5\" failures=\"0\" errors=\"0\" skipped=\"0\""));
        assert!(xml.contains("name=\"coverage_gate\""));
        assert!(!xml.contains("timestamp="));
        assert!(!xml.contains('\u{1b}'));
    }
}
