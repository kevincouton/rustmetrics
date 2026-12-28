use crate::model::{
    format_line_ranges, lowest_coverage_files, Report, DEFAULT_MIN_LINES_FOR_LOWEST,
};
use crate::reporter::{cap_notice, Reporter};

pub struct MarkdownReporter;

pub const LOWEST_FILES_LIMIT: usize = 10;

impl MarkdownReporter {
    pub fn render_with_min_lines(&self, report: &Report, min_lines: usize) -> String {
        self.render_with_options(report, min_lines, None)
    }

    pub fn render_with_options(
        &self,
        report: &Report,
        min_lines: usize,
        max_rows: Option<usize>,
    ) -> String {
        let mut lines = summary_section(report);
        lines.extend(members_section(report));
        lines.extend(errors_section(report));
        lines.extend(violations_section(report));
        lines.extend(lowest_files_section(report, min_lines, max_rows));
        lines.extend(dead_code_section(report, max_rows));
        lines.extend(unused_deps_section(report, max_rows));
        lines.extend(functions_section(report, max_rows));
        lines.push(String::new());
        lines.join("\n")
    }
}

fn lowest_files_section(report: &Report, min_lines: usize, max_rows: Option<usize>) -> Vec<String> {
    if report.file_coverage.is_empty() {
        return Vec::new();
    }
    let limit = max_rows.unwrap_or(LOWEST_FILES_LIMIT);
    let mut out = vec![
        String::new(),
        format!(
            "### Lowest coverage files (bottom {limit} by line coverage, min {min_lines} executable lines)"
        ),
        String::new(),
    ];
    let total_eligible = report
        .file_coverage
        .iter()
        .filter(|f| f.lines_total >= min_lines as u64)
        .count();
    let lowest = lowest_coverage_files(&report.file_coverage, min_lines as u64, limit);
    if lowest.is_empty() && total_eligible == 0 {
        out.push(format!(
            "No files with at least {min_lines} executable lines."
        ));
        return out;
    }
    if !lowest.is_empty() {
        out.extend([
            "| File | Line coverage | Covered lines | Uncovered lines |".to_string(),
            "| --- | ---: | ---: | --- |".to_string(),
        ]);
    }
    for fc in &lowest {
        let ranges = if fc.uncovered_lines.is_empty() {
            if fc.lines_covered < fc.lines_total {
                "ranges unavailable".to_string()
            } else {
                "—".to_string()
            }
        } else {
            format_line_ranges(&fc.uncovered_lines)
        };
        out.push(format!(
            "| `{}` | {} | {} / {} | {} |",
            md_cell(&fc.file.display().to_string()),
            pct(fc.line_rate),
            fc.lines_covered,
            fc.lines_total,
            md_cell(&ranges)
        ));
    }
    if max_rows.is_some() && lowest.len() < total_eligible {
        out.push(format!("\n_{}_", cap_notice(lowest.len(), total_eligible)));
    }
    out
}

fn md_cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn pct(rate: f64) -> String {
    format!("{:.1}%", rate * 100.0)
}

fn metric_row(label: &str, count: usize, failed: bool, provider: &str) -> String {
    if failed {
        format!("| {label} | n/a | unevaluated — {provider} provider failed |")
    } else {
        format!("| {label} | {count} | |")
    }
}

fn summary_section(report: &Report) -> Vec<String> {
    let mut out = vec![
        "## rustmetrics report".to_string(),
        String::new(),
        format!(
            "Crate root: `{}`",
            md_cell(&report.crate_root.display().to_string())
        ),
        String::new(),
    ];
    if !report.errors.is_empty() {
        out.push(format!(
            "**Status:** ⚠️ PARTIAL / INCOMPLETE — {} provider error(s), {} threshold violation(s)",
            report.errors.len(),
            report.threshold_violations.len()
        ));
        out.push(String::new());
        out.push("> **Partial results:** failed providers are recorded in the `Errors — partial results` section below and their configured gates were left unevaluated, never treated as passing.".to_string());
    } else if report.threshold_violations.is_empty() {
        out.push("**Status:** ✅ all configured thresholds passed".to_string());
    } else {
        out.push(format!(
            "**Status:** ❌ {} threshold violation(s)",
            report.threshold_violations.len()
        ));
    }
    out.extend([
        String::new(),
        "| Metric | Value | Detail |".to_string(),
        "| --- | --- | --- |".to_string(),
    ]);
    match &report.coverage {
        Some(c) => {
            out.push(format!(
                "| Line coverage | {} | {} / {} lines |",
                pct(c.line_rate),
                c.lines_covered,
                c.lines_total
            ));
            let branch = c.branch_rate.map_or_else(|| "n/a".to_string(), pct);
            let function = c.function_rate.map_or_else(|| "n/a".to_string(), pct);
            out.push(format!("| Branch coverage | {branch} | |"));
            out.push(format!("| Function coverage | {function} | |"));
        }
        None if crate::partial::provider_failed(report, "coverage") => {
            out.push("| Coverage | n/a | unevaluated — coverage provider failed |".to_string());
        }
        None => out.push("| Coverage | skipped | |".to_string()),
    }
    out.push(metric_row(
        "Dead-code items",
        report.dead_code.len(),
        crate::partial::provider_failed(report, "dead_code"),
        "dead_code",
    ));
    out.push(metric_row(
        "Functions measured",
        report.function_sizes.len(),
        crate::partial::provider_failed(report, "function_size"),
        "function_size",
    ));
    if let Some(dc) = &report.diff_coverage {
        out.push(format!(
            "| Diff line coverage vs `{}` | {} | {} / {} changed executable lines |",
            md_cell(&dc.base_ref),
            pct(dc.line_rate),
            dc.lines_covered,
            dc.lines_changed
        ));
    }
    out.push(metric_row(
        "Unused Cargo dependencies",
        report.unused_deps.len(),
        crate::partial::provider_failed(report, "unused_deps"),
        "unused_deps",
    ));
    out
}

fn errors_section(report: &Report) -> Vec<String> {
    if report.errors.is_empty() {
        return Vec::new();
    }
    let mut out = vec![
        String::new(),
        "### Errors — partial results".to_string(),
        String::new(),
        "Provider failures left the listed thresholds **unevaluated** (not passing):".to_string(),
        String::new(),
        "| Provider | Kind | Tool | Message | Remediation | Unevaluated thresholds |".to_string(),
        "| --- | --- | --- | --- | --- | --- |".to_string(),
    ];
    for e in &report.errors {
        let gates = if e.affected_thresholds.is_empty() {
            "none configured".to_string()
        } else {
            e.affected_thresholds.join(", ")
        };
        out.push(format!(
            "| `{}` | `{}` | `{}` | {} | {} | `{}` |",
            md_cell(&e.provider),
            md_cell(&e.kind),
            md_cell(&e.tool),
            md_cell(&e.message),
            md_cell(&e.remediation),
            md_cell(&gates)
        ));
    }
    out
}

fn unused_deps_section(report: &Report, max_rows: Option<usize>) -> Vec<String> {
    if report.unused_deps.is_empty() {
        return Vec::new();
    }
    let limit = max_rows.unwrap_or(usize::MAX);
    let total = report.unused_deps.len();
    let shown = total.min(limit);
    let mut out = vec![
        String::new(),
        "### Unused dependencies".to_string(),
        String::new(),
        "| Manifest | Package | Dependency |".to_string(),
        "| --- | --- | --- |".to_string(),
    ];
    for dep in report.unused_deps.iter().take(shown) {
        out.push(format!(
            "| `{}` | `{}` | `{}` |",
            md_cell(&dep.manifest_path.display().to_string()),
            md_cell(&dep.package_name),
            md_cell(&dep.name)
        ));
    }
    if max_rows.is_some() && shown < total {
        out.push(format!("\n_{}_", cap_notice(shown, total)));
    }
    out
}

fn members_section(report: &Report) -> Vec<String> {
    if report.members.is_empty() {
        return Vec::new();
    }
    let mut out = vec![
        String::new(),
        "### Per-crate gate summary".to_string(),
        String::new(),
        "| Crate | Line cov (gate) | Dead code | Size fails | Unused deps | Status |".to_string(),
        "| --- | --- | ---: | ---: | ---: | --- |".to_string(),
    ];
    for row in crate::reporter::member_summary_rows(report) {
        out.push(format!(
            "| `{}` | {} | {} | {} | {} | {} |",
            md_cell(&row.name),
            md_cell(&row.line_cov),
            row.dead_code,
            row.size_fails,
            row.unused_deps,
            row.status
        ));
    }
    out
}

fn violations_section(report: &Report) -> Vec<String> {
    let mut out = vec![
        String::new(),
        "### Threshold violations".to_string(),
        String::new(),
    ];
    if report.threshold_violations.is_empty() {
        out.push("None.".to_string());
        return out;
    }
    if report.members.is_empty() {
        out.extend([
            "| Threshold | Detail | Actual | Limit |".to_string(),
            "| --- | --- | ---: | ---: |".to_string(),
        ]);
        for v in &report.threshold_violations {
            out.push(format!(
                "| `{}` | {} | {} | {} |",
                md_cell(&v.threshold),
                md_cell(&v.detail),
                v.actual,
                v.limit
            ));
        }
    } else {
        out.extend([
            "| Crate | Threshold | Detail | Actual | Limit |".to_string(),
            "| --- | --- | --- | ---: | ---: |".to_string(),
        ]);
        for v in &report.threshold_violations {
            out.push(format!(
                "| `{}` | `{}` | {} | {} | {} |",
                md_cell(v.member.as_deref().unwrap_or("-")),
                md_cell(&v.threshold),
                md_cell(&v.detail),
                v.actual,
                v.limit
            ));
        }
    }
    out
}

fn dead_code_section(report: &Report, max_rows: Option<usize>) -> Vec<String> {
    let limit = max_rows.unwrap_or(100);
    let total = report.dead_code.len();
    let shown = total.min(limit);
    let mut out = vec![String::new(), "### Dead code".to_string(), String::new()];
    if report.dead_code.is_empty() {
        out.push("None.".to_string());
        return out;
    }
    out.extend([
        "| Location | Kind | Name |".to_string(),
        "| --- | --- | --- |".to_string(),
    ]);
    for item in report.dead_code.iter().take(shown) {
        out.push(format!(
            "| `{}:{}` | {} | `{}` |",
            md_cell(&item.file.display().to_string()),
            item.line,
            md_cell(&item.item_kind),
            md_cell(&item.name)
        ));
    }
    if max_rows.is_some() && shown < total {
        out.push(format!("\n_{}_", cap_notice(shown, total)));
    } else if max_rows.is_none() && total > 100 {
        out.push(format!("\n_Showing first 100 of {total} dead-code items._"));
    }
    out
}

fn functions_section(report: &Report, max_rows: Option<usize>) -> Vec<String> {
    let limit = max_rows.unwrap_or(25);
    let mut funcs: Vec<_> = report.function_sizes.iter().collect();
    funcs.sort_by(|a, b| b.line_count.cmp(&a.line_count).then(a.name.cmp(&b.name)));
    let total = funcs.len();
    let shown = total.min(limit);

    let mut out = vec![
        String::new(),
        format!("### Largest functions (top {limit})"),
        String::new(),
    ];
    if funcs.is_empty() {
        out.push("No functions measured.".to_string());
        return out;
    }
    out.extend([
        "| Function | Location | Lines | Statements |".to_string(),
        "| --- | --- | ---: | ---: |".to_string(),
    ]);
    for f in funcs.into_iter().take(shown) {
        out.push(format!(
            "| `{}` | `{}:{}` | {} | {} |",
            md_cell(&f.name),
            md_cell(&f.file.display().to_string()),
            f.line_start,
            f.line_count,
            f.statement_count
        ));
    }
    if max_rows.is_some() && shown < total {
        out.push(format!("\n_{}_", cap_notice(shown, total)));
    }
    out
}

impl Reporter for MarkdownReporter {
    fn render(&self, report: &Report) -> String {
        self.render_with_min_lines(report, DEFAULT_MIN_LINES_FOR_LOWEST)
    }
}
