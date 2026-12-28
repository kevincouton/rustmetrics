pub mod annotate;
pub mod baseline;
pub mod cli;
pub mod config;
pub mod config_lines;
pub mod diff;
pub mod errors;
pub mod governance;
pub mod model;
pub mod partial;
pub mod providers;
pub mod reporter;
pub mod runner;
pub mod version;
pub mod workspace;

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
use crate::reporter::{human, is_supported_format, junit, reporter_for, Reporter};
use anyhow::{Context, Result};
use cli::ColorChoice;
use config::{DiffMode, ExitCodeMode};
use std::io::IsTerminal;
use std::path::Path;

const SUPPORTED_FORMATS_HELP: &str =
    "human, json, junit, markdown (or md), html, sarif, agent (or llm)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Ok,
    ThresholdViolations,
}

struct RenderContext {
    format: String,
    min_lines_for_lowest: usize,
    agent_opts: AgentOptions,
    color: ColorChoice,
    to_file: bool,
    junit_gates: junit::GateFlags,
    fail_open: bool,
    mode: ExitCodeMode,
    max_rows: Option<usize>,
    compact_json: bool,
}

fn config_failure(err: &anyhow::Error, mode: Option<ExitCodeMode>) -> anyhow::Error {
    ExitError::config(format!("{err:#}"), errors::CONFIG_REMEDIATION)
        .with_mode(mode.unwrap_or_default())
        .into()
}

fn render_human_format(report: &Report, ctx: &RenderContext, use_color: bool) -> String {
    human::render_human_rows(report, ctx.min_lines_for_lowest, use_color, ctx.max_rows)
}

/// Render the report payload through the unified format dispatcher.
fn render_report(report: &Report, ctx: &RenderContext) -> String {
    let format = ctx.format.as_str();
    let use_color = human_color_enabled(
        ctx.color,
        format,
        std::env::var("NO_COLOR").ok().as_deref(),
        std::io::stdout().is_terminal(),
        ctx.to_file,
    );
    match format {
        "agent" | "llm" => AgentReporter::new(ctx.agent_opts.clone())
            .with_decided_exit_code(partial::report_exit_code(report, ctx.fail_open, ctx.mode))
            .render(report),
        "junit" => junit::JUnitReporter::with_gates(ctx.junit_gates).render(report),
        "json" if ctx.compact_json => crate::reporter::json::render_compact(report),
        "markdown" | "md" => {
            MarkdownReporter.render_with_options(report, ctx.min_lines_for_lowest, ctx.max_rows)
        }
        "html" => HtmlReporter.render_with_options(report, ctx.min_lines_for_lowest, ctx.max_rows),
        "human" => render_human_format(report, ctx, use_color),
        _ => reporter_for(format).render(report),
    }
}

fn load_config_for_run(
    args: &Args,
    cli_mode: Option<ExitCodeMode>,
) -> Result<Option<(Config, Option<std::path::PathBuf>)>> {
    let loaded = Config::load_for_root_with_strict_quiet(
        args.config.as_deref(),
        &args.crate_root,
        args.strict_config,
        args.quiet,
    )
    .map_err(|err| {
        let mode = cli_mode
            .or_else(|| config::preparse_exit_code_mode(args.config.as_deref(), &args.crate_root));
        config_failure(&err, mode)
    })?;
    loaded
        .config
        .validate()
        .map_err(|e| config_failure(&anyhow::Error::new(e), cli_mode))?;
    if let Some(path) = &args.coverage_report {
        let cov = &loaded.config.providers.coverage;
        if cov.command != "cargo-llvm-cov" || cov.command_argv.is_some() {
            let mode = cli_mode.unwrap_or(loaded.config.exit_codes.mode);
            return Err(ExitError::config(
                format!(
                    "--coverage-report ({}) cannot be combined with custom [providers.coverage] command/command_argv; artifact reuse requires standard llvm-cov JSON",
                    path.display()
                ),
                "unset providers.coverage.command/command_argv overrides or drop --coverage-report",
            )
            .with_mode(mode)
            .into());
        }
    }
    if args.check_config {
        match &loaded.source {
            Some(path) => println!("{}", path.display()),
            None => println!("<built-in defaults>"),
        }
        return Ok(None);
    }
    let mut effective_config = loaded.config;
    if args.partial_on_error {
        effective_config.runner.partial_on_error = true;
    }
    if args.parallel_providers {
        effective_config.runner.parallel_providers = true;
    }
    if args.diff_merge_base {
        effective_config.diff_mode = DiffMode::MergeBase;
    } else if let Some(mode) = args.diff_mode {
        effective_config.diff_mode = mode;
    }
    if args.include_untracked {
        effective_config.include_untracked = true;
    }
    if args.print_effective_config {
        print!("{}", effective_config.to_canonical_toml()?);
        return Ok(None);
    }
    Ok(Some((effective_config, loaded.source)))
}

fn validate_format(format: &str, mode: ExitCodeMode) -> Result<()> {
    if is_supported_format(format) {
        return Ok(());
    }
    Err(ExitError::config(
        format!("unsupported format '{format}': expected {SUPPORTED_FORMATS_HELP}"),
        "pass --format human, json, junit, markdown (or md), html, sarif, agent (or llm)",
    )
    .with_mode(mode)
    .into())
}

fn build_render_context(config: &Config, args: &Args) -> RenderContext {
    RenderContext {
        format: args.format.clone(),
        min_lines_for_lowest: config.providers.coverage.min_lines_for_lowest,
        agent_opts: build_agent_options(args, config),
        color: args.color,
        to_file: args.output.is_some(),
        junit_gates: junit::GateFlags::from_config_args(config, args),
        fail_open: config.runner.partial_on_error_fail_open,
        mode: args.exit_code_mode.unwrap_or(config.exit_codes.mode),
        max_rows: args.max_rows,
        compact_json: args.compact_json,
    }
}

fn emit_payload(
    rendered: &str,
    output_path: Option<&Path>,
    mode: ExitCodeMode,
    quiet: bool,
) -> Result<()> {
    let Some(path) = output_path else {
        println!("{rendered}");
        return Ok(());
    };
    std::fs::write(path, rendered)
        .with_context(|| format!("failed to write report to {}", path.display()))
        .map_err(|e| {
            ExitError::tool(
                format!("{e:#}"),
                "check output directory existence and permissions, or omit -o/--output to write to stdout",
            )
            .with_mode(mode)
        })?;
    if !quiet {
        eprintln!("report written to {}", path.display());
    }
    Ok(())
}

fn run_early_exit(args: &Args) -> Result<Option<RunStatus>> {
    if args.version_json {
        println!("{}", version::version_json()?);
        return Ok(Some(RunStatus::Ok));
    }
    if args.config_schema {
        println!("{}", config_schema_json()?);
        return Ok(Some(RunStatus::Ok));
    }
    if let Some(target) = args.print_schema.as_deref() {
        let text = if target == "config" {
            config_schema_json()?
        } else {
            model::report_schema_json()?
        };
        println!("{text}");
        return Ok(Some(RunStatus::Ok));
    }
    Ok(None)
}

fn update_meta_truncation(report: &mut Report, ctx: &RenderContext) {
    let truncated = match ctx.format.as_str() {
        "agent" | "llm" => AgentReporter::new(ctx.agent_opts.clone()).is_truncated(report),
        "human" | "markdown" | "md" | "html" => {
            crate::reporter::max_rows_truncated(report, ctx.min_lines_for_lowest, ctx.max_rows)
        }
        _ => false,
    };
    if let Some(meta) = report.meta.as_mut() {
        meta.truncated = truncated;
    }
}

pub fn run(args: Args) -> Result<RunStatus> {
    let mut args = args;
    args.format = args.format.trim().to_ascii_lowercase();
    if let Some(status) = run_early_exit(&args)? {
        return Ok(status);
    }

    let cli_mode = args.exit_code_mode;
    let Some((config, config_source)) = load_config_for_run(&args, cli_mode)? else {
        return Ok(RunStatus::Ok);
    };
    let mode = cli_mode.unwrap_or(config.exit_codes.mode);
    validate_format(&args.format, mode)?;
    if args.update_baseline {
        return baseline::run_from_cli(&config, &args, mode);
    }

    governance::preflight_gate_governance(&args, &config)?;
    let ctx = build_render_context(&config, &args);
    let annotate = args.annotate;
    let output_path = args.output.clone();
    let quiet = args.quiet;
    let runner = Runner::new(config.clone(), args.clone());
    let mut report = runner.run()?;
    governance::apply_gate_governance(&mut report, &args, &config, config_source.as_deref())?;
    update_meta_truncation(&mut report, &ctx);

    let rendered = render_report(&report, &ctx);
    emit_payload(&rendered, output_path.as_deref(), mode, quiet)?;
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
    let code = partial::report_exit_code(report, config.runner.partial_on_error_fail_open, mode);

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
        for fmt in [
            "json", "sarif", "junit", "markdown", "md", "html", "agent", "llm",
        ] {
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
    let root = if args.crate_root == Path::new(".") {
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
    if workspace::is_workspace_run(args) {
        auto.push_str(" --workspace");
        for pkg in &args.package {
            auto.push_str(&format!(" --package {}", shell_quote(pkg)));
        }
        for exc in &args.exclude {
            auto.push_str(&format!(" --exclude {}", shell_quote(exc)));
        }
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
