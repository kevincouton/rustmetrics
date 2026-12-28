pub mod coverage;
pub mod dead_code;
pub mod exec;
pub mod function_size;
pub mod unused_deps;

use crate::model::{CoverageSummary, DeadCodeItem, FileCoverage, FunctionMetric, UnusedDependency};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MetricError {
    #[error("command `{command}` failed: {source}")]
    CommandFailed {
        command: String,
        #[source]
        source: std::io::Error,
    },
    #[error("command `{command}` exited with status {status}: {stderr}")]
    CommandExit {
        command: String,
        status: i32,
        stderr: String,
    },
    #[error("failed to parse {provider} output: {source}")]
    ParseError {
        provider: String,
        #[source]
        source: anyhow::Error,
    },
    #[error("tool `{tool}` is not installed")]
    ToolNotFound { tool: String },
    #[error("provider `{provider}` exceeded timeout of {timeout_secs}s")]
    Timeout { provider: String, timeout_secs: u64 },
    #[error(
        "neither `{tool}` nor `cargo machete` fallback is available; install cargo-machete with `cargo install --locked cargo-machete` OR run with `--no-unused-deps` (or disable `[providers.unused_deps]`)"
    )]
    MacheteNotFound { tool: String },
}

impl MetricError {
    /// Structured `ProviderErrorInfo.kind` classification (issue #42).
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::ToolNotFound { .. } | Self::MacheteNotFound { .. } => "tool_not_found",
            Self::CommandExit { .. } | Self::CommandFailed { .. } => "execution_failed",
            Self::ParseError { .. } => "parse_failed",
            Self::Timeout { .. } => "timeout",
        }
    }

    /// External tool / command label recorded in `ProviderErrorInfo.tool`.
    pub fn tool_label(&self) -> String {
        match self {
            Self::ToolNotFound { tool } | Self::MacheteNotFound { tool } => tool.clone(),
            Self::CommandExit { command, .. } | Self::CommandFailed { command, .. } => {
                command.clone()
            }
            Self::ParseError { provider, .. } => match provider.as_str() {
                "coverage" => "cargo-llvm-cov".to_string(),
                "unused_deps" => "cargo-machete".to_string(),
                other => other.to_string(),
            },
            Self::Timeout { provider, .. } => match provider.as_str() {
                "coverage" => "cargo-llvm-cov".to_string(),
                "dead_code" => "cargo check".to_string(),
                "unused_deps" => "cargo-machete".to_string(),
                other => other.to_string(),
            },
        }
    }

    /// Concise, bounded human message. `CommandExit` includes the last 20 lines of
    /// stderr capped at 2000 chars so large compiler logs do not blow LLM context.
    pub fn summary(&self) -> String {
        match self {
            Self::CommandExit {
                command,
                status,
                stderr,
            } => {
                let tail = stderr_tail(stderr, 20, 2000);
                if tail.is_empty() {
                    format!("command `{command}` exited with status {status}")
                } else {
                    format!("command `{command}` exited with status {status}: {tail}")
                }
            }
            _ => self.to_string(),
        }
    }

    /// Actionable remediation string naming the exact install/fix hint and `--no-*` skip flag.
    pub fn remediation(&self, provider: &str) -> String {
        let skip_flag = skip_flag_for_provider(provider);
        match self {
            Self::Timeout { .. } => format!(
                "{}; to skip this provider pass {skip_flag}.",
                crate::errors::TIMEOUT_REMEDIATION
            ),
            Self::MacheteNotFound { tool } => format!(
                "Install cargo-machete with `cargo install --locked cargo-machete` (neither `{tool}` nor `cargo machete` fallback was available); to skip this provider pass `--no-unused-deps` or set `[providers.unused_deps]` `enabled = false`."
            ),
            Self::ToolNotFound { tool } if tool.contains("machete") || provider == "unused_deps" => {
                "Install prebuilt cargo-machete from https://github.com/bnjbvr/cargo-machete/releases or run `cargo install cargo-machete --locked`; to skip this provider pass --no-unused-deps."
                    .to_string()
            }
            Self::ToolNotFound { tool } if tool.contains("llvm-cov") || provider == "coverage" => {
                "Install prebuilt cargo-llvm-cov from https://github.com/taiki-e/cargo-llvm-cov/releases or run `cargo install cargo-llvm-cov --locked` and `rustup component add llvm-tools-preview`; to skip this provider pass --no-coverage."
                    .to_string()
            }
            Self::ToolNotFound { tool } => format!(
                "Install `{tool}` on PATH or fix the provider `command` path; to skip this provider pass {skip_flag}."
            ),
            Self::CommandFailed { command, source } if source.kind() == std::io::ErrorKind::NotFound => {
                format!(
                    "Executable `{command}` was not found on PATH ({source}); install it or pass {skip_flag} to skip this provider."
                )
            }
            Self::CommandFailed { command, source } => format!(
                "Failed to spawn `{command}` ({source}) — verify the binary exists and is executable; to skip this provider pass {skip_flag}."
            ),
            Self::CommandExit { command, .. } => match provider {
                "coverage" => format!(
                    "Run `{command}` locally to reproduce and fix the compilation/test failure shown in the stderr tail (ensure llvm-tools-preview is installed); to skip this provider pass {skip_flag}."
                ),
                "dead_code" => format!(
                    "Run `cargo check --workspace --all-targets` locally to fix the compiler error shown in the stderr tail; to skip this provider pass {skip_flag}."
                ),
                "unused_deps" => format!(
                    "Run `cargo-machete --json .` locally to inspect and fix the failure; to skip this provider pass {skip_flag}."
                ),
                _ => format!(
                    "Re-run `{command}` directly to inspect and fix its non-zero exit; to skip this provider pass {skip_flag}."
                ),
            },
            Self::ParseError { source, .. } => format!(
                "Tool output was not valid expected JSON ({source}) — check the configured tool version and command override (upgrade cargo-llvm-cov / cargo-machete to a supported release); to skip this provider pass {skip_flag}."
            ),
        }
    }
}

pub fn skip_flag_for_provider(provider: &str) -> String {
    match provider {
        "coverage" => "--no-coverage".to_string(),
        "dead_code" => "--no-dead-code".to_string(),
        "function_size" => "--no-function-size".to_string(),
        "unused_deps" => "--no-unused-deps".to_string(),
        other => format!("--no-{other}"),
    }
}

/// Returns at most `max_lines` trailing non-empty lines of stderr, bounded to at
/// most `max_chars` trailing characters.
pub fn stderr_tail(stderr: &str, max_lines: usize, max_chars: usize) -> String {
    let lines: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(max_lines);
    let joined = lines[start..].join("\n");
    let chars: Vec<char> = joined.chars().collect();
    let cstart = chars.len().saturating_sub(max_chars);
    chars[cstart..].iter().collect()
}

#[derive(Debug)]
pub enum ProviderOutput {
    Coverage(CoverageSummary),
    CoverageWithFiles(CoverageSummary, Vec<FileCoverage>),
    /// Single-pass full JSON result: summary, optional per-file rows, and per-line segment hits
    /// (`None` when the tool emitted no non-empty segments, e.g. a summary-only custom stub).
    CoverageDetailed {
        summary: CoverageSummary,
        files: Option<Vec<FileCoverage>>,
        line_hits: Option<coverage::LineHitMap>,
    },
    DeadCode(Vec<DeadCodeItem>),
    FunctionSizes(Vec<FunctionMetric>),
    UnusedDeps(Vec<UnusedDependency>),
}

/// Returns true when an inherited environment would cause nested cargo commands to
/// invoke cargo-llvm-cov recursively as a rustc wrapper.
pub fn needs_llvm_cov_sanitize(cargo_llvm_cov: bool, rustc_wrapper: Option<&str>) -> bool {
    cargo_llvm_cov || rustc_wrapper.is_some_and(|w| w.contains("cargo-llvm-cov"))
}

fn remove_llvm_cov_env(cmd: &mut std::process::Command) {
    for key in [
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "CARGO_LLVM_COV",
        "CARGO_LLVM_COV_TARGET_DIR",
        "LLVM_PROFILE_FILE",
    ] {
        cmd.env_remove(key);
    }
}

/// Prevent infinite recursion when rustmetrics (or a provider) runs inside an outer
/// `cargo llvm-cov` test process, which exports RUSTC_WRAPPER=cargo-llvm-cov.
pub fn sanitize_nested_coverage_env(cmd: &mut std::process::Command) {
    let in_cov = std::env::var_os("CARGO_LLVM_COV").is_some();
    let wrapper = std::env::var("RUSTC_WRAPPER").ok();
    if needs_llvm_cov_sanitize(in_cov, wrapper.as_deref()) {
        remove_llvm_cov_env(cmd);
    }
}

pub trait MetricProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn collect(&self, crate_root: &Path) -> Result<ProviderOutput, MetricError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct DummyProvider;

    impl MetricProvider for DummyProvider {
        fn name(&self) -> &'static str {
            "dummy"
        }

        fn collect(&self, _crate_root: &Path) -> Result<ProviderOutput, MetricError> {
            Ok(ProviderOutput::Coverage(CoverageSummary {
                line_rate: 1.0,
                branch_rate: None,
                function_rate: None,
                lines_covered: 1,
                lines_total: 1,
            }))
        }
    }

    #[test]
    fn llvm_cov_sanitize_predicate_detects_nested_wrapper() {
        assert!(needs_llvm_cov_sanitize(true, None));
        assert!(needs_llvm_cov_sanitize(
            false,
            Some("/root/.cargo/bin/cargo-llvm-cov")
        ));
        assert!(!needs_llvm_cov_sanitize(false, Some("sccache")));
        assert!(!needs_llvm_cov_sanitize(false, None));
    }

    #[test]
    fn remove_llvm_cov_env_clears_wrapper_keys_on_command() {
        let mut cmd = std::process::Command::new("cargo");
        cmd.env("RUSTC_WRAPPER", "/x/cargo-llvm-cov")
            .env("CARGO_LLVM_COV", "1")
            .env("LLVM_PROFILE_FILE", "/tmp/x.profraw")
            .env("KEEP_ME", "1");
        remove_llvm_cov_env(&mut cmd);
        let map: std::collections::HashMap<_, _> = cmd.get_envs().collect();
        for key in ["RUSTC_WRAPPER", "CARGO_LLVM_COV", "LLVM_PROFILE_FILE"] {
            let entry = map.get(std::ffi::OsStr::new(key));
            assert!(
                matches!(entry, None | Some(None)),
                "{key} should be removed: {entry:?}"
            );
        }
        assert_eq!(
            map.get(std::ffi::OsStr::new("KEEP_ME")).copied().flatten(),
            Some(std::ffi::OsStr::new("1"))
        );
    }

    #[test]
    fn metric_provider_trait_can_be_implemented() {
        let provider = DummyProvider;
        assert_eq!(provider.name(), "dummy");

        let output = provider.collect(Path::new("/tmp/dummy")).unwrap();
        match output {
            ProviderOutput::Coverage(summary) => {
                assert!((summary.line_rate - 1.0).abs() < f64::EPSILON);
            }
            _ => panic!("expected coverage output"),
        }
    }

    #[test]
    fn command_failed_error_formats_correctly() {
        let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "no such file");
        let err = MetricError::CommandFailed {
            command: "cargo".into(),
            source: io_err,
        };
        let msg = err.to_string();
        assert!(msg.contains("command `cargo` failed"));
        assert!(msg.contains("no such file"));
    }

    #[test]
    fn command_exit_error_formats_correctly() {
        let err = MetricError::CommandExit {
            command: "cargo".into(),
            status: 101,
            stderr: "build failed".into(),
        };
        let msg = err.to_string();
        assert!(msg.contains("command `cargo` exited with status 101"));
        assert!(msg.contains("build failed"));
    }

    #[test]
    fn parse_error_formats_correctly() {
        let err = MetricError::ParseError {
            provider: "coverage".into(),
            source: anyhow::anyhow!("invalid JSON"),
        };
        let msg = err.to_string();
        assert!(msg.contains("failed to parse coverage output"));
        assert!(msg.contains("invalid JSON"));
    }

    #[test]
    fn tool_not_found_error_formats_correctly() {
        let err = MetricError::ToolNotFound {
            tool: "llvm-cov".into(),
        };
        assert_eq!(err.to_string(), "tool `llvm-cov` is not installed");
    }

    #[test]
    fn remediation_differs_for_missing_binary_exit_and_parse() {
        let missing = MetricError::ToolNotFound {
            tool: "cargo-machete".into(),
        };
        let exit = MetricError::CommandExit {
            command: "cargo check".into(),
            status: 101,
            stderr: "error[E0308]: mismatched types".into(),
        };
        let parse = MetricError::ParseError {
            provider: "coverage".into(),
            source: anyhow::anyhow!("expected value at line 1 column 1"),
        };
        let r_missing = missing.remediation("unused_deps");
        let r_exit = exit.remediation("dead_code");
        let r_parse = parse.remediation("coverage");
        assert!(r_missing.contains("cargo install cargo-machete --locked"));
        assert!(r_missing.contains("--no-unused-deps"));
        assert!(r_exit.contains("cargo check --workspace --all-targets"));
        assert!(r_exit.contains("--no-dead-code"));
        assert!(r_parse.contains("JSON"));
        assert!(r_parse.contains("--no-coverage"));
        assert_ne!(missing.kind(), exit.kind());
        assert_ne!(exit.kind(), parse.kind());
        assert_eq!(missing.kind(), "tool_not_found");
        assert_eq!(exit.kind(), "execution_failed");
        assert_eq!(parse.kind(), "parse_failed");
    }

    #[test]
    fn parse_error_tool_label_prefers_tool_command_name() {
        let cov_parse = MetricError::ParseError {
            provider: "coverage".into(),
            source: anyhow::anyhow!("bad json"),
        };
        assert_eq!(cov_parse.tool_label(), "cargo-llvm-cov");
        let deps_parse = MetricError::ParseError {
            provider: "unused_deps".into(),
            source: anyhow::anyhow!("bad json"),
        };
        assert_eq!(deps_parse.tool_label(), "cargo-machete");
        let dead_missing = MetricError::ToolNotFound {
            tool: "cargo".into(),
        };
        assert!(dead_missing
            .remediation("dead_code")
            .contains("--no-dead-code"));
    }

    #[test]
    fn command_exit_summary_keeps_only_last_20_lines_bounded() {
        let stderr: String = (1..=200)
            .map(|i| format!("line-{i:03} {}\n", "x".repeat(40)))
            .collect();
        let err = MetricError::CommandExit {
            command: "cargo-llvm-cov".into(),
            status: 101,
            stderr,
        };
        let summary = err.summary();
        assert!(
            summary.len() <= 2100,
            "summary must be bounded: {}",
            summary.len()
        );
        assert!(!summary.contains("line-180 "));
        assert!(summary.contains("line-181 "));
        assert!(summary.contains("line-200 "));
        assert_eq!(stderr_tail("a\nb\nc\n", 2, 100), "b\nc");
        assert_eq!(stderr_tail("abcdefghij", 5, 4), "ghij");
    }

    #[test]
    fn provider_output_coverage_round_trips_via_model() {
        let summary = CoverageSummary {
            line_rate: 0.5,
            branch_rate: Some(0.25),
            function_rate: Some(0.75),
            lines_covered: 10,
            lines_total: 20,
        };
        let output = ProviderOutput::Coverage(summary.clone());

        match output {
            ProviderOutput::Coverage(parsed) => {
                assert!((parsed.line_rate - summary.line_rate).abs() < f64::EPSILON);
                assert_eq!(parsed.branch_rate, summary.branch_rate);
            }
            _ => panic!("expected coverage"),
        }
    }

    #[test]
    fn provider_output_dead_code_round_trips_via_model() {
        let items = vec![DeadCodeItem {
            file: PathBuf::from("src/lib.rs"),
            name: "dead".into(),
            item_kind: "fn".into(),
            line: 3,
            column: 1,
        }];
        let output = ProviderOutput::DeadCode(items.clone());

        match output {
            ProviderOutput::DeadCode(parsed) => {
                assert_eq!(parsed.len(), 1);
                assert_eq!(parsed[0].name, "dead");
            }
            _ => panic!("expected dead code"),
        }
    }

    #[test]
    fn provider_output_function_sizes_round_trips_via_model() {
        let metrics = vec![FunctionMetric {
            file: PathBuf::from("src/lib.rs"),
            name: "big".into(),
            line_start: 1,
            line_end: 10,
            line_count: 10,
            statement_count: 7,
        }];
        let output = ProviderOutput::FunctionSizes(metrics.clone());

        match output {
            ProviderOutput::FunctionSizes(parsed) => {
                assert_eq!(parsed.len(), 1);
                assert_eq!(parsed[0].name, "big");
            }
            _ => panic!("expected function sizes"),
        }
    }
}
