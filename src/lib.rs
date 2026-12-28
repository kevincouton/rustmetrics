pub mod cli;
pub mod config;
pub mod diff;
pub mod model;
pub mod providers;
pub mod reporter;
pub mod runner;

pub use cli::Args;
pub use config::Config;
pub use model::*;
pub use providers::{MetricError, MetricProvider, ProviderOutput};
pub use runner::Runner;

use crate::reporter::{is_supported_format, reporter_for};
use anyhow::{Context, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Ok,
    ThresholdViolations,
}

pub fn run(args: Args) -> Result<RunStatus> {
    if !is_supported_format(&args.format) {
        anyhow::bail!(
            "unsupported format '{}': expected human, json, markdown (or md), html, or sarif",
            args.format
        );
    }

    let config = Config::load_for_root(args.config.as_deref(), &args.crate_root)?;
    let output_path = args.output.clone();
    let runner = Runner::new(config, args);
    let report = runner.run()?;

    let rendered = reporter_for(runner.format()).render(&report);
    if let Some(path) = output_path {
        std::fs::write(&path, &rendered)
            .with_context(|| format!("failed to write report to {}", path.display()))?;
        eprintln!("report written to {}", path.display());
    } else {
        println!("{rendered}");
    }

    if report.threshold_violations.is_empty() {
        Ok(RunStatus::Ok)
    } else {
        Ok(RunStatus::ThresholdViolations)
    }
}
