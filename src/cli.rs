use crate::config::{DiffMode, ExitCodeMode};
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

#[derive(Debug, Clone, Parser)]
#[command(name = "rustmetrics", version)]
#[command(
    about = "Aggregate test coverage, dead code, and function-size metrics for Rust projects"
)]
pub struct Args {
    /// Path to the crate to analyze.
    #[arg(default_value = ".")]
    pub crate_root: PathBuf,

    /// Run per-member gates across Cargo workspace members via one shared llvm-cov --workspace pass (also implied by --package/--exclude).
    #[arg(long)]
    pub workspace: bool,

    /// Restrict workspace mode to these package names (repeatable or comma-separated; implies --workspace).
    #[arg(
        short = 'p',
        long = "package",
        value_name = "NAME",
        value_delimiter = ','
    )]
    pub package: Vec<String>,

    /// Exclude these package names from workspace mode (repeatable or comma-separated; implies --workspace).
    #[arg(long = "exclude", value_name = "NAME", value_delimiter = ',')]
    pub exclude: Vec<String>,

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

    /// Diff working tree against `git merge-base <base> HEAD` instead of two-dot `<base>` diff.
    #[arg(long, conflicts_with = "diff_mode")]
    pub diff_merge_base: bool,

    /// Diff base semantics: working-tree (two-dot `<base>`) or merge-base (`git merge-base <base> HEAD`).
    #[arg(long, value_enum, value_name = "MODE")]
    pub diff_mode: Option<DiffMode>,

    /// Include untracked non-ignored `.rs` files (intersected with executable line hits).
    #[arg(long)]
    pub include_untracked: bool,

    /// Load precomputed llvm-cov full JSON instead of spawning coverage subprocess (LCOV not accepted).
    #[arg(long, value_name = "PATH")]
    pub coverage_report: Option<PathBuf>,

    /// Save raw llvm-cov JSON from the coverage subprocess to target/rustmetrics-coverage/llvm-cov.json.
    #[arg(long)]
    pub keep_coverage_artifacts: bool,

    /// Reject unknown TOML keys (defaults to true; --strict-config=false opts out).
    #[arg(long, num_args = 0..=1, default_missing_value = "true", value_name = "BOOL")]
    pub strict_config: Option<bool>,

    /// Continue running remaining providers on failure, emitting partial results and errors[].
    #[arg(long)]
    pub partial_on_error: bool,

    /// Validate and load config only, print its source path, and exit (exit 2 on error).
    #[arg(long, conflicts_with_all = ["print_effective_config", "config_schema", "print_schema", "update_baseline"])]
    pub check_config: bool,

    /// Print the fully resolved config as canonical sorted TOML and exit.
    #[arg(long, conflicts_with_all = ["config_schema", "print_schema", "update_baseline"])]
    pub print_effective_config: bool,

    /// Print the JSON Schema for rustmetrics.toml to stdout and exit.
    #[arg(long, conflicts_with_all = ["update_baseline"])]
    pub config_schema: bool,

    /// Print JSON Schema for the report ("report", default) or config ("config") to stdout and exit 0.
    #[arg(
        long,
        value_name = "TARGET",
        num_args = 0..=1,
        default_missing_value = "report",
        value_parser = ["report", "config"],
        conflicts_with_all = ["check_config", "print_effective_config", "config_schema", "version_json", "update_baseline"]
    )]
    pub print_schema: Option<String>,

    /// Minify --format json output to a single line (json format only; does not affect agent/sarif).
    #[arg(long)]
    pub compact_json: bool,

    /// Emit paths crate-relative without host prefixes (already the default for JSON path fields).
    #[arg(long)]
    pub strip_root: bool,

    /// Include report.meta (rustmetrics_version, optional git_commit, truncated); deterministic without --timings.
    #[arg(long)]
    pub meta: bool,

    /// Include report.meta plus informational per-provider timings_ms (implies --meta; never gates).
    #[arg(long)]
    pub timings: bool,

    /// Suppress informational stderr progress lines and non-fatal warnings (real errors still print).
    #[arg(short = 'q', long)]
    pub quiet: bool,

    /// Maximum rows per repeated section in human/markdown/html formats only (never caps json/sarif/junit/agent).
    #[arg(long, value_name = "N")]
    pub max_rows: Option<usize>,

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
            "print_schema",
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

    /// Exit-code taxonomy: standard (0/1/2/3/4) or legacy (all non-zero failures = 1).
    #[arg(long, value_enum, value_name = "MODE")]
    pub exit_code_mode: Option<ExitCodeMode>,

    /// Print single-line JSON build metadata to stdout and exit.
    #[arg(
        long,
        conflicts_with_all = ["config_schema", "check_config", "print_effective_config", "print_schema", "update_baseline"]
    )]
    pub version_json: bool,

    /// Per-provider command timeout in seconds (overrides timeout_secs; 0 = no timeout).
    #[arg(long, value_name = "SECONDS")]
    pub timeout: Option<u64>,

    /// Parallel cargo build jobs budget for provider/diff children (sets CARGO_BUILD_JOBS; explicit -j/--jobs in provider args wins).
    #[arg(short = 'j', long = "jobs", value_name = "N", value_parser = clap::builder::RangedI64ValueParser::<usize>::new().range(1..))]
    pub jobs: Option<usize>,

    /// Run metric providers concurrently on scoped threads (results folded deterministically in registration order).
    #[arg(long)]
    pub parallel_providers: bool,

    /// Pass --offline to cargo children and set CARGO_NET_OFFLINE=true (conflicts with --frozen).
    #[arg(long, conflicts_with = "frozen")]
    pub offline: bool,

    /// Pass --frozen to cargo check/llvm-cov children and set CARGO_NET_OFFLINE=true.
    #[arg(long, conflicts_with = "offline")]
    pub frozen: bool,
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
    fn print_schema_optional_value_and_conflicts() {
        let bare = Args::try_parse_from(["rustmetrics", "--print-schema"]).unwrap();
        assert_eq!(bare.print_schema.as_deref(), Some("report"));
        let spaced = Args::try_parse_from(["rustmetrics", "--print-schema", "config"]).unwrap();
        assert_eq!(spaced.print_schema.as_deref(), Some("config"));
        assert!(Args::try_parse_from(["rustmetrics", "--print-schema", "bogus"]).is_err());
        assert!(Args::try_parse_from(["rustmetrics", "--print-schema", "--check-config"]).is_err());
        assert!(Args::try_parse_from(["rustmetrics", "--print-schema", "--version-json"]).is_err());
        let q = Args::try_parse_from(["rustmetrics", "-q", "--max-rows", "2"]).unwrap();
        assert!(q.quiet);
        assert_eq!(q.max_rows, Some(2));
    }

    #[test]
    fn workspace_and_package_selection_flags_parse() {
        let single = Args::try_parse_from(["rustmetrics"]).unwrap();
        assert!(!single.workspace && single.package.is_empty() && single.exclude.is_empty());
        let ws = Args::try_parse_from([
            "rustmetrics",
            "--workspace",
            "-p",
            "alpha,beta",
            "--package",
            "gamma",
            "--exclude",
            "delta",
        ])
        .unwrap();
        assert!(ws.workspace);
        assert_eq!(ws.package, ["alpha", "beta", "gamma"]);
        assert_eq!(ws.exclude, ["delta"]);
        assert!(crate::workspace::is_workspace_run(&ws));
        assert!(crate::workspace::is_workspace_run(
            &Args::try_parse_from(["rustmetrics", "-p", "alpha"]).unwrap()
        ));
        assert!(crate::workspace::is_workspace_run(
            &Args::try_parse_from(["rustmetrics", "--exclude", "alpha"]).unwrap()
        ));
        assert!(!crate::workspace::is_workspace_run(&single));
    }

    #[test]
    fn diff_and_coverage_report_flags_parse_and_conflict() {
        let a = Args::try_parse_from([
            "rustmetrics",
            "--diff-merge-base",
            "--include-untracked",
            "--keep-coverage-artifacts",
        ])
        .unwrap();
        assert!(a.diff_merge_base && a.include_untracked && a.keep_coverage_artifacts);
        assert!(a.diff_mode.is_none());

        let b = Args::try_parse_from([
            "rustmetrics",
            "--diff-mode",
            "working-tree",
            "--coverage-report",
            "cov.json",
        ])
        .unwrap();
        assert_eq!(b.diff_mode, Some(DiffMode::WorkingTree));
        assert_eq!(b.coverage_report.as_deref(), Some(Path::new("cov.json")));

        assert!(Args::try_parse_from([
            "rustmetrics",
            "--diff-merge-base",
            "--diff-mode",
            "merge-base",
        ])
        .is_err());
    }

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
