pub mod annotate;
pub mod cli;
pub mod config;
pub mod diff;
pub mod errors;
pub mod model;
pub mod partial;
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

use crate::reporter::{human, is_supported_format, junit, reporter_for, Reporter as _};
use anyhow::{Context, Result};
use cli::ColorChoice;
use config::ExitCodeMode;
use std::io::IsTerminal;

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

/// Render the report payload: ANSI only for `human` stdout when allowed, JUnit
/// with resolved gate configuration flags, otherwise `reporter_for(format)`.
fn render_report(
    report: &Report,
    format: &str,
    color: ColorChoice,
    to_file: bool,
    junit_gates: junit::GateFlags,
) -> String {
    let use_color = human_color_enabled(
        color,
        format,
        std::env::var("NO_COLOR").ok().as_deref(),
        std::io::stdout().is_terminal(),
        to_file,
    );
    if use_color {
        human::render_with_color(report, true)
    } else if format == "junit" {
        junit::JUnitReporter::with_gates(junit_gates).render(report)
    } else {
        reporter_for(format).render(report)
    }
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
    let mut effective_config = loaded.config;
    if args.partial_on_error {
        effective_config.runner.partial_on_error = true;
    }
    if args.print_effective_config {
        print!("{}", effective_config.to_canonical_toml()?);
        return Ok(RunStatus::Ok);
    }

    let mode = cli_mode.unwrap_or(effective_config.exit_codes.mode);
    if !is_supported_format(&args.format) {
        return Err(ExitError::config(
            format!(
                "unsupported format '{}': expected human, json, junit, markdown (or md), html, or sarif",
                args.format
            ),
            "pass --format human, json, junit, markdown (or md), html, or sarif",
        )
        .with_mode(mode)
        .into());
    }

    let config = effective_config;
    let output_path = args.output.clone();
    let annotate = args.annotate;
    let color = args.color;
    let junit_gates = junit::GateFlags::from_config_args(&config, &args);
    let runner = Runner::new(config.clone(), args);
    let report = runner.run()?;

    let rendered = render_report(
        &report,
        runner.format(),
        color,
        output_path.is_some(),
        junit_gates,
    );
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

    if annotate {
        annotate::emit_report_annotations(&report);
    }

    finish_run(&report, &config, mode)
}

/// Precedence for human-format ANSI color:
/// machine formats and `-o` files never get ANSI; then `--color never` disables;
/// `--color always` forces; `--color auto` requires a TTY and `NO_COLOR` unset/empty.
fn human_color_enabled(
    choice: ColorChoice,
    format: &str,
    no_color: Option<&str>,
    stdout_is_tty: bool,
    to_file: bool,
) -> bool {
    if format != "human" || to_file {
        return false;
    }
    match choice {
        ColorChoice::Never => false,
        ColorChoice::Always => true,
        ColorChoice::Auto => {
            let no_color_set = no_color.is_some_and(|v| !v.is_empty());
            stdout_is_tty && !no_color_set
        }
    }
}

/// Map a completed report to `RunStatus` / `ExitError` after payload output.
/// Partial runs print plain error summaries on stderr and follow
/// `partial::resolve_partial_exit_code` (violations 1 > timeout 4 > tool 3, with
/// explicit `partial_on_error_fail_open` opt-in allowed to return 0 only when no
/// threshold violation and no timeout exists).
fn finish_run(report: &Report, config: &Config, mode: ExitCodeMode) -> Result<RunStatus> {
    if report.errors.is_empty() {
        return if report.threshold_violations.is_empty() {
            Ok(RunStatus::Ok)
        } else {
            Ok(RunStatus::ThresholdViolations)
        };
    }

    partial::emit_stderr_summary(&report.errors);
    let has_violations = !report.threshold_violations.is_empty();
    let has_timeout = partial::has_timeout(&report.errors);
    let fail_open = config.runner.partial_on_error_fail_open;
    let code = partial::resolve_partial_exit_code(has_violations, has_timeout, fail_open, mode);

    if code == 0 {
        let uneval = partial::unevaluated_set(&report.errors);
        let gates: Vec<&str> = uneval.iter().map(String::as_str).collect();
        eprintln!(
            "WARNING: [runner] partial_on_error_fail_open = true is enabled — exiting 0 despite {} provider error(s); these gates were left UNEVALUATED: {}",
            report.errors.len(),
            if gates.is_empty() { "(none configured)".to_string() } else { gates.join(", ") }
        );
        return Ok(RunStatus::Ok);
    }
    if has_violations {
        return Ok(RunStatus::ThresholdViolations);
    }
    Err(partial::partial_exit_error(&report.errors, mode).into())
}

#[cfg(test)]
mod color_tests {
    use super::*;

    #[test]
    fn color_precedence_and_machine_format_safety() {
        for fmt in ["json", "sarif", "junit", "markdown", "md", "html", "agent"] {
            assert!(!human_color_enabled(
                ColorChoice::Always,
                fmt,
                None,
                true,
                false
            ));
            assert!(!human_color_enabled(
                ColorChoice::Auto,
                fmt,
                None,
                true,
                false
            ));
        }
        assert!(!human_color_enabled(
            ColorChoice::Never,
            "human",
            None,
            true,
            false
        ));
        assert!(!human_color_enabled(
            ColorChoice::Always,
            "human",
            None,
            true,
            true
        ));
        assert!(human_color_enabled(
            ColorChoice::Always,
            "human",
            Some("1"),
            false,
            false
        ));
        assert!(human_color_enabled(
            ColorChoice::Auto,
            "human",
            None,
            true,
            false
        ));
        assert!(human_color_enabled(
            ColorChoice::Auto,
            "human",
            Some(""),
            true,
            false
        ));
        assert!(!human_color_enabled(
            ColorChoice::Auto,
            "human",
            Some("1"),
            true,
            false
        ));
        assert!(!human_color_enabled(
            ColorChoice::Auto,
            "human",
            None,
            false,
            false
        ));
    }
}
