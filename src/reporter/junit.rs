use crate::cli::Args;
use crate::config::{Config, Thresholds};
use crate::model::Report;
use crate::reporter::{relative_posix_artifact as relative_posix_path, Reporter};
use std::collections::BTreeSet;
use std::path::Path;

pub const UNCONFIGURED_SKIP_MSG: &str = "gate not configured or provider disabled";
pub const UNEVAL_SKIP_MSG: &str = "unevaluated due to provider failure";

/// Which of the 5 canonical gate groups are configured (threshold set) and have
/// their underlying provider enabled, computed from resolved config + CLI flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateFlags {
    pub coverage: bool,
    pub function_size: bool,
    pub dead_code: bool,
    pub unused_deps: bool,
    pub diff_coverage: bool,
}

impl GateFlags {
    pub fn from_config_args(config: &Config, args: &Args) -> Self {
        let t = &config.thresholds;
        let cov_provider = config.providers.coverage.enabled && !args.no_coverage;
        let cov_threshold = t.min_line_coverage.is_some()
            || t.min_branch_coverage.is_some()
            || t.min_function_coverage.is_some();
        Self {
            coverage: cov_provider && cov_threshold,
            function_size: config.providers.function_size.enabled
                && !args.no_function_size
                && (t.max_function_lines.is_some() || t.max_function_statements.is_some()),
            dead_code: config.providers.dead_code.enabled
                && !args.no_dead_code
                && t.max_dead_code_items.is_some(),
            unused_deps: (config.providers.unused_deps.enabled || args.unused_deps)
                && !args.no_unused_deps
                && t.max_unused_deps.is_some(),
            // min_diff_coverage triggers its own diff collection pass even with --no-coverage.
            diff_coverage: t.min_diff_coverage.is_some(),
        }
    }

    fn enabled(self, group: &str) -> bool {
        match group {
            "coverage_gate" => self.coverage,
            "function_size_gate" => self.function_size,
            "dead_code_gate" => self.dead_code,
            "unused_deps_gate" => self.unused_deps,
            "diff_coverage_gate" => self.diff_coverage,
            _ => false,
        }
    }
}

impl Default for GateFlags {
    fn default() -> Self {
        let t = Thresholds::default();
        Self {
            coverage: t.min_line_coverage.is_some(),
            function_size: t.max_function_lines.is_some(),
            dead_code: t.max_dead_code_items.is_some(),
            unused_deps: false,
            diff_coverage: false,
        }
    }
}

pub struct JUnitReporter {
    pub gate_flags: GateFlags,
}

impl Default for JUnitReporter {
    fn default() -> Self {
        Self::with_gates(GateFlags::default())
    }
}

impl JUnitReporter {
    pub fn with_gates(gate_flags: GateFlags) -> Self {
        Self { gate_flags }
    }

    pub fn for_config(config: &Config, args: &Args) -> Self {
        Self::with_gates(GateFlags::from_config_args(config, args))
    }
}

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
    let case_name = v
        .member
        .as_deref()
        .map_or_else(|| v.threshold.clone(), |m| format!("{} [{m}]", v.threshold));
    format!(
        "{open}><failure message=\"{msg}\" type=\"{ty}\">{body}</failure></testcase>",
        open = tag_open_case(&case_name, "rustmetrics", rel_file.as_deref(), v.line),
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
            // Groups with measured violations already emit one <failure> testcase
            // per violation above; no extra group pseudo-case is added for them.
            if failed_groups.contains(g) {
                continue;
            }
            let skip_msg = if uneval_groups.contains(g) {
                Some(UNEVAL_SKIP_MSG)
            } else if !self.gate_flags.enabled(g) {
                Some(UNCONFIGURED_SKIP_MSG)
            } else if g == "coverage_gate" && report.coverage.is_none() {
                Some(UNEVAL_SKIP_MSG)
            } else {
                None
            };
            match skip_msg {
                Some(msg) => {
                    cases.push(format!(
                        "{}><skipped message=\"{}\"/></testcase>",
                        tag_open_case(g, "rustmetrics", None, None),
                        escape_xml(msg, true),
                    ));
                    counts.skipped += 1;
                }
                None => cases.push(format!(
                    "{} />",
                    tag_open_case(g, "rustmetrics", None, None)
                )),
            }
            counts.tests += 1;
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
    use crate::model::{CoverageSummary, ProviderErrorInfo, ThresholdViolation};
    use clap::Parser;

    fn flags_with(pairs: &[(&str, bool)]) -> GateFlags {
        let mut f = GateFlags {
            coverage: false,
            function_size: false,
            dead_code: false,
            unused_deps: false,
            diff_coverage: false,
        };
        for (name, val) in pairs {
            match *name {
                "coverage" => f.coverage = *val,
                "function_size" => f.function_size = *val,
                "dead_code" => f.dead_code = *val,
                "unused_deps" => f.unused_deps = *val,
                "diff_coverage" => f.diff_coverage = *val,
                other => panic!("unknown flag {other}"),
            }
        }
        f
    }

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
    fn junit_only_function_size_enabled_skips_other_four_gates() {
        let mut r = Report::new("demo".into());
        r.coverage = None;
        let xml = JUnitReporter::with_gates(flags_with(&[("function_size", true)])).render(&r);
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(
            xml.contains("tests=\"5\" failures=\"0\" errors=\"0\" skipped=\"4\""),
            "{xml}"
        );
        assert!(
            xml.contains("name=\"function_size_gate\" time=\"0\" />"),
            "{xml}"
        );
        for g in [
            "coverage_gate",
            "dead_code_gate",
            "unused_deps_gate",
            "diff_coverage_gate",
        ] {
            let needle = format!(
                "<testcase classname=\"rustmetrics\" name=\"{g}\" time=\"0\"><skipped message=\"{UNCONFIGURED_SKIP_MSG}\"/></testcase>"
            );
            assert!(xml.contains(&needle), "missing skip for {g}: {xml}");
        }
        assert!(!xml.contains("timestamp="));
        assert!(!xml.contains('\u{1b}'));
    }

    #[test]
    fn junit_all_gates_disabled_or_unconfigured_all_skipped() {
        let r = Report::new("demo".into());
        let xml = JUnitReporter::with_gates(flags_with(&[])).render(&r);
        assert!(
            xml.contains("tests=\"5\" failures=\"0\" errors=\"0\" skipped=\"5\""),
            "{xml}"
        );
        assert_eq!(xml.matches("<skipped ").count(), 5);
        assert_eq!(xml.matches("<testcase ").count(), 5);

        // Threshold unset even when provider enabled -> gate unconfigured -> skipped.
        let mut cfg = Config::default();
        cfg.thresholds.min_line_coverage = None;
        let args = Args::parse_from(["rustmetrics"]);
        let flags = GateFlags::from_config_args(&cfg, &args);
        assert!(!flags.coverage);
    }

    #[test]
    fn junit_partial_failed_coverage_never_fakes_pass() {
        let mut r = Report::new("demo".into());
        r.errors.push(ProviderErrorInfo {
            provider: "coverage".into(),
            kind: "tool_not_found".into(),
            tool: "cargo-llvm-cov".into(),
            message: "missing".into(),
            remediation: "install".into(),
            affected_thresholds: vec!["min_line_coverage".into()],
        });
        let xml =
            JUnitReporter::with_gates(flags_with(&[("coverage", true), ("function_size", true)]))
                .render(&r);
        assert!(
            xml.contains("tests=\"6\" failures=\"0\" errors=\"1\" skipped=\"4\""),
            "{xml}"
        );
        assert!(
            xml.contains(&format!(
                "name=\"coverage_gate\" time=\"0\"><skipped message=\"{UNEVAL_SKIP_MSG}\"/>"
            )),
            "{xml}"
        );
        assert!(xml.contains("provider_error: coverage"), "{xml}");
        assert!(
            !xml.contains("name=\"coverage_gate\" time=\"0\" />"),
            "{xml}"
        );
        // function_size was configured and measured -> passes even alongside error.
        assert!(
            xml.contains("name=\"function_size_gate\" time=\"0\" />"),
            "{xml}"
        );
    }

    #[test]
    fn junit_configured_coverage_pass_and_failed_overlap() {
        let mut r = Report::new("demo".into());
        r.coverage = Some(CoverageSummary {
            line_rate: 0.95,
            branch_rate: None,
            function_rate: None,
            lines_covered: 95,
            lines_total: 100,
        });
        let xml = JUnitReporter::with_gates(flags_with(&[("coverage", true)])).render(&r);
        assert!(
            xml.contains("name=\"coverage_gate\" time=\"0\" />"),
            "{xml}"
        );
        assert!(xml.contains("skipped=\"4\""), "{xml}");

        // Overlap: failed group with a violation plus an unrelated unevaluated error.
        r.threshold_violations.push(ThresholdViolation {
            threshold: "max_function_lines".into(),
            actual: 120.0,
            limit: 100.0,
            detail: "big".into(),
            file: None,
            line: None,
            member: None,
        });
        let xml2 =
            JUnitReporter::with_gates(flags_with(&[("coverage", true), ("function_size", true)]))
                .render(&r);
        assert!(xml2.contains("failures=\"1\""), "{xml2}");
        assert!(!xml2.contains("name=\"function_size_gate\""), "{xml2}");
        assert!(
            xml2.contains("name=\"coverage_gate\" time=\"0\" />"),
            "{xml2}"
        );
    }
}

#[cfg(test)]
mod member_case_tests {
    use super::*;

    #[test]
    fn member_field_adds_suffix_only_when_present() {
        let mut v = crate::model::ThresholdViolation {
            threshold: "min_line_coverage".to_string(),
            actual: 0.5,
            limit: 0.8,
            detail: "low".to_string(),
            file: None,
            line: None,
            member: None,
        };
        let single = failure_case(&v, Path::new("."));
        assert!(single.contains("name=\"min_line_coverage\""));
        assert!(!single.contains('['));
        v.member = Some("a<b".to_string());
        let ws = failure_case(&v, Path::new("."));
        assert!(ws.contains("name=\"min_line_coverage [a&lt;b]\""), "{ws}");
    }
}
