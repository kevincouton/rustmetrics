use crate::cli::Args;
use crate::config::{Config, ExitCodeMode};
use crate::diff::DiffOptions;
use crate::errors::{remediation_for_provider, ExitError, DIFF_REMEDIATION, TIMEOUT_REMEDIATION};
use crate::model::{Report, ThresholdViolation};
use crate::providers::exec::CargoOptions;
use crate::providers::{
    coverage::CoverageProvider, dead_code::DeadCodeProvider, function_size::FunctionSizeProvider,
    unused_deps::UnusedDepsProvider, MetricError, MetricProvider, ProviderOutput,
};
use anyhow::Result;
use std::sync::Arc;

pub struct Runner {
    pub providers: Vec<Arc<dyn MetricProvider>>,
    config: Config,
    crate_root: std::path::PathBuf,
    format: String,
    diff_base_override: Option<String>,
    exit_mode: ExitCodeMode,
    diff_options: DiffOptions,
}

impl Runner {
    pub fn new(config: Config, args: Args) -> Self {
        let exit_mode = args.exit_code_mode.unwrap_or(config.exit_codes.mode);
        let cargo = CargoOptions::from_config_and_cli(&config.cargo, args.offline, args.frozen);
        let timeout_for = |configured: u64| args.timeout.unwrap_or(configured);
        let mut providers: Vec<Arc<dyn MetricProvider>> = Vec::new();

        let cov = &config.providers.coverage;
        if cov.enabled && !args.no_coverage {
            providers.push(Arc::new(
                CoverageProvider::with_branch(cov.command.clone(), cov.branch)
                    .with_command_argv(cov.command_argv.clone())
                    .with_extra_args(cov.extra_args.clone())
                    .with_timeout_secs(timeout_for(cov.timeout_secs))
                    .with_cargo_options(cargo.clone()),
            ));
        }

        let dc = &config.providers.dead_code;
        if dc.enabled && !args.no_dead_code {
            providers.push(Arc::new(
                DeadCodeProvider::new(dc.rustflags.clone())
                    .with_command_argv(dc.command_argv.clone())
                    .with_extra_args(dc.extra_args.clone())
                    .with_timeout_secs(timeout_for(dc.timeout_secs))
                    .with_cargo_options(cargo.clone()),
            ));
        }

        if config.providers.function_size.enabled && !args.no_function_size {
            providers.push(Arc::new(FunctionSizeProvider::new()));
        }

        let ud = &config.providers.unused_deps;
        if (ud.enabled || args.unused_deps) && !args.no_unused_deps {
            providers.push(Arc::new(
                UnusedDepsProvider::new(ud.command.clone())
                    .with_command_argv(ud.command_argv.clone())
                    .with_extra_args(ud.extra_args.clone())
                    .with_timeout_secs(timeout_for(ud.timeout_secs))
                    .with_cargo_options(cargo.clone()),
            ));
        }

        let diff_options = DiffOptions {
            coverage_command: cov.command.clone(),
            command_argv: cov.command_argv.clone(),
            extra_args: cov.extra_args.clone(),
            timeout_secs: timeout_for(cov.timeout_secs),
            cargo,
        };
        Self {
            providers,
            config,
            crate_root: args.crate_root,
            format: args.format,
            diff_base_override: args.diff_base,
            exit_mode,
            diff_options,
        }
    }

    pub fn format(&self) -> &str {
        &self.format
    }

    pub fn run(&self) -> Result<Report> {
        let mut report = Report::new(self.crate_root.clone());

        for provider in &self.providers {
            match provider.collect(&self.crate_root) {
                Ok(ProviderOutput::Coverage(summary)) => report.coverage = Some(summary),
                Ok(ProviderOutput::DeadCode(items)) => report.dead_code.extend(items),
                Ok(ProviderOutput::FunctionSizes(metrics)) => report.function_sizes.extend(metrics),
                Ok(ProviderOutput::UnusedDeps(items)) => report.unused_deps.extend(items),
                Err(e) => {
                    return Err(metric_error_exit(&e, provider.name(), self.exit_mode).into());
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
        self.attach_diff_coverage(&mut report)?;
        apply_thresholds(&mut report, &self.config);

        Ok(report)
    }

    fn attach_diff_coverage(&self, report: &mut Report) -> anyhow::Result<()> {
        let want_diff = self.diff_base_override.is_some()
            || self.config.diff_base.is_some()
            || self.config.thresholds.min_diff_coverage.is_some();
        if want_diff {
            let configured = self
                .diff_base_override
                .as_deref()
                .or(self.config.diff_base.as_deref());
            let base = crate::diff::resolve_base_ref(&self.crate_root, configured);
            report.diff_coverage = Some(
                crate::diff::collect_with_options(&self.crate_root, &base, &self.diff_options)
                    .map_err(|e| diff_error_exit(&e, self.exit_mode))?,
            );
        }
        Ok(())
    }
}

fn metric_error_exit(err: &MetricError, provider_name: &str, mode: ExitCodeMode) -> ExitError {
    if matches!(err, MetricError::Timeout { .. }) {
        ExitError::timeout(
            format!("provider {provider_name} timed out: {err}"),
            TIMEOUT_REMEDIATION,
        )
        .with_mode(mode)
    } else {
        ExitError::tool(
            format!("provider {provider_name} failed: {err}"),
            remediation_for_provider(provider_name),
        )
        .with_mode(mode)
    }
}

fn diff_error_exit(err: &anyhow::Error, mode: ExitCodeMode) -> ExitError {
    let timeout = err
        .chain()
        .find_map(|cause| match cause.downcast_ref::<MetricError>() {
            Some(m @ MetricError::Timeout { .. }) => Some(m),
            _ => None,
        });
    match timeout {
        Some(t) => ExitError::timeout(format!("diff coverage timed out: {t}"), TIMEOUT_REMEDIATION)
            .with_mode(mode),
        None => ExitError::tool(format!("{err:#}"), DIFF_REMEDIATION).with_mode(mode),
    }
}

fn apply_thresholds(report: &mut Report, config: &Config) {
    let mut violations = Vec::new();
    collect_coverage_violations(
        report.coverage.as_ref(),
        &config.thresholds,
        &mut violations,
    );
    collect_function_violations(&report.function_sizes, &config.thresholds, &mut violations);
    collect_dead_code_violation(
        report.dead_code.len(),
        config.thresholds.max_dead_code_items,
        &mut violations,
    );
    collect_diff_violation(
        report.diff_coverage.as_ref(),
        config.thresholds.min_diff_coverage,
        &mut violations,
    );
    collect_unused_deps_violation(
        report.unused_deps.len(),
        config.thresholds.max_unused_deps,
        &mut violations,
    );
    report.threshold_violations.extend(violations);
}

fn push_violation(
    out: &mut Vec<ThresholdViolation>,
    threshold: &str,
    actual: f64,
    limit: f64,
    detail: String,
) {
    out.push(ThresholdViolation {
        threshold: threshold.to_string(),
        actual,
        limit,
        detail,
        file: None,
        line: None,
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
        if let Some(max) = t.max_function_lines {
            if func.line_count > max {
                let detail = format!("{} has {} lines", func.name, func.line_count);
                push_violation(
                    out,
                    "max_function_lines",
                    func.line_count as f64,
                    max as f64,
                    detail,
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
                );
            }
        }
    }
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
}
