use crate::cli::Args;
use crate::config::Config;
use crate::model::{Report, ThresholdViolation};
use crate::providers::{
    coverage::CoverageProvider, dead_code::DeadCodeProvider, function_size::FunctionSizeProvider,
    MetricProvider, ProviderOutput,
};
use anyhow::Result;
use std::sync::Arc;

pub struct Runner {
    pub providers: Vec<Arc<dyn MetricProvider>>,
    config: Config,
    crate_root: std::path::PathBuf,
    format: String,
}

impl Runner {
    pub fn new(config: Config, args: Args) -> Self {
        let mut providers: Vec<Arc<dyn MetricProvider>> = Vec::new();

        if config.providers.coverage.enabled && !args.no_coverage {
            providers.push(Arc::new(CoverageProvider::new(
                config.providers.coverage.command.clone(),
            )));
        }

        if config.providers.dead_code.enabled && !args.no_dead_code {
            providers.push(Arc::new(DeadCodeProvider::new(
                config.providers.dead_code.rustflags.clone(),
            )));
        }

        if config.providers.function_size.enabled && !args.no_function_size {
            providers.push(Arc::new(FunctionSizeProvider::new()));
        }

        Self {
            providers,
            config,
            crate_root: args.crate_root,
            format: args.format,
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
                Err(e) => {
                    anyhow::bail!("provider {} failed: {}", provider.name(), e);
                }
            }
        }

        report
            .function_sizes
            .sort_by(|a, b| a.file.cmp(&b.file).then(a.line_start.cmp(&b.line_start)));
        report
            .dead_code
            .sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));

        apply_thresholds(&mut report, &self.config);

        Ok(report)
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
    });
}

fn collect_min_rate(
    out: &mut Vec<ThresholdViolation>,
    key: &str,
    rate: Option<f64>,
    min: Option<f64>,
    label: &str,
) {
    if let (Some(rate), Some(min)) = (rate, min) {
        if rate < min {
            push_violation(
                out,
                key,
                rate,
                min,
                format!("{label} {}% is below {}%", rate * 100.0, min * 100.0),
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
