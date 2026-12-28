use crate::cli::Args;
use crate::config::{Config, ExitCodeMode};
use crate::errors::{ExitError, DIFF_REMEDIATION};
use crate::model::{Report, ThresholdViolation};
use crate::partial;
use crate::providers::{
    coverage::CoverageProvider, dead_code::DeadCodeProvider, function_size::FunctionSizeProvider,
    unused_deps::UnusedDepsProvider, MetricError, MetricProvider, ProviderOutput,
};
use anyhow::Result;
use std::collections::BTreeSet;
use std::sync::Arc;

pub struct Runner {
    pub providers: Vec<Arc<dyn MetricProvider>>,
    config: Config,
    crate_root: std::path::PathBuf,
    format: String,
    diff_base_override: Option<String>,
    exit_mode: ExitCodeMode,
    file_filter: Option<String>,
}

impl Runner {
    pub fn new(config: Config, args: Args) -> Self {
        let exit_mode = args.exit_code_mode.unwrap_or(config.exit_codes.mode);
        let mut config = config;
        if args.partial_on_error {
            config.runner.partial_on_error = true;
        }
        let mut providers: Vec<Arc<dyn MetricProvider>> = Vec::new();
        let is_agent = matches!(
            args.format.trim().to_ascii_lowercase().as_str(),
            "agent" | "llm"
        );
        let uncovered_lines =
            args.uncovered_lines || config.providers.coverage.uncovered_lines || is_agent;
        let per_file = args.per_file_coverage
            || config.providers.coverage.per_file
            || uncovered_lines
            || is_agent;

        if config.providers.coverage.enabled && !args.no_coverage {
            providers.push(Arc::new(
                CoverageProvider::with_branch(
                    config.providers.coverage.command.clone(),
                    config.providers.coverage.branch,
                )
                .with_per_file(per_file, uncovered_lines),
            ));
        }

        if config.providers.dead_code.enabled && !args.no_dead_code {
            providers.push(Arc::new(DeadCodeProvider::new(
                config.providers.dead_code.rustflags.clone(),
            )));
        }

        if config.providers.function_size.enabled && !args.no_function_size {
            providers.push(Arc::new(FunctionSizeProvider::new()));
        }

        if (config.providers.unused_deps.enabled || args.unused_deps) && !args.no_unused_deps {
            providers.push(Arc::new(UnusedDepsProvider::new(
                config.providers.unused_deps.command.clone(),
            )));
        }

        Self {
            providers,
            config,
            crate_root: args.crate_root,
            format: args.format,
            diff_base_override: args.diff_base,
            exit_mode,
            file_filter: args.file_filter,
        }
    }

    pub fn format(&self) -> &str {
        &self.format
    }

    pub fn run(&self) -> Result<Report> {
        let mut report = Report::new(self.crate_root.clone());
        let mut unevaluated = BTreeSet::new();

        for provider in &self.providers {
            match provider.collect(&self.crate_root) {
                Ok(output) => absorb_output(&mut report, output),
                Err(e) if !self.config.runner.partial_on_error => {
                    return Err(self.fail_fast_error(provider.name(), &e).into());
                }
                Err(e) => {
                    let info = partial::from_metric_error(provider.name(), &e, &self.config);
                    unevaluated.extend(info.affected_thresholds.iter().cloned());
                    report.errors.push(info);
                }
            }
        }

        report
            .function_sizes
            .sort_by(|a, b| a.file.cmp(&b.file).then(a.line_start.cmp(&b.line_start)));
        report
            .dead_code
            .sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));

        report.unused_deps.sort_by(|a, b| {
            a.manifest_path
                .cmp(&b.manifest_path)
                .then(a.name.cmp(&b.name))
        });
        self.apply_file_filter(&mut report);
        self.attach_diff_coverage(&mut report, &mut unevaluated)?;
        apply_thresholds(&mut report, &self.config, &unevaluated);

        Ok(report)
    }

    /// Display-only filter on `file_coverage`; aggregate `coverage` and gates are untouched.
    fn apply_file_filter(&self, report: &mut Report) {
        if let Some(pattern) = &self.file_filter {
            report.file_coverage.retain(|fc| {
                let rel = fc.file.to_string_lossy().replace('\\', "/");
                glob_match(pattern, &rel)
            });
        }
        report.file_coverage.sort_by(|a, b| a.file.cmp(&b.file));
    }

    fn fail_fast_error(&self, provider_name: &str, e: &MetricError) -> ExitError {
        let key = partial::canonical_provider_name(provider_name);
        ExitError::tool(
            format!("provider {provider_name} failed: {}", e.summary()),
            &e.remediation(key),
        )
        .with_mode(self.exit_mode)
    }

    fn attach_diff_coverage(
        &self,
        report: &mut Report,
        unevaluated: &mut BTreeSet<String>,
    ) -> Result<()> {
        let want_diff = self.diff_base_override.is_some()
            || self.config.diff_base.is_some()
            || self.config.thresholds.min_diff_coverage.is_some();
        if want_diff {
            let configured = self
                .diff_base_override
                .as_deref()
                .or(self.config.diff_base.as_deref());
            let base = crate::diff::resolve_base_ref(&self.crate_root, configured);
            let cov_cmd = &self.config.providers.coverage.command;
            match crate::diff::collect(&self.crate_root, &base, cov_cmd) {
                Ok(dc) => report.diff_coverage = Some(dc),
                Err(e) if !self.config.runner.partial_on_error => {
                    return Err(ExitError::tool(format!("{e:#}"), DIFF_REMEDIATION)
                        .with_mode(self.exit_mode)
                        .into());
                }
                Err(e) => {
                    let info = partial::from_diff_error(&format!("{e:#}"), &self.config);
                    unevaluated.extend(info.affected_thresholds.iter().cloned());
                    report.errors.push(info);
                }
            }
        }
        Ok(())
    }
}

fn absorb_output(report: &mut Report, output: ProviderOutput) {
    match output {
        ProviderOutput::Coverage(summary) => report.coverage = Some(summary),
        ProviderOutput::CoverageWithFiles(summary, files) => {
            report.coverage = Some(summary);
            report.file_coverage = files;
        }
        ProviderOutput::DeadCode(items) => report.dead_code.extend(items),
        ProviderOutput::FunctionSizes(metrics) => report.function_sizes.extend(metrics),
        ProviderOutput::UnusedDeps(items) => report.unused_deps.extend(items),
    }
}

fn apply_thresholds(report: &mut Report, config: &Config, unevaluated: &BTreeSet<String>) {
    let thresholds = partial::thresholds_excluding(config, unevaluated);
    let t = &thresholds;
    let mut violations = Vec::new();
    collect_coverage_violations(report.coverage.as_ref(), t, &mut violations);
    collect_function_violations(&report.function_sizes, t, &mut violations);
    collect_dead_code_violation(
        report.dead_code.len(),
        t.max_dead_code_items,
        &mut violations,
    );
    collect_diff_violation(
        report.diff_coverage.as_ref(),
        t.min_diff_coverage,
        &mut violations,
    );
    collect_unused_deps_violation(report.unused_deps.len(), t.max_unused_deps, &mut violations);
    report.threshold_violations.extend(violations);
}

fn push_violation(
    out: &mut Vec<ThresholdViolation>,
    threshold: &str,
    actual: f64,
    limit: f64,
    detail: String,
    loc: Option<(std::path::PathBuf, usize)>,
) {
    let (file, line) = match loc {
        Some((f, l)) => (Some(f), Some(l)),
        None => (None, None),
    };
    out.push(ThresholdViolation {
        threshold: threshold.to_string(),
        actual,
        limit,
        detail,
        file,
        line,
    });
}

fn collect_min_rate(
    out: &mut Vec<ThresholdViolation>,
    key: &str,
    rate: Option<f64>,
    min: Option<f64>,
    label: &str,
) {
    let Some(min) = min else {
        return;
    };
    match rate {
        Some(rate) if rate < min => {
            push_violation(
                out,
                key,
                rate,
                min,
                format!("{label} {}% is below {}%", rate * 100.0, min * 100.0),
                None,
            );
        }
        Some(_) => {}
        None => {
            push_violation(
                out,
                key,
                0.0,
                min,
                format!(
                    "{label} metric is unavailable in the coverage report (gate requires >= {}%); failing closed instead of passing an unmeasured gate (unset {key} in rustmetrics.toml to opt out)",
                    min * 100.0
                ),
                None,
            );
        }
    }
}

fn collect_coverage_violations(
    coverage: Option<&crate::model::CoverageSummary>,
    t: &crate::config::Thresholds,
    out: &mut Vec<ThresholdViolation>,
) {
    let Some(coverage) = coverage else {
        return;
    };
    collect_min_rate(
        out,
        "min_line_coverage",
        Some(coverage.line_rate),
        t.min_line_coverage,
        "line coverage",
    );
    collect_min_rate(
        out,
        "min_branch_coverage",
        coverage.branch_rate,
        t.min_branch_coverage,
        "branch coverage",
    );
    collect_min_rate(
        out,
        "min_function_coverage",
        coverage.function_rate,
        t.min_function_coverage,
        "function coverage",
    );
}

fn collect_function_violations(
    functions: &[crate::model::FunctionMetric],
    t: &crate::config::Thresholds,
    out: &mut Vec<ThresholdViolation>,
) {
    for func in functions {
        let loc = || Some((func.file.clone(), func.line_start));
        if let Some(max) = t.max_function_lines {
            if func.line_count > max {
                let detail = format!("{} has {} lines", func.name, func.line_count);
                push_violation(
                    out,
                    "max_function_lines",
                    func.line_count as f64,
                    max as f64,
                    detail,
                    loc(),
                );
            }
        }
        if let Some(max) = t.max_function_statements {
            if func.statement_count > max {
                let detail = format!("{} has {} statements", func.name, func.statement_count);
                push_violation(
                    out,
                    "max_function_statements",
                    func.statement_count as f64,
                    max as f64,
                    detail,
                    loc(),
                );
            }
        }
    }
}

/// Glob matcher over `/`-separated relative paths (`**` crosses directories).
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pat_segs: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    let text_segs: Vec<&str> = text.split('/').filter(|s| !s.is_empty()).collect();
    let cols = text_segs.len() + 1;
    let mut dp = vec![vec![false; cols]; pat_segs.len() + 1];
    dp[0][0] = true;
    for i in 1..=pat_segs.len() {
        if pat_segs[i - 1] == "**" {
            dp[i][0] = dp[i - 1][0];
        }
        for j in 1..cols {
            dp[i][j] = if pat_segs[i - 1] == "**" {
                dp[i - 1][j] || dp[i][j - 1]
            } else {
                dp[i - 1][j - 1] && segment_glob_match(pat_segs[i - 1], text_segs[j - 1])
            };
        }
    }
    dp[pat_segs.len()][text_segs.len()]
}

fn segment_glob_match(pattern: &str, text: &str) -> bool {
    let pat: Vec<char> = pattern.chars().collect();
    let txt: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let (mut star, mut star_txt) = (None, 0);
    while t < txt.len() {
        if p < pat.len() && (pat[p] == '?' || pat[p] == txt[t]) {
            p += 1;
            t += 1;
        } else if p < pat.len() && pat[p] == '*' {
            star = Some(p);
            star_txt = t;
            p += 1;
        } else if let Some(s) = star {
            star_txt += 1;
            t = star_txt;
            p = s + 1;
        } else {
            return false;
        }
    }
    while p < pat.len() && pat[p] == '*' {
        p += 1;
    }
    p == pat.len()
}

fn collect_dead_code_violation(
    count: usize,
    max: Option<usize>,
    out: &mut Vec<ThresholdViolation>,
) {
    if let Some(max) = max {
        if count > max {
            push_violation(
                out,
                "max_dead_code_items",
                count as f64,
                max as f64,
                format!("{count} dead-code items found"),
                None,
            );
        }
    }
}

fn collect_diff_violation(
    dc: Option<&crate::model::DiffCoverage>,
    min: Option<f64>,
    out: &mut Vec<ThresholdViolation>,
) {
    let Some(min) = min else {
        return;
    };
    match dc {
        Some(dc) if dc.line_rate < min => {
            push_violation(
                out,
                "min_diff_coverage",
                dc.line_rate,
                min,
                format!(
                    "diff line coverage {}% ({} of {} changed lines) is below {}%",
                    dc.line_rate * 100.0,
                    dc.lines_covered,
                    dc.lines_changed,
                    min * 100.0
                ),
                None,
            );
        }
        Some(_) => {}
        None => {
            push_violation(
                out,
                "min_diff_coverage",
                0.0,
                min,
                format!(
                    "diff coverage metric is unavailable (gate requires >= {}%); failing closed instead of passing an unmeasured gate (unset min_diff_coverage in rustmetrics.toml to opt out)",
                    min * 100.0
                ),
                None,
            );
        }
    }
}

fn collect_unused_deps_violation(
    count: usize,
    max: Option<usize>,
    out: &mut Vec<ThresholdViolation>,
) {
    if let Some(max) = max {
        if count > max {
            push_violation(
                out,
                "max_unused_deps",
                count as f64,
                max as f64,
                format!("{count} unused dependencies found"),
                None,
            );
        }
    }
}

#[cfg(test)]
mod threshold_tests {
    use super::*;

    #[test]
    fn missing_rate_with_configured_min_fails_closed() {
        let mut out = Vec::new();
        collect_min_rate(
            &mut out,
            "min_branch_coverage",
            None,
            Some(0.7),
            "branch coverage",
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].threshold, "min_branch_coverage");
        assert_eq!(out[0].actual, 0.0);
        assert!((out[0].limit - 0.7).abs() < f64::EPSILON);
        assert!(out[0].detail.contains("unavailable"));
    }

    #[test]
    fn missing_rate_without_min_is_ignored() {
        let mut out = Vec::new();
        collect_min_rate(
            &mut out,
            "min_branch_coverage",
            None,
            None,
            "branch coverage",
        );
        assert!(out.is_empty());
    }

    #[test]
    fn measured_rate_above_and_below_min_behave() {
        let mut out = Vec::new();
        collect_min_rate(
            &mut out,
            "min_branch_coverage",
            Some(0.85),
            Some(0.7),
            "branch coverage",
        );
        assert!(out.is_empty());
        collect_min_rate(
            &mut out,
            "min_branch_coverage",
            Some(0.65),
            Some(0.7),
            "branch coverage",
        );
        assert_eq!(out.len(), 1);
        assert!(out[0].detail.contains("below"));
    }

    #[test]
    fn missing_diff_coverage_with_min_fails_closed() {
        let mut out = Vec::new();
        collect_diff_violation(None, Some(0.8), &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].threshold, "min_diff_coverage");
        assert!(out[0].detail.contains("unavailable"));
        collect_diff_violation(None, None, &mut out);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn function_violations_carry_structured_file_and_line() {
        use crate::model::FunctionMetric;
        use std::path::PathBuf;
        let mut out = Vec::new();
        let funcs = vec![FunctionMetric {
            file: PathBuf::from("src/service.rs"),
            name: "process_refund".into(),
            line_start: 42,
            line_end: 184,
            line_count: 143,
            statement_count: 90,
        }];
        let t = crate::config::Thresholds {
            max_function_lines: Some(100),
            max_function_statements: Some(50),
            ..Default::default()
        };
        collect_function_violations(&funcs, &t, &mut out);
        assert_eq!(out.len(), 2);
        for v in &out {
            assert_eq!(
                v.file.as_deref(),
                Some(std::path::Path::new("src/service.rs"))
            );
            assert_eq!(v.line, Some(42));
        }
    }

    #[test]
    fn measured_diff_coverage_branches() {
        use crate::model::DiffCoverage;
        let mut out = Vec::new();
        let good = DiffCoverage {
            base_ref: "origin/main".into(),
            lines_changed: 10,
            lines_covered: 9,
            line_rate: 0.9,
        };
        let bad = DiffCoverage {
            line_rate: 0.5,
            ..good.clone()
        };
        collect_diff_violation(Some(&good), Some(0.8), &mut out);
        assert!(out.is_empty());
        collect_diff_violation(Some(&bad), Some(0.8), &mut out);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn glob_match_supports_recursive_and_segment_wildcards() {
        assert!(glob_match("src/**", "src/api/pay.rs"));
        assert!(glob_match("src/**", "src/lib.rs"));
        assert!(glob_match("src/**/*.rs", "src/api/pay.rs"));
        assert!(!glob_match("*.rs", "src/lib.rs"));
        assert!(glob_match("src/*.rs", "src/lib.rs"));
        assert!(!glob_match("src/*.rs", "src/api/pay.rs"));
        assert!(glob_match("src/**/pay.rs", "src/api/pay.rs"));
        assert!(glob_match("src/**/*.rs", "src/lib.rs"));
        assert!(!glob_match("tests/**", "src/lib.rs"));
    }

    #[test]
    fn file_filter_never_changes_aggregate_coverage_or_gate() {
        use crate::model::{CoverageSummary, FileCoverage};
        use clap::Parser;
        let mut config = Config::default();
        config.thresholds.min_line_coverage = Some(0.80);
        let mut args = Args::parse_from(["rustmetrics"]);
        args.format = "json".to_string();
        args.file_filter = Some("src/core/**".to_string());
        args.per_file_coverage = true;
        let runner = Runner::new(config, args);
        let mut report = Report::new(std::path::PathBuf::from("."));
        report.coverage = Some(CoverageSummary {
            line_rate: 0.70,
            branch_rate: None,
            function_rate: None,
            lines_covered: 70,
            lines_total: 100,
        });
        report.file_coverage = vec![
            FileCoverage {
                file: std::path::PathBuf::from("src/other/bad.rs"),
                lines_covered: 0,
                lines_total: 50,
                line_rate: 0.0,
                uncovered_lines: vec![1, 2],
            },
            FileCoverage {
                file: std::path::PathBuf::from("src/core/good.rs"),
                lines_covered: 40,
                lines_total: 50,
                line_rate: 0.8,
                uncovered_lines: vec![3],
            },
        ];
        runner.apply_file_filter(&mut report);
        assert_eq!(report.file_coverage.len(), 1);
        assert_eq!(
            report.file_coverage[0].file,
            std::path::PathBuf::from("src/core/good.rs")
        );
        assert_eq!(report.coverage.as_ref().unwrap().line_rate, 0.70);
    }
}
