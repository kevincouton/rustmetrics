use crate::model::{display_path, format_line_ranges, FunctionMetric, Report, ThresholdViolation};
use crate::reporter::Reporter;
use std::path::{Component, Path};

pub const DEFAULT_AGENT_MAX_FINDINGS: usize = 25;
pub const DEFAULT_TOP_OFFENDING_FILES: usize = 15;

/// Budget/shaping options for the token-budgeted `agent` report.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentOptions {
    pub max_findings: usize,
    pub top_functions: Option<usize>,
    pub remediation: bool,
    /// Explicit `--rerun-command "<cmd>"` override (used when non-empty).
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
}

impl AgentReporter {
    pub fn new(options: AgentOptions) -> Self {
        Self { options }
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
        let max_items = self.options.max_findings;
        let func_cap = self
            .options
            .top_functions
            .unwrap_or(max_items)
            .min(max_items);
        let total = ordered.len();
        ordered.truncate(func_cap);
        (ordered, total)
    }

    fn render_report(&self, report: &Report) -> String {
        let failed = !report.threshold_violations.is_empty();
        let mut lines = Vec::new();
        lines.push(result_title(failed, report.errors.is_empty()));
        lines.push(String::new());
        lines.extend(error_section(report));
        lines.extend(summary_section(self, report));

        let groups = self.build_groups(report);
        let mut files_rendered = false;
        if groups.is_empty() {
            lines.push("All configured thresholds passed.".to_string());
        } else {
            lines.push(format!(
                "## Violations to fix ({} groups; fix code/tests, NEVER edit rustmetrics.toml thresholds)",
                groups.len()
            ));
            lines.push(String::new());
            let mut item_no = 1;
            for (tag, violations) in &groups {
                render_group(
                    self,
                    report,
                    &mut item_no,
                    tag,
                    violations,
                    &mut files_rendered,
                    &mut lines,
                );
            }
        }

        if !files_rendered {
            let uncovered_block = offending_files_block(self, report);
            if !uncovered_block.is_empty() {
                push_blank(&mut lines);
                lines.push("## Top uncovered files (compact line ranges)".to_string());
                lines.push(String::new());
                lines.extend(uncovered_block);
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
        // Synthesize groups from report arrays when fixtures/limits exceed without explicit entries.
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

fn result_title(has_violations: bool, no_errors: bool) -> String {
    if has_violations {
        "# RUSTMETRICS RESULT: FAIL (exit 1 = threshold violations only)".to_string()
    } else if !no_errors {
        "# RUSTMETRICS RESULT: FAIL (tool/provider errors — fix environment first)".to_string()
    } else {
        "# RUSTMETRICS RESULT: PASS (exit 0 = all gates passed)".to_string()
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

fn summary_section(reporter: &AgentReporter, report: &Report) -> Vec<String> {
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
    out.push(format!(
        "Function size: {k} functions over limits{limits_label}"
    ));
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
    if let Some(dc) = &report.diff_coverage {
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
    item_no: &mut usize,
    tag: &str,
    violations: &[&ThresholdViolation],
    files_rendered: &mut bool,
    out: &mut Vec<String>,
) {
    if violations.is_empty() {
        let summary = match tag {
            "function_size" => {
                let k = report
                    .function_sizes
                    .iter()
                    .filter(|f| reporter.function_violates(report, f))
                    .count();
                format!("{k} functions exceed configured size limits")
            }
            _ => format!("{tag} gate failed"),
        };
        out.push(format!("{item_no}. [{tag}] {summary}"));
        *item_no += 1;
    } else {
        for v in violations {
            out.push(format!(
                "{}. [{tag}] {}{}",
                *item_no,
                format_violation_line(v, tag),
                location_suffix(v, report)
            ));
            *item_no += 1;
        }
    }
    match tag {
        "coverage" | "diff_coverage" if !*files_rendered => {
            let rendered = offending_files_block(reporter, report);
            if !rendered.is_empty() {
                *files_rendered = true;
                out.extend(rendered);
            } else if tag == "coverage" && reporter.options.remediation {
                out.push("   Fix: add or extend tests for uncovered lines; NEVER lower min_line_coverage.".to_string());
            }
        }
        "dead_code" => out.extend(dead_code_block(reporter, report)),
        "function_size" => out.extend(function_size_block(reporter, report)),
        "unused_deps" => out.extend(unused_deps_block(reporter, report)),
        _ => {}
    }
    out.push(String::new());
}

fn format_violation_line(v: &ThresholdViolation, tag: &str) -> String {
    if v.threshold == tag {
        format!("{} (actual={}, limit={})", v.detail, v.actual, v.limit)
    } else {
        format!(
            "{}: {} (actual={}, limit={})",
            v.threshold, v.detail, v.actual, v.limit
        )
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

fn offending_files_block(reporter: &AgentReporter, report: &Report) -> Vec<String> {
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
    if candidates.is_empty() {
        return Vec::new();
    }
    let total = candidates.len();
    let limit = reporter
        .options
        .top_offending_files
        .min(reporter.options.max_findings);
    let mut out = Vec::new();
    for fc in candidates.iter().take(limit) {
        if fc.uncovered_lines.is_empty() {
            out.push(format!(
                "   - {}: {} covered ({}/{} lines)",
                display_path(&fc.file, &report.crate_root),
                pct(fc.line_rate),
                fc.lines_covered,
                fc.lines_total
            ));
        } else {
            out.push(format!(
                "   - {}: {}",
                display_path(&fc.file, &report.crate_root),
                format_line_ranges(&fc.uncovered_lines)
            ));
        }
    }
    if total > limit {
        out.push(format!(
            "   ... and {} more files omitted (increase --max-findings)",
            total - limit
        ));
    }
    if reporter.options.remediation {
        out.push(
            "   Fix: cover the uncovered lines above with tests; NEVER lower coverage thresholds."
                .to_string(),
        );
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
    if reporter.options.remediation {
        out.push("   Fix: delete if truly unused, or wire into tested callers. Never add #[allow(dead_code)] to hide dead code.".to_string());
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
        out.push(format!(
            "   ... and {} more functions omitted (increase --max-findings or --top-functions)",
            total_selected - selected.len()
        ));
    }
    if !selected.is_empty() && reporter.options.remediation {
        out.push("   Fix: extract 2-3 cohesive helpers (validation, ledger write, receipt) without changing behavior; run tests after.".to_string());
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
    if reporter.options.remediation {
        out.push("   Fix: run `cargo remove <dep>` for each listed dep (or remove from Cargo.toml [dependencies]) and confirm nothing references it via cfg features.".to_string());
    }
    out
}

fn snippets_section(reporter: &AgentReporter, report: &Report) -> Vec<String> {
    if !reporter.options.include_snippets {
        return Vec::new();
    }
    let mut locations: Vec<(String, usize)> = Vec::new();
    for item in &report.dead_code {
        locations.push((display_path(&item.file, &report.crate_root), item.line));
    }
    for f in reporter.selected_functions(report).0 {
        locations.push((display_path(&f.file, &report.crate_root), f.line_start));
    }
    for v in &report.threshold_violations {
        if let (Some(file), Some(line)) = (&v.file, v.line) {
            locations.push((display_path(file, &report.crate_root), line));
        }
    }
    locations.sort();
    locations.dedup();
    let mut out = Vec::new();
    for (rel, center) in locations.into_iter().take(5) {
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
                    format!("{base_auto} --diff-base {}", dc.base_ref)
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
