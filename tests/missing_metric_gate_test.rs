use clap::Parser;
use rustmetrics::cli::Args;
use rustmetrics::config::Config;
use rustmetrics::model::CoverageSummary;
use rustmetrics::providers::{MetricError, MetricProvider, ProviderOutput};
use rustmetrics::runner::Runner;
use std::path::Path;
use std::sync::Arc;

struct OptionalRatesCoverage {
    branch_rate: Option<f64>,
    function_rate: Option<f64>,
}

impl MetricProvider for OptionalRatesCoverage {
    fn name(&self) -> &'static str {
        "optional-rates-coverage"
    }

    fn collect(&self, _crate_root: &Path) -> Result<ProviderOutput, MetricError> {
        Ok(ProviderOutput::Coverage(CoverageSummary {
            line_rate: 0.95,
            branch_rate: self.branch_rate,
            function_rate: self.function_rate,
            lines_covered: 95,
            lines_total: 100,
        }))
    }
}

fn config_with_gates(min_branch: Option<f64>, min_func: Option<f64>) -> Config {
    let mut config = Config::default();
    config.thresholds.min_line_coverage = Some(0.8);
    config.thresholds.max_function_lines = None;
    config.thresholds.max_dead_code_items = None;
    config.thresholds.min_branch_coverage = min_branch;
    config.thresholds.min_function_coverage = min_func;
    config
}

fn run_with(rates: OptionalRatesCoverage, config: Config) -> Vec<String> {
    let args = Args::parse_from(["rustmetrics", "--no-dead-code", "--no-function-size", "."]);
    let mut runner = Runner::new(config, args);
    runner.providers = vec![Arc::new(rates)];
    let report = runner.run().expect("runner succeeds");
    report
        .threshold_violations
        .into_iter()
        .map(|v| v.threshold)
        .collect()
}

#[test]
fn configured_gates_fail_closed_when_metrics_missing() {
    let names = run_with(
        OptionalRatesCoverage {
            branch_rate: None,
            function_rate: None,
        },
        config_with_gates(Some(0.8), Some(0.8)),
    );
    assert_eq!(names, vec!["min_branch_coverage", "min_function_coverage"]);
}

#[test]
fn unset_gates_allow_missing_metrics() {
    let names = run_with(
        OptionalRatesCoverage {
            branch_rate: None,
            function_rate: None,
        },
        config_with_gates(None, None),
    );
    assert!(names.is_empty());
}

#[test]
fn met_gates_pass_when_metrics_present() {
    let names = run_with(
        OptionalRatesCoverage {
            branch_rate: Some(0.85),
            function_rate: Some(0.9),
        },
        config_with_gates(Some(0.8), Some(0.8)),
    );
    assert!(names.is_empty());
}
