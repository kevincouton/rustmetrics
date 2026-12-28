use crate::config::ExitCodeMode;
use clap::Parser;
use std::path::PathBuf;

#[derive(Debug, Clone, Parser)]
#[command(name = "rustmetrics", version)]
#[command(
    about = "Aggregate test coverage, dead code, and function-size metrics for Rust projects"
)]
pub struct Args {
    /// Path to the crate to analyze.
    #[arg(default_value = ".")]
    pub crate_root: PathBuf,

    /// Output format: human, json, markdown (or md), html, or sarif.
    #[arg(short, long, default_value = "human")]
    pub format: String,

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

    /// Compare effective gates against this base git ref and flag loosening.
    #[arg(long, value_name = "REF")]
    pub verify_gates_against: Option<String>,

    /// Mutating: pin measured coverage baseline(s) into the active config file and exit.
    #[arg(
        long,
        conflicts_with_all = [
            "check_config",
            "print_effective_config",
            "config_schema",
            "version_json",
            "verify_gates_against"
        ]
    )]
    pub update_baseline: bool,

    /// Comma-separated coverage threshold keys to update (default: min_line_coverage).
    #[arg(
        long,
        value_name = "LIST",
        value_delimiter = ',',
        requires = "update_baseline"
    )]
    pub baseline_keys: Option<Vec<String>>,

    /// Allow --update-baseline to lower an existing coverage gate.
    #[arg(long, requires = "update_baseline")]
    pub allow_lower: bool,

    /// Decimal places of the fraction (2, 3, or 4; default 2) floored by --update-baseline.
    #[arg(long, value_name = "N", requires = "update_baseline")]
    pub precision: Option<u32>,
}

impl Args {
    /// Returns the crate root as a `PathBuf`.
    pub fn crate_root(&self) -> PathBuf {
        self.crate_root.clone()
    }
}
