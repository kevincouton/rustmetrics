use crate::model::{display_path, format_line_ranges, FunctionMetric, Report, ThresholdViolation};
use crate::reporter::Reporter;
use std::collections::BTreeSet;
use std::path::{Component, Path};

pub const DEFAULT_AGENT_MAX_FINDINGS: usize = 25;
pub const DEFAULT_TOP_OFFENDING_FILES: usize = 15;

/// Budget/shaping options for the token-budgeted `agent` report.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentOptions {
    pub max_findings: usize,
    /// Whether `max_findings` came from an explicit CLI `--max-findings` flag.
    /// When false, `top_offending_files` (default 15) caps the file list instead.
    pub max_findings_explicit: bool,
    pub top_functions: Option<usize>,
    pub remediation: bool,
    /// Explicit `--rerun-command="<cmd>"` override (used when non-empty).
    pub rerun_command: Option<String>,
    /// Auto-derived verification command when `rerun_command` is absent/empty.
    pub auto_rerun_command: String,
    pub include_snippets: bool,
    pub include_nonviolating: bool,
    pub min_line_coverage: Option<f64>,
    pub min_diff_coverage: Option<f64>,
    pub max_function_lines: Option<usize>,
    pub max_function_statements: Option<usize>,
    pub max_dead_code_items: Option<usize>,
    pub max_unused_deps: Option<usize>,
    pub min_lines_for_lowest: usize,
    pub top_offending_files: usize,
}

impl Default for AgentOptions {
    fn default() -> Self {
        Self {
            max_findings: DEFAULT_AGENT_MAX_FINDINGS,
            max_findings_explicit: false,
            top_functions: None,
            remediation: true,
            rerun_command: None,
            auto_rerun_command: "rustmetrics . --format agent".to_string(),
            include_snippets: false,
            include_nonviolating: false,
            min_line_coverage: None,
            min_diff_coverage: None,
            max_function_lines: None,
            max_function_statements: None,
            max_dead_code_items: None,
            max_unused_deps: None,
            min_lines_for_lowest: 10,
            top_offending_files: DEFAULT_TOP_OFFENDING_FILES,
        }
    }
}

#[derive(Default)]
pub struct AgentReporter {
    pub options: AgentOptions,
    /// Exit code already decided by the runner's exit policy (`partial::report_exit_code`).
    /// When `None` (direct unit-test renders), title falls back to report shape alone.
    pub decided_exit_code: Option<i32>,
}

impl AgentReporter {
    pub fn new(options: AgentOptions) -> Self {
        Self {
            options,
            decided_exit_code: None,
        }
    }

    pub fn with_decided_exit_code(mut self, code: i32) -> Self {
        self.decided_exit_code = Some(code);
        self
    }

    fn line_limit(&self, report: &Report) -> Option<usize> {
        violation_limit(report, "max_function_lines")
            .map(|v| v as usize)
            .or(self.options.max_function_lines)
    }

    fn statement_limit(&self, report: &Report) -> Option<usize> {
        violation_limit(report, "max_function_statements")
            .map(|v| v as usize)
            .or(self.options.max_function_statements)
    }

    fn function_violates(&self, report: &Report, f: &FunctionMetric) -> bool {
        let over_lines = self
            .line_limit(report)
            .is_some_and(|max| f.line_count > max);
        let over_stmts = self
            .statement_limit(report)
            .is_some_and(|max| f.statement_count > max);
        over_lines || over_stmts
    }

    /// Violating functions first (largest line_count first, deterministic ties),
    /// then largest passing functions only when `include_nonviolating` is set.
    fn selected_functions<'a>(&self, report: &'a Report) -> (Vec<&'a FunctionMetric>, usize) {
        let mut violating: Vec<&FunctionMetric> = report
            .function_sizes
            .iter()
            .filter(|f| self.function_violates(report, f))
            .collect();
        sort_functions_by_size(&mut violating);
        let mut ordered = violating;
        if self.options.include_nonviolating {
            let mut passing: Vec<&FunctionMetric> = report
                .function_sizes
                .iter()
                .filter(|f| !self.function_violates(report, f))
                .collect();
            sort_functions_by_size(&mut passing);
            ordered.extend(passing);
        }
        // Explicit --top-functions governs on its own; otherwise --max-findings applies.
        let func_cap = self
            .options
            .top_functions
            .unwrap_or(self.options.max_findings);
        let total = ordered.len();
        ordered.truncate(func_cap);
        (ordered, total)
    }

    /// Whether `--max-findings` / `--top-functions` caps actually omitted items.
    pub fn is_truncated(&self, report: &Report) -> bool {
        let (selected, total_selected) = self.selected_functions(report);
        let dead_omitted = report
            .threshold_violations
            .iter()
            .any(|v| group_tag(&v.threshold) == "dead_code")
            && report.dead_code.len() > self.options.max_findings;
        report.unused_deps.len() > self.options.max_findings
            || dead_omitted
            || total_selected > selected.len()
            || sorted_offending_files(report).len() > self.offending_files_cap()
    }

    fn offending_files_cap(&self) -> usize {
        if self.options.max_findings_explicit {
            self.options.max_findings
        } else {
            self.options
                .top_offending_files
                .min(self.options.max_findings)
        }
    }

    fn render_report(&self, report: &Report) -> String {
        let failed = !report.threshold_violations.is_empty();
        let mut lines = Vec::new();
        lines.push(result_title(
            failed,
            !report.errors.is_empty(),
            self.decided_exit_code,
        ));
        lines.push(String::new());
        lines.extend(error_section(report));
        lines.extend(summary_section(self, report));

        let groups = self.build_groups(report);
        let mut files_rendered = false;
        if groups.is_empty() {
            if report.errors.is_empty() {
                lines.push("All configured thresholds passed.".to_string());
            } else {
                lines.push(
                    "No measured threshold violations (some gates unevaluated — fix environment errors above)."
                        .to_string(),
                );
            }
        } else {
            let noun = if groups.len() == 1 { "group" } else { "groups" };
            lines.push(format!(
                "## Violations to fix ({} {noun}; fix code/tests, NEVER edit rustmetrics.toml thresholds)",
                groups.len()
            ));
            lines.push(String::new());
            for (idx, (tag, violations)) in groups.iter().enumerate() {
                render_group(
                    self,
                    report,
                    idx + 1,
                    tag,
                    violations,
                    &mut files_rendered,
                    &mut lines,
                );
            }
        }

        if !files_rendered && report.members.is_empty() {
            let uncovered_block = offending_files_block(self, report);
            if !uncovered_block.is_empty() {
                push_blank(&mut lines);
                lines.push("## Top uncovered files (compact line ranges)".to_string());
                lines.push(String::new());
                lines.extend(uncovered_block);
                if self.options.remediation {
                    lines.push("   Fix: cover the uncovered lines above with tests; NEVER lower coverage thresholds.".to_string());
                }
            }
        }

        let snippet_lines = snippets_section(self, report);
        if !snippet_lines.is_empty() {
            push_blank(&mut lines);
            lines.extend(snippet_lines);
        }
        push_blank(&mut lines);
        lines.extend(reverify_section(&self.options, report));
        lines.join("\n")
    }

    fn build_groups<'a>(&self, report: &'a Report) -> Vec<(String, Vec<&'a ThresholdViolation>)> {
        let mut groups: Vec<(String, Vec<&ThresholdViolation>)> = Vec::new();
        for v in &report.threshold_violations {
            let tag = group_tag(&v.threshold).to_string();
            if let Some((_, list)) = groups.iter_mut().find(|(t, _)| *t == tag) {
                list.push(v);
            } else {
                groups.push((tag, vec![v]));
            }
        }
        // Synthesize groups from report arrays only in single-crate mode (in workspace
        // mode members have their own effective overrides, not root limits).
        if report.members.is_empty() {
            if !groups.iter().any(|(t, _)| t == "dead_code")
                && self
                    .options
                    .max_dead_code_items
                    .is_some_and(|max| report.dead_code.len() > max)
            {
                groups.push(("dead_code".to_string(), Vec::new()));
            }
            if !groups.iter().any(|(t, _)| t == "function_size")
                && report
                    .function_sizes
                    .iter()
                    .any(|f| self.function_violates(report, f))
            {
                groups.push(("function_size".to_string(), Vec::new()));
            }
        }
        for (_, list) in &mut groups {
            list.sort_by(|a, b| {
                (&a.threshold, &a.file, a.line).cmp(&(&b.threshold, &b.file, b.line))
            });
        }
        groups.sort_by(|(ta, _), (tb, _)| {
            (group_rank(ta), ta.as_str()).cmp(&(group_rank(tb), tb.as_str()))
        });
        groups
    }
}

impl Reporter for AgentReporter {
    fn render(&self, report: &Report) -> String {
        self.render_report(report)
    }
}

fn violation_limit(report: &Report, threshold: &str) -> Option<f64> {
    report
        .threshold_violations
        .iter()
        .find(|v| v.threshold == threshold)
        .map(|v| v.limit)
}

fn group_tag(threshold: &str) -> &str {
    match threshold {
        "min_line_coverage" | "min_branch_coverage" | "min_function_coverage" => "coverage",
        "min_diff_coverage" => "diff_coverage",
        "max_dead_code_items" => "dead_code",
        "max_function_lines" | "max_function_statements" => "function_size",
        "max_unused_deps" => "unused_deps",
        other => other,
    }
}

fn group_rank(tag: &str) -> usize {
    match tag {
        "coverage" => 0,
        "diff_coverage" => 1,
        "dead_code" => 2,
        "function_size" => 3,
        "unused_deps" => 4,
        _ => 5,
    }
}

fn pct(rate: f64) -> String {
    format!("{:.1}%", rate * 100.0)
}

fn result_title(has_violations: bool, has_errors: bool, decided_exit_code: Option<i32>) -> String {
    if let Some(code) = decided_exit_code {
        return match code {
            0 if has_errors => "# RUSTMETRICS RESULT: PASS (exit 0 — partial results with provider errors; partial_on_error_fail_open enabled and no threshold violations)".to_string(),
            0 => "# RUSTMETRICS RESULT: PASS (exit 0 = all gates passed)".to_string(),
            1 if !has_errors => {
                "# RUSTMETRICS RESULT: FAIL (exit 1 = threshold violations only)".to_string()
            }
            1 if has_violations => {
                "# RUSTMETRICS RESULT: FAIL (exit 1 — threshold violations AND tool/provider errors coexist)".to_string()
            }
            1 => "# RUSTMETRICS RESULT: FAIL (exit 1 — tool/provider errors mapped to legacy exit code 1)".to_string(),
            _ if has_violations => format!("# RUSTMETRICS RESULT: FAIL (exit {code} — threshold violations AND tool/provider errors coexist)"),
            _ => format!("# RUSTMETRICS RESULT: FAIL (exit {code} — tool/provider errors; see environment errors below)"),
        };
    }
    match (has_violations, has_errors) {
        (false, false) => "# RUSTMETRICS RESULT: PASS (exit 0 = all gates passed)".to_string(),
        (true, false) => {
            "# RUSTMETRICS RESULT: FAIL (exit 1 = threshold violations only)".to_string()
        }
        (false, true) => "# RUSTMETRICS RESULT: FAIL (tool/provider errors — fix environment first; tool errors exit 3 and timeouts exit 4, not exit 1 violations-only)".to_string(),
        (true, true) => {
            // Exit precedence is owned by partial::report_exit_code / finish_run
            // (violations exit 1 win over provider errors). Never claim
            // `exit 1 = threshold violations only` when report.errors is non-empty.
            "# RUSTMETRICS RESULT: FAIL (tool/provider errors AND threshold violations — fix environment first; exit precedence exits 1 for violations even when errors coexist, whereas tool errors alone exit 3/4)".to_string()
        }
    }
}

fn sort_functions_by_size(funcs: &mut Vec<&FunctionMetric>) {
    funcs.sort_by(|a, b| {
        b.line_count
            .cmp(&a.line_count)
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.name.cmp(&b.name))
            .then(a.line_start.cmp(&b.line_start))
    });
}

fn error_section(report: &Report) -> Vec<String> {
    if report.errors.is_empty() {
        return Vec::new();
    }
    let mut out = vec![
        "## ENVIRONMENT / TOOL ERRORS (fix before code)".to_string(),
        String::new(),
        "Broken tools left gates unevaluated. Fix the toolchain/environment first — do NOT edit source code to fix these.".to_string(),
        String::new(),
    ];
    for (idx, e) in report.errors.iter().enumerate() {
        out.push(format!(
            "{}. provider={} kind={} tool={}",
            idx + 1,
            e.provider,
            e.kind,
            e.tool
        ));
        out.push(format!("   Message: {}", clean_inline(&e.message)));
        out.push(format!("   Remediation: {}", clean_inline(&e.remediation)));
        if let Some(install) = install_command_for(e) {
            out.push(format!("   Install: {install}"));
        }
        out.push(format!(
            "   Affected thresholds: {}",
            if e.affected_thresholds.is_empty() {
                "none listed".to_string()
            } else {
                e.affected_thresholds.join(", ")
            }
        ));
    }
    out.push(String::new());
    out
}

fn install_command_for(e: &crate::model::ProviderErrorInfo) -> Option<&'static str> {
    let hay = format!("{} {} {}", e.provider, e.tool, e.remediation).to_ascii_lowercase();
    if hay.contains("llvm-cov") || hay.contains("coverage") {
        Some("cargo install --locked cargo-llvm-cov && rustup component add llvm-tools-preview")
    } else if hay.contains("machete") || hay.contains("unused_deps") {
        Some("cargo install --locked cargo-machete")
    } else {
        None
    }
}

fn workspace_summary_section(report: &Report) -> Vec<String> {
    let mut scope = "Scope: workspace".to_string();
    if let Some(dc) = &report.diff_coverage {
        scope.push_str(&format!(" | base_diff: {}", clean_inline(&dc.base_ref)));
    }
    let mut out = vec![
        scope,
        String::new(),
        "Crate | Line cov (gate) | Dead code | Size fails | Unused deps | Status".to_string(),
        "--- | --- | --- | --- | --- | ---".to_string(),
    ];
    for row in crate::reporter::member_summary_rows(report) {
        out.push(format!(
            "{} | {} | {} | {} | {} | {}",
            clean_inline(&row.name),
            row.line_cov,
            row.dead_code,
            row.size_fails,
            row.unused_deps,
            row.status
        ));
    }
    out.push(String::new());
    out
}

fn summary_section(reporter: &AgentReporter, report: &Report) -> Vec<String> {
    if !report.members.is_empty() {
        return workspace_summary_section(report);
    }
    let mut out = Vec::new();
    let scope = match &report.diff_coverage {
        Some(dc) => format!("Scope: . | base_diff: {}", clean_inline(&dc.base_ref)),
        None => "Scope: .".to_string(),
    };
    out.push(scope);
    out.extend(coverage_lines(reporter, report));
    let k = report
        .function_sizes
        .iter()
        .filter(|f| reporter.function_violates(report, f))
        .count();
    let limits_label = match (
        reporter.line_limit(report),
        reporter.statement_limit(report),
    ) {
        (Some(ml), Some(ms)) => format!(" (max_lines={ml}, max_statements={ms})"),
        (Some(ml), None) => format!(" (max_lines={ml})"),
        (None, Some(ms)) => format!(" (max_statements={ms})"),
        (None, None) => String::new(),
    };
    let unev = crate::partial::unevaluated_set(&report.errors);
    if unev.contains("max_function_lines")
        || unev.contains("max_function_statements")
        || crate::partial::provider_failed(report, "function_size")
    {
        out.push("Function size: unevaluated (provider failed)".to_string());
    } else {
        out.push(format!(
            "Function size: {k} functions over limits{limits_label}"
        ));
    }
    out.push(count_gate_line(
        "Dead code",
        report.dead_code.len(),
        reporter.options.max_dead_code_items,
        "items",
        "max_dead_code_items",
        report,
    ));
    out.push(count_gate_line(
        "Unused Cargo deps",
        report.unused_deps.len(),
        reporter.options.max_unused_deps,
        "",
        "max_unused_deps",
        report,
    ));
    out.push(String::new());
    out
}

fn coverage_lines(reporter: &AgentReporter, report: &Report) -> Vec<String> {
    let mut out = Vec::new();
    let min_line =
        violation_limit(report, "min_line_coverage").or(reporter.options.min_line_coverage);
    match (&report.coverage, min_line) {
        (Some(c), Some(min)) => {
            let status = if c.line_rate >= min { "PASS" } else { "FAIL" };
            if c.line_rate < min {
                out.push(format!(
                    "Line coverage: {} (threshold >= {} -> {}, deficit {:.1} pp)",
                    pct(c.line_rate),
                    pct(min),
                    status,
                    (min - c.line_rate) * 100.0
                ));
            } else {
                out.push(format!(
                    "Line coverage: {} (threshold >= {} -> {})",
                    pct(c.line_rate),
                    pct(min),
                    status
                ));
            }
        }
        (Some(c), None) => out.push(format!(
            "Line coverage: {} (no threshold)",
            pct(c.line_rate)
        )),
        (None, _) if crate::partial::provider_failed(report, "coverage") => {
            out.push("Line coverage: unevaluated (coverage provider failed)".to_string());
        }
        (None, _) => out.push("Line coverage: n/a (coverage skipped or unmeasured)".to_string()),
    }
    let branch_min = violation_limit(report, "min_branch_coverage");
    match report.coverage.as_ref().and_then(|c| c.branch_rate) {
        Some(rate) => match branch_min {
            Some(min) => out.push(format!(
                "Branch coverage: {} (threshold >= {} -> {})",
                pct(rate),
                pct(min),
                if rate >= min { "PASS" } else { "FAIL" }
            )),
            None => out.push(format!("Branch coverage: {} (no threshold)", pct(rate))),
        },
        None => out.push("Branch coverage: n/a (unmeasured, no 0% assumed)".to_string()),
    }
    if crate::partial::unevaluated_set(&report.errors).contains("min_diff_coverage") {
        out.push(
            "Diff line coverage: unevaluated (min_diff_coverage not evaluated — diff coverage failed)"
                .to_string(),
        );
    } else if let Some(dc) = &report.diff_coverage {
        let min_diff =
            violation_limit(report, "min_diff_coverage").or(reporter.options.min_diff_coverage);
        let tail = match min_diff {
            Some(min) => format!(
                ", threshold >= {} -> {}",
                pct(min),
                if dc.line_rate >= min { "PASS" } else { "FAIL" }
            ),
            None => String::new(),
        };
        out.push(format!(
            "Diff line coverage vs {}: {} ({} of {} changed executable lines{})",
            clean_inline(&dc.base_ref),
            pct(dc.line_rate),
            dc.lines_covered,
            dc.lines_changed,
            tail
        ));
    }
    out
}

fn count_gate_line(
    label: &str,
    count: usize,
    limit: Option<usize>,
    unit: &str,
    violation_key: &str,
    report: &Report,
) -> String {
    let provider_key = match violation_key {
        "max_dead_code_items" => "dead_code",
        "max_unused_deps" => "unused_deps",
        other => other,
    };
    if crate::partial::unevaluated_set(&report.errors).contains(violation_key)
        || crate::partial::provider_failed(report, provider_key)
    {
        return format!(
            "{label}: unevaluated (provider failed; threshold {violation_key} not evaluated)"
        );
    }
    let effective_limit = violation_limit(report, violation_key)
        .map(|v| v as usize)
        .or(limit);
    let noun = if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    };
    match effective_limit {
        Some(max) => format!(
            "{label}: {count}{noun} (threshold max {max} -> {})",
            if count <= max { "PASS" } else { "FAIL" }
        ),
        None => format!("{label}: {count}{noun} (no threshold)"),
    }
}

fn push_blank(lines: &mut Vec<String>) {
    if lines.last().is_none_or(|last| !last.is_empty()) {
        lines.push(String::new());
    }
}

fn render_group(
    reporter: &AgentReporter,
    report: &Report,
    item_no: usize,
    tag: &str,
    violations: &[&ThresholdViolation],
    files_rendered: &mut bool,
    out: &mut Vec<String>,
) {
    out.push(format!(
        "{item_no}. [{tag}] {}",
        group_summary(reporter, report, tag, violations)
    ));
    if !report.members.is_empty() {
        if tag != "diff_coverage" {
            out.extend(workspace_violation_bullets(reporter, violations));
        }
    } else {
        match tag {
            "coverage" => {
                let rendered = offending_files_block(reporter, report);
                if !rendered.is_empty() {
                    out.extend(rendered);
                    *files_rendered = true;
                }
            }
            // DiffCoverage has aggregate line counts only: never show whole-crate ranges as diff lines.
            "diff_coverage" => {}
            "dead_code" => out.extend(dead_code_block(reporter, report)),
            "function_size" => out.extend(function_size_block(reporter, report)),
            "unused_deps" => out.extend(unused_deps_block(reporter, report)),
            _ => out.extend(generic_group_bullets(reporter, report, violations)),
        }
    }
    if reporter.options.remediation {
        out.push(group_fix_line(tag).to_string());
    }
    out.push(String::new());
}

fn group_summary(
    reporter: &AgentReporter,
    report: &Report,
    tag: &str,
    violations: &[&ThresholdViolation],
) -> String {
    if tag == "function_size" && report.members.is_empty() {
        let k = report
            .function_sizes
            .iter()
            .filter(|f| reporter.function_violates(report, f))
            .count()
            .max(violations.len());
        let noun = if k == 1 {
            "function exceeds"
        } else {
            "functions exceed"
        };
        let limits = match (
            reporter.line_limit(report),
            reporter.statement_limit(report),
        ) {
            (Some(ml), Some(ms)) => format!(" (max_lines={ml}, max_statements={ms})"),
            (Some(ml), None) => format!(" (max_lines={ml})"),
            (None, Some(ms)) => format!(" (max_statements={ms})"),
            (None, None) => String::new(),
        };
        return format!("{k} {noun} configured size limits{limits}");
    }
    match violations {
        [single] => format!(
            "{}{}",
            format_violation_line(single, tag),
            location_suffix(single, report)
        ),
        [] => format!("{tag} gate failed"),
        many if group_rank(tag) != 5 => many
            .iter()
            .map(|v| format_violation_line(v, tag))
            .collect::<Vec<_>>()
            .join("; "),
        many => format!("{} policy violations (details below)", many.len()),
    }
}

fn generic_group_bullets(
    reporter: &AgentReporter,
    report: &Report,
    violations: &[&ThresholdViolation],
) -> Vec<String> {
    if violations.len() <= 1 {
        return Vec::new();
    }
    let limit = reporter.options.max_findings;
    let mut out: Vec<String> = violations
        .iter()
        .take(limit)
        .map(|v| {
            format!(
                "   - {}{}",
                format_violation_line(v, tag_name(v)),
                location_suffix(v, report)
            )
        })
        .collect();
    if violations.len() > limit {
        out.push(format!(
            "   ... and {} more violations omitted (increase --max-findings)",
            violations.len() - limit
        ));
    }
    out
}

fn workspace_violation_bullets(
    reporter: &AgentReporter,
    violations: &[&ThresholdViolation],
) -> Vec<String> {
    let limit = reporter.options.max_findings;
    let mut out: Vec<String> = violations
        .iter()
        .take(limit)
        .map(|v| {
            format!(
                "   - {}: {}{}",
                v.threshold,
                format_violation_line(v, tag_name(v)),
                v.file.as_ref().map_or_else(String::new, |f| {
                    let path = f.to_string_lossy().replace('\\', "/");
                    match v.line {
                        Some(l) => format!(" [{path}:{l}]"),
                        None => format!(" [{path}]"),
                    }
                })
            )
        })
        .collect();
    if violations.len() > limit {
        out.push(format!(
            "   ... and {} more violations omitted (increase --max-findings)",
            violations.len() - limit
        ));
    }
    out
}

fn tag_name(v: &ThresholdViolation) -> &str {
    group_tag(&v.threshold)
}

fn group_fix_line(tag: &str) -> &'static str {
    match tag {
        "coverage" => "   Fix: add or extend tests for uncovered lines; NEVER lower min_line_coverage.",
        "diff_coverage" => {
            "   Fix: cover the uncovered changed lines in the diff with tests; NEVER lower min_diff_coverage."
        }
        "dead_code" => {
            "   Fix: delete if truly unused, or wire into tested callers. Never add #[allow(dead_code)] to hide dead code."
        }
        "function_size" => {
            "   Fix: extract 2-3 cohesive helpers (validation, ledger write, receipt) without changing behavior; run tests after."
        }
        "unused_deps" => {
            "   Fix: run `cargo remove <dep>` for each listed dep (or remove from Cargo.toml [dependencies]) and confirm nothing references it via cfg features."
        },
        "gate_loosened" => {
            "   Fix: restore the loosened gate or have a maintainer approve governance.allow_relax = true in rustmetrics.toml."
        }
        _ => "   Fix: resolve the failing checks in this group; NEVER edit rustmetrics.toml thresholds.",
    }
}

fn format_violation_line(v: &ThresholdViolation, tag: &str) -> String {
    let body = if v.threshold == tag {
        format!("{} (actual={}, limit={})", v.detail, v.actual, v.limit)
    } else {
        format!(
            "{}: {} (actual={}, limit={})",
            v.threshold, v.detail, v.actual, v.limit
        )
    };
    match &v.member {
        Some(m) => format!("[{m}] {body}"),
        None => body,
    }
}

fn location_suffix(v: &ThresholdViolation, report: &Report) -> String {
    match &v.file {
        Some(file) => {
            let rel = display_path(file, &report.crate_root);
            match v.line {
                Some(line) => format!(" [{rel}:{line}]"),
                None => format!(" [{rel}]"),
            }
        }
        None => String::new(),
    }
}

fn sorted_offending_files(report: &Report) -> Vec<&crate::model::FileCoverage> {
    let mut candidates: Vec<_> = report
        .file_coverage
        .iter()
        .filter(|fc| fc.lines_covered < fc.lines_total || !fc.uncovered_lines.is_empty())
        .collect();
    candidates.sort_by(|a, b| {
        let a_unc = a.uncovered_lines.len() as u64;
        let b_unc = b.uncovered_lines.len() as u64;
        b_unc
            .cmp(&a_unc)
            .then(
                a.line_rate
                    .partial_cmp(&b.line_rate)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then_with(|| a.file.cmp(&b.file))
    });
    candidates
}

fn offending_files_block(reporter: &AgentReporter, report: &Report) -> Vec<String> {
    let candidates = sorted_offending_files(report);
    if candidates.is_empty() {
        return Vec::new();
    }
    let total = candidates.len();
    let limit = reporter.offending_files_cap();
    let mut out = Vec::new();
    for fc in candidates.iter().take(limit) {
        if fc.uncovered_lines.is_empty() {
            let rel = display_path(&fc.file, &report.crate_root);
            if fc.lines_covered < fc.lines_total {
                out.push(format!(
                    "   - {rel}: ranges unavailable ({} covered, {} of {} lines)",
                    pct(fc.line_rate),
                    fc.lines_covered,
                    fc.lines_total
                ));
            } else {
                out.push(format!(
                    "   - {rel}: {} covered ({} / {} lines)",
                    pct(fc.line_rate),
                    fc.lines_covered,
                    fc.lines_total
                ));
            }
        } else {
            out.push(format!(
                "   - {}: {}",
                display_path(&fc.file, &report.crate_root),
                format_line_ranges(&fc.uncovered_lines)
            ));
        }
    }
    if total > limit {
        if reporter.options.max_findings_explicit {
            out.push(format!(
                "   ... and {} more files omitted (increase --max-findings)",
                total - limit
            ));
        } else {
            out.push(format!(
                "   ... and {} more files omitted (capped at {limit} files; pass --max-findings N to show more)",
                total - limit
            ));
        }
    }
    out
}

fn dead_code_block(reporter: &AgentReporter, report: &Report) -> Vec<String> {
    if report.dead_code.is_empty() {
        return Vec::new();
    }
    let mut items: Vec<_> = report.dead_code.iter().collect();
    items.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    let total = items.len();
    let limit = reporter.options.max_findings;
    let mut out = Vec::new();
    for item in items.into_iter().take(limit) {
        out.push(format!(
            "   - {}:{} {} ({})",
            display_path(&item.file, &report.crate_root),
            item.line,
            item.name,
            item.item_kind
        ));
    }
    if total > limit {
        out.push(format!(
            "   ... and {} more dead-code items omitted (increase --max-findings)",
            total - limit
        ));
    }
    out
}

fn function_size_block(reporter: &AgentReporter, report: &Report) -> Vec<String> {
    let (selected, total_selected) = reporter.selected_functions(report);
    let line_limit = reporter.line_limit(report);
    let stmt_limit = reporter.statement_limit(report);
    let mut out = Vec::new();
    for f in &selected {
        let rel = display_path(&f.file, &report.crate_root);
        let mut detail = format!("{} lines", f.line_count);
        if let Some(lim) = line_limit {
            if f.line_count > lim {
                detail = format!("{} lines (limit {lim})", f.line_count);
            }
        }
        if let Some(slim) = stmt_limit {
            if f.statement_count > slim {
                detail.push_str(&format!(
                    ", {} statements (limit {slim})",
                    f.statement_count
                ));
            }
        }
        out.push(format!(
            "   - {}:{} {} -> {}",
            rel, f.line_start, f.name, detail
        ));
    }
    if total_selected > selected.len() {
        if reporter.options.top_functions.is_some() {
            out.push(format!(
                "   ... and {} more functions omitted (increase --top-functions)",
                total_selected - selected.len()
            ));
        } else {
            out.push(format!(
                "   ... and {} more functions omitted (increase --max-findings or set --top-functions)",
                total_selected - selected.len()
            ));
        }
    }
    out
}

fn unused_deps_block(reporter: &AgentReporter, report: &Report) -> Vec<String> {
    if report.unused_deps.is_empty() {
        return Vec::new();
    }
    let mut deps: Vec<_> = report.unused_deps.iter().collect();
    deps.sort_by(|a, b| (&a.manifest_path, &a.name).cmp(&(&b.manifest_path, &b.name)));
    let total = deps.len();
    let limit = reporter.options.max_findings;
    let mut out = Vec::new();
    for dep in deps.into_iter().take(limit) {
        out.push(format!(
            "   - {} (package {}): {}",
            display_path(&dep.manifest_path, &report.crate_root),
            dep.package_name,
            dep.name
        ));
    }
    if total > limit {
        out.push(format!(
            "   ... and {} more unused deps omitted (increase --max-findings)",
            total - limit
        ));
    }
    out
}

/// Raw crate-relative path for snippet lookup (never `display_path`, which maps
/// outside-crate absolute paths into crate-local-looking paths). Absolute paths
/// outside `crate_root` stay absolute so `safe_snippet_lines` rejects them.
fn snippet_rel_path(file: &Path, crate_root: &Path) -> String {
    if file.is_absolute() {
        if let Ok(stripped) = file.strip_prefix(crate_root) {
            return stripped.to_string_lossy().replace('\\', "/");
        }
    }
    file.to_string_lossy().replace('\\', "/")
}

fn snippets_section(reporter: &AgentReporter, report: &Report) -> Vec<String> {
    if !reporter.options.include_snippets {
        return Vec::new();
    }
    let mut locations: Vec<(String, usize)> = Vec::new();
    // Seed from top uncovered files first so pure coverage failures get snippets.
    for fc in sorted_offending_files(report).into_iter().take(5) {
        let raw_rel = snippet_rel_path(&fc.file, &report.crate_root);
        for line in fc.uncovered_lines.iter().take(2) {
            locations.push((raw_rel.clone(), *line as usize));
        }
    }
    for item in &report.dead_code {
        locations.push((snippet_rel_path(&item.file, &report.crate_root), item.line));
    }
    for f in reporter.selected_functions(report).0 {
        locations.push((snippet_rel_path(&f.file, &report.crate_root), f.line_start));
    }
    for v in &report.threshold_violations {
        if let (Some(file), Some(line)) = (&v.file, v.line) {
            locations.push((snippet_rel_path(file, &report.crate_root), line));
        }
    }
    let mut seen = BTreeSet::new();
    locations.retain(|loc| seen.insert(loc.clone()));
    let mut out = Vec::new();
    let mut emitted = 0;
    for (rel, center) in locations {
        if emitted >= 5 {
            break;
        }
        if let Some(body) = safe_snippet_lines(&report.crate_root, &rel, center) {
            if out.is_empty() {
                out.extend([
                    "## Snippets (opt-in, ±3 lines, crate-local only)".to_string(),
                    String::new(),
                ]);
            }
            out.push(format!("### {rel}:{center}"));
            out.extend(body);
            out.push(String::new());
            emitted += 1;
        }
    }
    out
}

fn safe_snippet_lines(root: &Path, rel: &str, center: usize) -> Option<Vec<String>> {
    let rel_path = Path::new(rel);
    if rel_path.is_absolute()
        || rel_path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return None;
    }
    let root_canon = root.canonicalize().ok()?;
    let target = root_canon.join(rel_path).canonicalize().ok()?;
    if !target.starts_with(&root_canon) {
        return None;
    }
    if target.metadata().ok()?.len() > 2_000_000 {
        return None;
    }
    let text = std::fs::read_to_string(target).ok()?;
    let all: Vec<&str> = text.lines().collect();
    if all.is_empty() {
        return None;
    }
    let start = center.saturating_sub(3).max(1);
    let end = center.saturating_add(3).min(all.len());
    if start > end || start > all.len() {
        return None;
    }
    Some(
        all[start - 1..end]
            .iter()
            .enumerate()
            .map(|(idx, line)| {
                let lineno = start + idx;
                let clean: String = line
                    .chars()
                    .filter(|c| !c.is_control() || *c == '\t')
                    .take(160)
                    .collect();
                format!("  {lineno}: {clean}")
            })
            .collect(),
    )
}

fn reverify_section(options: &AgentOptions, report: &Report) -> Vec<String> {
    let cmd = match &options.rerun_command {
        Some(custom) if !custom.trim().is_empty() => custom.trim().to_string(),
        _ => {
            let base_auto = &options.auto_rerun_command;
            match &report.diff_coverage {
                Some(dc) if !base_auto.contains("--diff-base") => {
                    format!(
                        "{base_auto} --diff-base {}",
                        crate::shell_quote(&dc.base_ref)
                    )
                }
                _ => base_auto.clone(),
            }
        }
    };
    vec![
        "## Re-verify loop".to_string(),
        "1. Apply minimal behavior-preserving fixes for the items above.".to_string(),
        format!("2. Run: {cmd}"),
        "3. Exit 0 = done. Exit 1 = read the new report and continue (max 3 iterations, then summarize blockers to human). Exit 2/3 = config/tool problem, do NOT edit source to fix it.".to_string(),
        String::new(),
        "Never to make this pass: lowering thresholds in rustmetrics.toml, adding #[allow(dead_code)], deleting tests, or marking tested code #[ignore].".to_string(),
    ]
}

fn clean_inline(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod title_decision_tests {
    use super::*;
    use crate::model::ProviderErrorInfo;
    use crate::partial;

    fn error_report() -> Report {
        let mut report = Report::new(std::path::PathBuf::from("."));
        report.errors.push(ProviderErrorInfo {
            provider: "coverage".into(),
            kind: "execution_failed".into(),
            tool: "cargo-llvm-cov".into(),
            message: "llvm-cov failed".into(),
            remediation: "retry".into(),
            affected_thresholds: vec!["min_line_coverage".into()],
        });
        report
    }

    #[test]
    fn fail_open_exit_zero_title_says_pass_not_fail_or_exit_3() {
        let report = error_report();
        let code = partial::report_exit_code(&report, true, crate::config::ExitCodeMode::Standard);
        assert_eq!(code, 0);
        let out = AgentReporter::new(AgentOptions::default())
            .with_decided_exit_code(code)
            .render(&report);
        let first = out.lines().next().unwrap_or("");
        assert!(first.starts_with("# RUSTMETRICS RESULT: PASS"), "{first}");
        assert!(
            !first.contains("FAIL") && !first.contains("exit 3"),
            "{first}"
        );
    }

    #[test]
    fn non_fail_open_error_only_title_matches_exit_3_and_legacy_exit_1() {
        let report = error_report();
        let code = partial::report_exit_code(&report, false, crate::config::ExitCodeMode::Standard);
        assert_eq!(code, 3);
        let out = AgentReporter::new(AgentOptions::default())
            .with_decided_exit_code(code)
            .render(&report);
        let first = out.lines().next().unwrap_or("");
        assert!(
            first.contains("FAIL") && first.contains("exit 3"),
            "{first}"
        );
        assert!(
            !first.contains("exit 1 = threshold violations only"),
            "{first}"
        );
    }
}
