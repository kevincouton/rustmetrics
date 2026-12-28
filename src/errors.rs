use crate::config::{is_config_error, ExitCodeMode};
use crate::providers::MetricError;
use thiserror::Error;

/// Category of non-violation failure in the v0.3 exit-code taxonomy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorClass {
    /// CLI argument or TOML configuration error -> exit 2 in standard mode.
    Config,
    /// External tool / provider / git execution failure -> exit 3.
    Tool,
    /// Provider timeout exceeded -> exit 4.
    Timeout,
}

impl ErrorClass {
    pub const fn base_exit_code(self) -> i32 {
        match self {
            Self::Config => 2,
            Self::Tool => 3,
            Self::Timeout => 4,
        }
    }
}

/// Maps a non-zero standard exit code to the configured exit-code mode.
/// `legacy` maps every non-zero failure to `1`; `0` is never remapped.
pub const fn apply_exit_mode(code: i32, mode: ExitCodeMode) -> i32 {
    if code == 0 {
        return 0;
    }
    match mode {
        ExitCodeMode::Standard => code,
        ExitCodeMode::Legacy => 1,
    }
}

/// Structured error carrying error class, exit-code mode, and agent remediation hint.
/// The process exit code is computed solely from `(class, mode)` via `exit_code()`.
/// Exit 1 is reserved exclusively for `RunStatus::ThresholdViolations` in standard mode.
#[derive(Debug, Clone, Error)]
#[error("{message}")]
pub struct ExitError {
    pub class: ErrorClass,
    pub mode: ExitCodeMode,
    pub message: String,
    pub remediation: Option<String>,
}

impl ExitError {
    pub fn new(class: ErrorClass, message: impl Into<String>, remediation: &str) -> Self {
        Self {
            class,
            mode: ExitCodeMode::Standard,
            message: message.into(),
            remediation: Some(remediation.to_string()),
        }
    }

    pub fn config(message: impl Into<String>, remediation: &str) -> Self {
        Self::new(ErrorClass::Config, message, remediation)
    }

    pub fn tool(message: impl Into<String>, remediation: &str) -> Self {
        Self::new(ErrorClass::Tool, message, remediation)
    }

    pub fn timeout(message: impl Into<String>, remediation: &str) -> Self {
        Self::new(ErrorClass::Timeout, message, remediation)
    }

    pub fn with_mode(mut self, mode: ExitCodeMode) -> Self {
        self.mode = mode;
        self
    }

    pub const fn exit_code(&self) -> i32 {
        apply_exit_mode(self.class.base_exit_code(), self.mode)
    }
}

pub const TIMEOUT_REMEDIATION: &str =
    "increase provider `timeout_secs` in rustmetrics.toml or pass `--timeout <SECONDS>` (`--timeout 0` disables the timeout), or investigate a hung test/command";
pub const CONFIG_REMEDIATION: &str =
    "fix rustmetrics.toml or CLI flags (run `rustmetrics --check-config` to validate config only)";
pub const DIFF_REMEDIATION: &str = "verify the git ref exists (git fetch origin, git rev-parse --verify <ref>) and cargo-llvm-cov works, or unset --diff-base / diff_base";

/// Fallback exit-code lookup when an `anyhow::Error` escapes `run` without explicit wrapping.
/// Unknown execution errors default to `3` (environment/tool), never `1` (code-fix loop).
pub fn exit_code_of_error(err: &anyhow::Error) -> i32 {
    if let Some(exit_err) = err.downcast_ref::<ExitError>() {
        return exit_err.exit_code();
    }
    if is_config_error(err) {
        return 2;
    }
    if err.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<MetricError>(),
            Some(MetricError::Timeout { .. })
        )
    }) {
        return ErrorClass::Timeout.base_exit_code();
    }
    3
}

/// Pure exit-code decision shared with `--partial-on-error` (implemented in #42 via
/// `partial::resolve_partial_exit_code`, which adds fail-open and timeout-4 priority).
///
/// Precedence rule (issue #37): if any configured threshold failed -> `1` first;
/// otherwise if a provider/tool/timeout failure left a gate unevaluated -> that
/// `ExitError`'s own `exit_code()` (never `0`); otherwise `0`. Passing `Standard`
/// as `mode` preserves `failure.exit_code()` exactly; `Legacy` maps any non-zero
/// result to `1`.
pub fn resolve_run_exit_code(
    has_threshold_violations: bool,
    failure: Option<&ExitError>,
    mode: ExitCodeMode,
) -> i32 {
    if has_threshold_violations {
        return apply_exit_mode(1, mode);
    }
    match failure {
        Some(err) => apply_exit_mode(err.exit_code(), mode),
        None => 0,
    }
}

pub fn remediation_for_provider(provider_name: &str) -> &'static str {
    match provider_name {
        "coverage" => {
            "install cargo-llvm-cov and llvm-tools-preview so tests run, or pass --no-coverage / set [providers.coverage] enabled = false (skip removes line gates)"
        }
        "unused_deps" => {
            "install cargo-machete (cargo install --locked cargo-machete), or pass --no-unused-deps / set [providers.unused_deps] enabled = false"
        }
        "dead_code" => {
            "verify `cargo check` succeeds on this crate/toolchain, or pass --no-dead-code to skip dead-code checks"
        }
        _ => "check the provider's tool installation and configuration, or disable the failing provider",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigError;
    use crate::providers::MetricError;

    #[test]
    fn exit_code_and_resolve_run_exit_code_never_disagree() {
        let errors = [
            ExitError::config("c", "fix config"),
            ExitError::tool("t", "install tool"),
            ExitError::timeout("to", "raise timeout"),
        ];
        for err in errors {
            for mode in [ExitCodeMode::Standard, ExitCodeMode::Legacy] {
                let adjusted = err.clone().with_mode(mode);
                assert_eq!(
                    adjusted.exit_code(),
                    resolve_run_exit_code(false, Some(&adjusted), ExitCodeMode::Standard),
                    "single source of truth for {:?} + {:?}",
                    adjusted.class,
                    mode
                );
            }
        }
    }

    #[test]
    fn timeout_variant_maps_to_4_standard_and_1_legacy() {
        let timeout = ExitError::timeout("coverage timed out after 120s", "increase timeout_secs");
        assert_eq!(timeout.class.base_exit_code(), 4);
        assert_eq!(timeout.exit_code(), 4);
        let legacy = timeout.with_mode(ExitCodeMode::Legacy);
        assert_eq!(legacy.exit_code(), 1);
        assert_eq!(legacy.class, ErrorClass::Timeout);
    }

    #[test]
    fn apply_exit_mode_remaps_only_non_zero_in_legacy() {
        for code in [1, 2, 3, 4, 42] {
            assert_eq!(apply_exit_mode(code, ExitCodeMode::Legacy), 1);
            assert_eq!(apply_exit_mode(code, ExitCodeMode::Standard), code);
        }
        assert_eq!(apply_exit_mode(0, ExitCodeMode::Legacy), 0);
    }

    #[test]
    fn precedence_threshold_violations_beat_provider_errors_and_legacy_maps_all() {
        let tool_err = ExitError::tool("machete missing", "install machete");
        let timeout_err = ExitError::timeout("timed out", "raise timeout");
        assert_eq!(
            resolve_run_exit_code(false, None, ExitCodeMode::Standard),
            0
        );
        assert_eq!(resolve_run_exit_code(true, None, ExitCodeMode::Standard), 1);
        assert_eq!(
            resolve_run_exit_code(false, Some(&tool_err), ExitCodeMode::Standard),
            3
        );
        assert_eq!(
            resolve_run_exit_code(false, Some(&timeout_err), ExitCodeMode::Standard),
            4
        );
        assert_eq!(
            resolve_run_exit_code(true, Some(&tool_err), ExitCodeMode::Standard),
            1
        );
        assert_eq!(
            resolve_run_exit_code(true, Some(&tool_err), ExitCodeMode::Legacy),
            1
        );
        assert_eq!(resolve_run_exit_code(false, None, ExitCodeMode::Legacy), 0);
    }

    #[test]
    fn fallback_classification_distinguishes_config_tool_and_unknown() {
        let cfg_err: anyhow::Error =
            anyhow::Error::new(ConfigError("bad toml".into())).context("loading config");
        assert_eq!(exit_code_of_error(&cfg_err), 2);

        let metric_err: anyhow::Error = anyhow::Error::new(MetricError::ToolNotFound {
            tool: "cargo-machete".into(),
        })
        .context("provider failed");
        assert_eq!(exit_code_of_error(&metric_err), 3);

        let timeout_err: anyhow::Error = anyhow::Error::new(MetricError::Timeout {
            provider: "coverage".into(),
            timeout_secs: 5,
        })
        .context("diff coverage failed");
        assert_eq!(exit_code_of_error(&timeout_err), 4);

        assert_eq!(exit_code_of_error(&anyhow::anyhow!("mystery")), 3);

        let explicit = anyhow::Error::new(
            ExitError::config("bad format", CONFIG_REMEDIATION).with_mode(ExitCodeMode::Legacy),
        );
        assert_eq!(exit_code_of_error(&explicit), 1);
    }
}
