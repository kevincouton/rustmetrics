use crate::config::ExitCodeMode;
use clap::{Parser, ValueEnum};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum ColorChoice {
    /// Color only on an interactive terminal for `human` output, respecting `NO_COLOR`.
    #[default]
    Auto,
    /// Force ANSI color on `human` output (never on machine formats or `-o` files).
    Always,
    /// Never emit ANSI color escapes.
    Never,
}

#[derive(Debug, Parser)]
#[command(name = "rustmetrics", version)]
#[command(
    about = "Aggregate test coverage, dead code, and function-size metrics for Rust projects"
)]
pub struct Args {
    /// Path to the crate to analyze.
    #[arg(default_value = ".")]
    pub crate_root: PathBuf,

    /// Output format: human, json, junit, markdown (or md), html, sarif, or agent (alias llm).
    #[arg(short, long, default_value = "human")]
    pub format: String,

    /// Populate report.file_coverage (default: on for agent format, off otherwise).
    #[arg(long)]
    pub per_file_coverage: bool,

    /// Include uncovered_lines arrays in file_coverage (auto-enables per-file coverage).
    #[arg(long)]
    pub uncovered_lines: bool,

    /// Display/report filter (glob, e.g. 'src/**') for file_coverage only; never scopes the coverage gate.
    #[arg(long, value_name = "GLOB")]
    pub file_filter: Option<String>,

    /// Maximum items per finding list in agent format (default: 25).
    #[arg(long, value_name = "N")]
    pub max_findings: Option<usize>,

    /// Maximum functions listed in agent format (defaults to --max-findings).
    #[arg(long, value_name = "N")]
    pub top_functions: Option<usize>,

    /// Also list largest passing functions in agent format (default: only violating functions).
    #[arg(long)]
    pub include_nonviolating: bool,

    /// Include fix instructions per finding group (default in agent format).
    #[arg(long, conflicts_with = "no_remediation")]
    pub with_remediation: bool,

    /// Omit fix instructions from agent format to save tokens.
    #[arg(long)]
    pub no_remediation: bool,

    /// Verification command printed in agent report; pass --rerun-command="<cmd>" for a custom command or bare --rerun-command to auto-derive.
    #[arg(long, value_name = "CMD", num_args = 0..=1, default_missing_value = "", require_equals = true)]
    pub rerun_command: Option<String>,

    /// Opt in to bounded source snippets (±3 lines, inside crate root only). OFF by default.
    #[arg(long)]
    pub include_snippets: bool,

    /// Emit GitHub Actions workflow commands (`::error` / `::warning` / `::notice`) to stderr only.
    #[arg(long)]
    pub annotate: bool,

    /// ANSI color control for human output: auto (TTY + NO_COLOR aware), always, or never.
    #[arg(long, value_enum, default_value_t = ColorChoice::Auto, value_name = "WHEN")]
    pub color: ColorChoice,

    /// Path to a TOML configuration file.
    #[arg(short, long)]
    pub config: Option<PathBuf>,

    /// Write the rendered report to this file instead of standard output.
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// Skip the coverage provider.
    #[arg(long)]
    pub no_coverage: bool,

    /// Skip the dead-code provider.
    #[arg(long)]
    pub no_dead_code: bool,

    /// Skip the function-size provider.
    #[arg(long)]
    pub no_function_size: bool,

    /// Enable unused dependency detection (requires cargo-machete).
    #[arg(long)]
    pub unused_deps: bool,

    /// Skip the unused dependency provider even if enabled in config.
    #[arg(long)]
    pub no_unused_deps: bool,

    /// Compute line coverage on lines changed against this git ref.
    #[arg(long, value_name = "REF")]
    pub diff_base: Option<String>,

    /// Reject unknown TOML keys (defaults to true; --strict-config=false opts out).
    #[arg(long, num_args = 0..=1, default_missing_value = "true", value_name = "BOOL")]
    pub strict_config: Option<bool>,

    /// Continue running remaining providers on failure, emitting partial results and errors[].
    #[arg(long)]
    pub partial_on_error: bool,

    /// Validate and load config only, print its source path, and exit (exit 2 on error).
    #[arg(long, conflicts_with_all = ["print_effective_config", "config_schema"])]
    pub check_config: bool,

    /// Print the fully resolved config as canonical sorted TOML and exit.
    #[arg(long, conflicts_with = "config_schema")]
    pub print_effective_config: bool,

    /// Print the JSON Schema for rustmetrics.toml to stdout and exit.
    #[arg(long)]
    pub config_schema: bool,

    /// Exit-code taxonomy: standard (0/1/2/3/4) or legacy (all non-zero failures = 1).
    #[arg(long, value_enum, value_name = "MODE")]
    pub exit_code_mode: Option<ExitCodeMode>,

    /// Print single-line JSON build metadata to stdout and exit.
    #[arg(
        long,
        conflicts_with_all = ["config_schema", "check_config", "print_effective_config"]
    )]
    pub version_json: bool,
}

impl Args {
    /// Returns the crate root as a `PathBuf`.
    pub fn crate_root(&self) -> PathBuf {
        self.crate_root.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn bare_rerun_command_does_not_swallow_positional_crate_root() {
        let args = Args::try_parse_from([
            "rustmetrics",
            "--rerun-command",
            "crates/mycrate",
            "--format",
            "agent",
        ])
        .unwrap();
        assert_eq!(args.crate_root, PathBuf::from("crates/mycrate"));
        assert_eq!(args.rerun_command.as_deref(), Some(""));

        let custom = Args::try_parse_from([
            "rustmetrics",
            "--rerun-command=cargo test && rustmetrics .",
            "subcrate",
        ])
        .unwrap();
        assert_eq!(
            custom.rerun_command.as_deref(),
            Some("cargo test && rustmetrics .")
        );
        assert_eq!(custom.crate_root, Path::new("subcrate"));
    }
}
