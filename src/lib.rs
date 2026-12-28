pub mod cli;
pub mod config;
pub mod diff;
pub mod errors;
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

use crate::reporter::agent::{AgentOptions, AgentReporter};
use crate::reporter::html::HtmlReporter;
use crate::reporter::markdown::MarkdownReporter;
use crate::reporter::{is_supported_format, reporter_for, Reporter};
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
    let mut args = args;
    args.format = args.format.trim().to_ascii_lowercase();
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
                "unsupported format '{}': expected human, json, markdown (or md), html, sarif, or agent (or llm)",
                args.format
            ),
            "pass --format human, json, markdown (or md), html, sarif, or agent (or llm)",
        )
        .with_mode(mode)
        .into());
    }

    let config = loaded.config;
    let output_path = args.output.clone();
    let min_lines_for_lowest = config.providers.coverage.min_lines_for_lowest;
    let agent_options = build_agent_options(&args, &config);
    let runner = Runner::new(config, args);
    let report = runner.run()?;

    let rendered = render_report(
        &report,
        runner.format(),
        min_lines_for_lowest,
        &agent_options,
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

    if report.threshold_violations.is_empty() {
        Ok(RunStatus::Ok)
    } else {
        Ok(RunStatus::ThresholdViolations)
    }
}

/// POSIX single-quote escaping for values embedded in the printed re-run command.
pub(crate) fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | ':' | '=' | '+' | '-')
        })
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn build_agent_options(args: &Args, config: &Config) -> AgentOptions {
    let root = if args.crate_root == std::path::Path::new(".") {
        ".".to_string()
    } else {
        args.crate_root.to_string_lossy().replace('\\', "/")
    };
    let mut auto = format!("rustmetrics {} --format agent", shell_quote(&root));
    if let Some(cfg_path) = &args.config {
        let p = cfg_path.to_string_lossy().replace('\\', "/");
        auto.push_str(&format!(" --config {}", shell_quote(&p)));
    }
    // Match Runner precedence: CLI --diff-base wins over TOML diff_base.
    if let Some(base) = args.diff_base.as_deref().or(config.diff_base.as_deref()) {
        auto.push_str(&format!(" --diff-base {}", shell_quote(base)));
    }
    if args.unused_deps {
        auto.push_str(" --unused-deps");
    }
    if let Some(mode) = args.exit_code_mode {
        let m = match mode {
            ExitCodeMode::Standard => "standard",
            ExitCodeMode::Legacy => "legacy",
        };
        auto.push_str(&format!(" --exit-code-mode {m}"));
    }
    AgentOptions {
        max_findings: args
            .max_findings
            .unwrap_or(crate::reporter::agent::DEFAULT_AGENT_MAX_FINDINGS),
        max_findings_explicit: args.max_findings.is_some(),
        top_functions: args.top_functions,
        remediation: !args.no_remediation || args.with_remediation,
        rerun_command: args.rerun_command.clone().filter(|s| !s.is_empty()),
        auto_rerun_command: auto,
        include_snippets: args.include_snippets,
        include_nonviolating: args.include_nonviolating,
        min_line_coverage: config.thresholds.min_line_coverage,
        min_diff_coverage: config.thresholds.min_diff_coverage,
        max_function_lines: config.thresholds.max_function_lines,
        max_function_statements: config.thresholds.max_function_statements,
        max_dead_code_items: config.thresholds.max_dead_code_items,
        max_unused_deps: config.thresholds.max_unused_deps,
        min_lines_for_lowest: config.providers.coverage.min_lines_for_lowest,
        top_offending_files: crate::reporter::agent::DEFAULT_TOP_OFFENDING_FILES,
    }
}

fn render_report(
    report: &Report,
    format: &str,
    min_lines_for_lowest: usize,
    agent_opts: &AgentOptions,
) -> String {
    match format {
        "agent" | "llm" => AgentReporter::new(agent_opts.clone()).render(report),
        "markdown" | "md" => MarkdownReporter.render_with_min_lines(report, min_lines_for_lowest),
        "html" => HtmlReporter.render_with_min_lines(report, min_lines_for_lowest),
        "human" => crate::reporter::human::HumanReporter
            .render_with_min_lines(report, min_lines_for_lowest),
        _ => reporter_for(format).render(report),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn auto_rerun_command_uses_crate_root_and_cli_diff_base_precedence() {
        let args = Args::try_parse_from([
            "rustmetrics",
            "my crate",
            "--diff-base",
            "origin/cli-branch",
        ])
        .unwrap();
        let config = Config {
            diff_base: Some("origin/toml-branch".to_string()),
            ..Default::default()
        };
        let opts = build_agent_options(&args, &config);
        assert_eq!(
            opts.auto_rerun_command,
            "rustmetrics 'my crate' --format agent --diff-base origin/cli-branch"
        );
        assert_eq!(opts.auto_rerun_command.matches("--diff-base").count(), 1);
        assert!(!opts.max_findings_explicit);
    }

    #[test]
    fn auto_rerun_command_default_root_and_explicit_max_findings() {
        let args = Args::try_parse_from(["rustmetrics", "--max-findings", "5"]).unwrap();
        let config = Config::default();
        let opts = build_agent_options(&args, &config);
        assert_eq!(opts.auto_rerun_command, "rustmetrics . --format agent");
        assert!(opts.max_findings_explicit);
        assert_eq!(opts.max_findings, 5);
    }
}
