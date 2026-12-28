use crate::model::{
    format_line_ranges, lowest_coverage_files, Report, DEFAULT_MIN_LINES_FOR_LOWEST,
};
use crate::reporter::{cap_notice, Reporter};

fn file_coverage_lines(report: &Report, min_lines: usize, max_rows: Option<usize>) -> Vec<String> {
    if report.file_coverage.is_empty() {
        return Vec::new();
    }
    let limit = max_rows.unwrap_or(25);
    let mut out = vec![
        String::new(),
        format!("File coverage (lowest {limit}, min {min_lines} executable lines)"),
    ];
    let total_eligible = report
        .file_coverage
        .iter()
        .filter(|f| f.lines_total >= min_lines as u64)
        .count();
    let files = lowest_coverage_files(&report.file_coverage, min_lines as u64, limit);
    let shown = files.len();
    for fc in files {
        let ranges = if fc.uncovered_lines.is_empty() {
            if fc.lines_covered < fc.lines_total {
                "ranges unavailable".to_string()
            } else {
                "none reported".to_string()
            }
        } else {
            format_line_ranges(&fc.uncovered_lines)
        };
        out.push(format!(
            "  {}: {:.1}% ({}/{} lines) uncovered: {}",
            fc.file.display(),
            fc.line_rate * 100.0,
            fc.lines_covered,
            fc.lines_total,
            ranges
        ));
    }
    if max_rows.is_some() && shown < total_eligible {
        out.push(format!("  {}", cap_notice(shown, total_eligible)));
    }
    out
}

pub struct HumanReporter;

impl HumanReporter {
    pub fn render_with_min_lines(&self, report: &Report, min_lines: usize) -> String {
        render_human(report, min_lines, false)
    }

    pub fn render_with_options(
        &self,
        report: &Report,
        min_lines: usize,
        max_rows: Option<usize>,
    ) -> String {
        render_human_rows(report, min_lines, false, max_rows)
    }
}

fn paint(text: &str, ansi: &str, color: bool) -> String {
    if color {
        format!("\x1b[{ansi}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

fn errors_block(report: &Report, color: bool) -> Vec<String> {
    if report.errors.is_empty() {
        return Vec::new();
    }
    let mut out = vec![
        String::new(),
        paint(
            "Errors (incomplete results — provider failures; affected gates unevaluated)",
            "1;31",
            color,
        ),
    ];
    for e in &report.errors {
        out.push(format!(
            "  {} [{}] (tool {}): {}",
            e.provider, e.kind, e.tool, e.message
        ));
        out.push(format!("    Remediation: {}", e.remediation));
        let gates = if e.affected_thresholds.is_empty() {
            "none configured".to_string()
        } else {
            e.affected_thresholds.join(", ")
        };
        out.push(format!("    Unevaluated thresholds: {gates}"));
    }
    out
}

fn coverage_lines(report: &Report, color: bool) -> Vec<String> {
    let mut lines = vec![paint("Coverage", "1", color)];
    match &report.coverage {
        Some(c) => {
            lines.push(format!(
                "  Line coverage: {:.1}% ({} / {} lines)",
                c.line_rate * 100.0,
                c.lines_covered,
                c.lines_total
            ));
            let branch = c
                .branch_rate
                .map_or_else(|| "n/a".to_string(), |r| format!("{:.1}%", r * 100.0));
            lines.push(format!("  Branch coverage: {branch}"));
        }
        None if crate::partial::provider_failed(report, "coverage") => {
            lines.push("  (unevaluated — coverage provider failed)".to_string());
        }
        None => lines.push("  (skipped)".to_string()),
    }
    lines.push(String::new());
    if let Some(dc) = &report.diff_coverage {
        lines.push(format!(
            "  Diff coverage vs {}: {:.1}% ({} / {} changed lines)",
            dc.base_ref,
            dc.line_rate * 100.0,
            dc.lines_covered,
            dc.lines_changed
        ));
        lines.push(String::new());
    }
    lines
}

fn dead_lines(report: &Report, color: bool, max_rows: Option<usize>) -> Vec<String> {
    let mut lines = vec![paint("Dead code", "1", color)];
    let total = report.dead_code.len();
    let shown = total.min(max_rows.unwrap_or(usize::MAX));
    if total == 0 {
        if crate::partial::provider_failed(report, "dead_code") {
            lines.push("  (unevaluated — dead_code provider failed)".to_string());
        } else {
            lines.push("  None".to_string());
        }
    } else {
        for item in report.dead_code.iter().take(shown) {
            lines.push(format!(
                "  {}:{}:{} unused {} `{}`",
                item.file.display(),
                item.line,
                item.column,
                item.item_kind,
                item.name
            ));
        }
        if max_rows.is_some() && shown < total {
            lines.push(format!("  {}", cap_notice(shown, total)));
        }
    }
    lines.push(String::new());
    lines
}

fn function_size_lines(report: &Report, color: bool, max_rows: Option<usize>) -> Vec<String> {
    let mut lines = vec![paint("Function size", "1", color)];
    let total = report.function_sizes.len();
    let shown = total.min(max_rows.unwrap_or(usize::MAX));
    if total == 0 {
        if crate::partial::provider_failed(report, "function_size") {
            lines.push("  (unevaluated — function_size provider failed)".to_string());
        } else {
            lines.push("  None".to_string());
        }
    } else {
        for func in report.function_sizes.iter().take(shown) {
            lines.push(format!(
                "  {}:{}  {}  {} lines  {} statements",
                func.file.display(),
                func.line_start,
                func.name,
                func.line_count,
                func.statement_count
            ));
        }
        if max_rows.is_some() && shown < total {
            lines.push(format!("  {}", cap_notice(shown, total)));
        }
    }
    lines
}

fn unused_dep_lines(report: &Report, color: bool, max_rows: Option<usize>) -> Vec<String> {
    if report.unused_deps.is_empty() && !crate::partial::provider_failed(report, "unused_deps") {
        return Vec::new();
    }
    let total = report.unused_deps.len();
    let shown = total.min(max_rows.unwrap_or(usize::MAX));
    let mut lines = vec![String::new(), paint("Unused dependencies", "1", color)];
    if total == 0 {
        lines.push("  (unevaluated — unused_deps provider failed)".to_string());
    } else {
        for dep in report.unused_deps.iter().take(shown) {
            lines.push(format!(
                "  {}: {} (package {})",
                dep.manifest_path.display(),
                dep.name,
                dep.package_name
            ));
        }
        if max_rows.is_some() && shown < total {
            lines.push(format!("  {}", cap_notice(shown, total)));
        }
    }
    lines
}

pub(crate) fn render_human(report: &Report, min_lines: usize, color: bool) -> String {
    render_human_rows(report, min_lines, color, None)
}

pub(crate) fn render_human_rows(
    report: &Report,
    min_lines: usize,
    color: bool,
    max_rows: Option<usize>,
) -> String {
    let mut lines = vec![format!("Crate: {}", report.crate_root.display())];
    if !report.errors.is_empty() {
        lines.push(paint(
            &format!(
                "PARTIAL RESULTS — {} provider error(s); affected gates unevaluated",
                report.errors.len()
            ),
            "1;33",
            color,
        ));
    }
    lines.push(String::new());
    lines.extend(coverage_lines(report, color));
    lines.extend(dead_lines(report, color, max_rows));
    lines.extend(function_size_lines(report, color, max_rows));
    lines.extend(unused_dep_lines(report, color, max_rows));

    if !report.threshold_violations.is_empty() {
        lines.push(String::new());
        lines.push(paint("Threshold violations", "1;31", color));
        for v in &report.threshold_violations {
            lines.push(format!("  {}: {}", v.threshold, v.detail));
        }
    }

    lines.extend(errors_block(report, color));
    lines.extend(file_coverage_lines(report, min_lines, max_rows));
    lines.join("\n")
}

pub fn render_with_color(report: &Report, color: bool) -> String {
    render_human(report, DEFAULT_MIN_LINES_FOR_LOWEST, color)
}

impl Reporter for HumanReporter {
    fn render(&self, report: &Report) -> String {
        self.render_with_min_lines(report, DEFAULT_MIN_LINES_FOR_LOWEST)
    }
}
