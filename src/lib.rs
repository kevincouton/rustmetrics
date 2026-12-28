pub mod baseline;
pub mod cli;
pub mod config;
pub mod config_lines;
pub mod diff;
pub mod errors;
pub mod governance;
pub mod model;
pub mod providers;
pub mod reporter;
pub mod runner;
pub mod version;

pub use cli::Args;
pub use config::{config_schema_json, Config};
pub use errors::{ErrorClass, ExitError};
pub use model::*;
pub use providers::{MetricError, MetricProvider, ProviderOutput};
pub use runner::Runner;
pub use version::{build_metadata, version_json};

use crate::reporter::{is_supported_format, reporter_for};
use anyhow::{Context, Result};
use config::ExitCodeMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Ok,
    ThresholdViolations,
}

fn config_failure(err: &anyhow::Error, mode: Option<ExitCodeMode>) -> anyhow::Error {
    ExitError::config(format!("{err:#}"), errors::CONFIG_REMEDIATION)
        .with_mode(mode.unwrap_or_default())
        .into()
}

pub fn run(args: Args) -> Result<RunStatus> {
    if args.version_json {
        println!("{}", version::version_json()?);
        return Ok(RunStatus::Ok);
    }
    if args.config_schema {
        println!("{}", config_schema_json()?);
        return Ok(RunStatus::Ok);
    }

    let cli_mode = args.exit_code_mode;
    let config_error_mode = || {
        cli_mode
            .or_else(|| config::preparse_exit_code_mode(args.config.as_deref(), &args.crate_root))
    };
    let loaded = Config::load_for_root_with_strict(
        args.config.as_deref(),
        &args.crate_root,
        args.strict_config,
    )
    .map_err(|err| config_failure(&err, config_error_mode()))?;
    loaded
        .config
        .validate()
        .map_err(|e| config_failure(&anyhow::Error::new(e), config_error_mode()))?;
    if args.check_config {
        match &loaded.source {
            Some(path) => println!("{}", path.display()),
            None => println!("<built-in defaults>"),
        }
        return Ok(RunStatus::Ok);
    }
    if args.print_effective_config {
        print!("{}", loaded.config.to_canonical_toml()?);
        return Ok(RunStatus::Ok);
    }

    let mode = cli_mode.unwrap_or(loaded.config.exit_codes.mode);
    if !is_supported_format(&args.format) {
        return Err(ExitError::config(
            format!(
                "unsupported format '{}': expected human, json, markdown (or md), html, or sarif",
                args.format
            ),
            "pass --format human, json, markdown (or md), html, or sarif",
        )
        .with_mode(mode)
        .into());
    }

    let config = loaded.config;
    let config_source = loaded.source;
    let output_path = args.output.clone();

    if args.update_baseline {
        let opts = baseline::BaselineOptions::from_args(&args, mode).map_err(anyhow::Error::new)?;
        let target = baseline::resolve_baseline_target(&args, mode).map_err(anyhow::Error::new)?;
        let runner = Runner::new(config.clone(), args.clone());
        let report = runner.run()?;
        baseline::run_update(&config, &report, mode, &target, &opts)?;
        return Ok(RunStatus::Ok);
    }

    let runner = Runner::new(config.clone(), args.clone());
    let mut report = runner.run()?;
    governance::apply_gate_governance(&mut report, &args, &config, config_source.as_deref())?;

    let rendered = reporter_for(runner.format()).render(&report);
    if let Some(path) = output_path {
        std::fs::write(&path, &rendered)
            .with_context(|| format!("failed to write report to {}", path.display()))
            .map_err(|e| {
                ExitError::tool(
                    format!("{e:#}"),
                    "check output directory existence and permissions, or omit -o/--output to write to stdout",
                )
                .with_mode(mode)
            })?;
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
