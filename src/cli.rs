use clap::Parser;
use std::path::PathBuf;

#[derive(Debug, Parser)]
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
}

impl Args {
    /// Returns the crate root as a `PathBuf`.
    pub fn crate_root(&self) -> PathBuf {
        self.crate_root.clone()
    }
}
