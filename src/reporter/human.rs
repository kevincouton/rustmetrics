use crate::model::{
    format_line_ranges, lowest_coverage_files, Report, DEFAULT_MIN_LINES_FOR_LOWEST,
};
use crate::reporter::Reporter;

fn file_coverage_lines(report: &Report, min_lines: usize) -> Vec<String> {
    if report.file_coverage.is_empty() {
        return Vec::new();
    }
    let mut out = vec![
        String::new(),
        format!("File coverage (lowest 25, min {min_lines} executable lines)"),
    ];
    for fc in lowest_coverage_files(&report.file_coverage, min_lines as u64, 25) {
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
    out
}

pub struct HumanReporter;

impl HumanReporter {
    pub fn render_with_min_lines(&self, report: &Report, min_lines: usize) -> String {
        self.render_inner(report, min_lines)
    }

    fn render_inner(&self, report: &Report, min_lines: usize) -> String {
        let mut lines = Vec::new();
        lines.push(format!("Crate: {}", report.crate_root.display()));
        lines.push(String::new());

        lines.push("Coverage".to_string());
        match &report.coverage {
            Some(c) => lines.push(format!(
                "  Line coverage: {:.1}% ({} / {} lines)",
                c.line_rate * 100.0,
                c.lines_covered,
                c.lines_total
            )),
            None => lines.push("  (skipped)".to_string()),
        }
        if let Some(c) = &report.coverage {
            let branch = c
                .branch_rate
                .map_or_else(|| "n/a".to_string(), |r| format!("{:.1}%", r * 100.0));
            lines.push(format!("  Branch coverage: {branch}"));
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
        }
        lines.push(String::new());

        lines.push("Dead code".to_string());
        if report.dead_code.is_empty() {
            lines.push("  None".to_string());
        } else {
            for item in &report.dead_code {
                lines.push(format!(
                    "  {}:{}:{} unused {} `{}`",
                    item.file.display(),
                    item.line,
                    item.column,
                    item.item_kind,
                    item.name
                ));
            }
        }
        lines.push(String::new());

        lines.push("Function size".to_string());
        if report.function_sizes.is_empty() {
            lines.push("  None".to_string());
        } else {
            for func in &report.function_sizes {
                lines.push(format!(
                    "  {}:{}  {}  {} lines  {} statements",
                    func.file.display(),
                    func.line_start,
                    func.name,
                    func.line_count,
                    func.statement_count
                ));
            }
        }

        if !report.unused_deps.is_empty() {
            lines.push(String::new());
            lines.push("Unused dependencies".to_string());
            for dep in &report.unused_deps {
                lines.push(format!(
                    "  {}: {} (package {})",
                    dep.manifest_path.display(),
                    dep.name,
                    dep.package_name
                ));
            }
        }

        if !report.threshold_violations.is_empty() {
            lines.push(String::new());
            lines.push("Threshold violations".to_string());
            for v in &report.threshold_violations {
                lines.push(format!("  {}: {}", v.threshold, v.detail));
            }
        }

        lines.extend(file_coverage_lines(report, min_lines));
        lines.join("\n")
    }
}

impl Reporter for HumanReporter {
    fn render(&self, report: &Report) -> String {
        self.render_with_min_lines(report, DEFAULT_MIN_LINES_FOR_LOWEST)
    }
}
