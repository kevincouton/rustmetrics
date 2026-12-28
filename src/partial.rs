//! Partial-on-error (#42) policy helpers: structured `errors[]` construction,
//! unevaluated-gate filtering, stderr summaries, and fail-closed exit precedence.

use crate::config::{Config, ExitCodeMode, Thresholds};
use crate::errors::{apply_exit_mode, ExitError, DIFF_REMEDIATION};
use crate::model::ProviderErrorInfo;
use crate::providers::MetricError;
use std::collections::BTreeSet;

pub const KIND_TOOL_NOT_FOUND: &str = "tool_not_found";
pub const KIND_EXECUTION_FAILED: &str = "execution_failed";
pub const KIND_PARSE_FAILED: &str = "parse_failed";
pub const KIND_TIMEOUT: &str = "timeout";

/// Map a provider's `name()` to the canonical metric/provider key used in config
/// and `errors[].provider` (`coverage`, `dead_code`, `function_size`, `unused_deps`).
pub fn canonical_provider_name(name: &str) -> &str {
    match name {
        "coverage" | "dead_code" | "function_size" | "unused_deps" => name,
        _ if name.contains("coverage") => "coverage",
        _ if name.contains("dead") => "dead_code",
        _ if name.contains("function") => "function_size",
        _ if name.contains("unused") || name.contains("machete") => "unused_deps",
        other => other,
    }
}

/// Configured thresholds that depend on the given provider's metrics. Only
/// thresholds explicitly set (non-`None`) in `[thresholds]` are listed.
pub fn affected_thresholds(provider_key: &str, config: &Config) -> Vec<String> {
    affected_thresholds_for(&config.thresholds, provider_key)
}

/// Same as `affected_thresholds` but for an arbitrary effective `Thresholds` snapshot
/// (used by per-member workspace gates with `[[overrides]]`).
pub fn affected_thresholds_for(t: &Thresholds, provider_key: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut push_if = |name: &str, enabled: bool| {
        if enabled {
            keys.push(name.to_string());
        }
    };
    match provider_key {
        "coverage" => {
            push_if("min_line_coverage", t.min_line_coverage.is_some());
            push_if("min_branch_coverage", t.min_branch_coverage.is_some());
            push_if("min_function_coverage", t.min_function_coverage.is_some());
        }
        "dead_code" => push_if("max_dead_code_items", t.max_dead_code_items.is_some()),
        "function_size" => {
            push_if("max_function_lines", t.max_function_lines.is_some());
            push_if(
                "max_function_statements",
                t.max_function_statements.is_some(),
            );
        }
        "unused_deps" => push_if("max_unused_deps", t.max_unused_deps.is_some()),
        _ => {}
    }
    keys
}

/// Configured thresholds affected when diff-coverage collection fails.
pub fn diff_affected_thresholds(config: &Config) -> Vec<String> {
    diff_affected_thresholds_for(&config.thresholds)
}

/// `min_diff_coverage` presence from an effective `Thresholds` snapshot.
pub fn diff_affected_thresholds_for(t: &Thresholds) -> Vec<String> {
    if t.min_diff_coverage.is_some() {
        vec!["min_diff_coverage".to_string()]
    } else {
        Vec::new()
    }
}

pub fn from_metric_error(
    provider_name: &str,
    err: &MetricError,
    config: &Config,
) -> ProviderErrorInfo {
    let key = canonical_provider_name(provider_name);
    ProviderErrorInfo {
        provider: key.to_string(),
        kind: err.kind().to_string(),
        tool: err.tool_label(),
        message: err.summary(),
        remediation: err.remediation(key),
        affected_thresholds: affected_thresholds(key, config),
    }
}

pub fn from_diff_error(detail: &str, config: &Config) -> ProviderErrorInfo {
    let is_git = detail.contains("git diff") || detail.contains("git rev-parse");
    let tool = if detail.contains("--coverage-report") {
        "coverage artifact"
    } else if is_git {
        "git"
    } else {
        "cargo llvm-cov --lcov"
    };
    ProviderErrorInfo {
        provider: "coverage".to_string(),
        kind: KIND_EXECUTION_FAILED.to_string(),
        tool: tool.to_string(),
        message: detail.chars().take(2000).collect(),
        remediation: DIFF_REMEDIATION.to_string(),
        affected_thresholds: diff_affected_thresholds(config),
    }
}

pub fn unevaluated_set(errors: &[ProviderErrorInfo]) -> BTreeSet<String> {
    errors
        .iter()
        .flat_map(|e| e.affected_thresholds.iter().cloned())
        .collect()
}

/// Clone `config.thresholds` with unevaluated gates cleared so failed providers
/// never evaluate missing/empty data as a pass (and never emit `None` fail-closed
/// violations that would mask provider exit code 3 with exit code 1).
pub fn thresholds_excluding(config: &Config, unevaluated: &BTreeSet<String>) -> Thresholds {
    thresholds_value_excluding(&config.thresholds, unevaluated)
}

/// Clear unevaluated gate fields on an arbitrary `Thresholds` value.
pub fn thresholds_value_excluding(base: &Thresholds, unevaluated: &BTreeSet<String>) -> Thresholds {
    let mut t = base.clone();
    for key in unevaluated {
        match key.as_str() {
            "min_line_coverage" => t.min_line_coverage = None,
            "min_branch_coverage" => t.min_branch_coverage = None,
            "min_function_coverage" => t.min_function_coverage = None,
            "min_diff_coverage" => t.min_diff_coverage = None,
            "max_function_lines" => t.max_function_lines = None,
            "max_function_statements" => t.max_function_statements = None,
            "max_dead_code_items" => t.max_dead_code_items = None,
            "max_unused_deps" => t.max_unused_deps = None,
            _ => {}
        }
    }
    t
}

pub fn has_timeout(errors: &[ProviderErrorInfo]) -> bool {
    errors.iter().any(|e| e.kind == KIND_TIMEOUT)
}

/// True when `report.errors` records a failure for the given canonical provider key.
pub fn provider_failed(report: &crate::model::Report, provider_key: &str) -> bool {
    report.errors.iter().any(|e| e.provider == provider_key)
}

/// Partial-mode exit-code precedence (standard mode, before `mode` remapping):
/// 1. Config/CLI errors never reach here — they exit `2` before providers run.
/// 2. Measured threshold violation (or #27 fail-closed gate violation on a
///    succeeded metric) present -> `1`.
/// 3. Timeout failure with no threshold violation -> `4` (never swallowed by fail-open).
/// 4. Provider/tool failure with no violation and no timeout -> `3`, unless
///    `partial_on_error_fail_open = true` -> `0` (loud stderr warning, never default).
///
/// Finally `legacy` mode maps any non-zero code to `1` via `apply_exit_mode`.
pub fn resolve_partial_exit_code(
    has_violations: bool,
    has_timeout: bool,
    fail_open: bool,
    mode: ExitCodeMode,
) -> i32 {
    let standard = if has_violations {
        1
    } else if has_timeout {
        4
    } else if fail_open {
        0
    } else {
        3
    };
    apply_exit_mode(standard, mode)
}

/// Pure process exit-code decision shared by `finish_run` and the `agent` result title.
/// For runs without `errors[]`, violations map to `1` and a clean pass to `0` (independent
/// of `ExitCodeMode` because `RunStatus::ThresholdViolations` exits `1` in `main.rs`).
pub fn report_exit_code(report: &crate::model::Report, fail_open: bool, mode: ExitCodeMode) -> i32 {
    if report.errors.is_empty() {
        return if report.threshold_violations.is_empty() {
            0
        } else {
            1
        };
    }
    resolve_partial_exit_code(
        !report.threshold_violations.is_empty(),
        has_timeout(&report.errors),
        fail_open,
        mode,
    )
}

/// Build the `ExitError` returned after emitting a partial report when exit is
/// non-zero and not a pure threshold-violation exit 1. Its `exit_code()` matches
/// `resolve_partial_exit_code` for non-violation cases in both standard/legacy.
pub fn partial_exit_error(errors: &[ProviderErrorInfo], mode: ExitCodeMode) -> ExitError {
    let providers: Vec<&str> = errors.iter().map(|e| e.provider.as_str()).collect();
    let message = format!(
        "partial run incomplete: {} provider error(s) ({}) left gates unevaluated",
        errors.len(),
        if providers.is_empty() {
            "unknown provider".to_string()
        } else {
            providers.join(", ")
        }
    );
    if has_timeout(errors) {
        ExitError::timeout(
            message,
            "raise the provider timeout or reduce parallel build load, then re-run; partial report already written",
        )
        .with_mode(mode)
    } else {
        let remediation = errors.first().map_or_else(
            || {
                "inspect provider configuration and tool installation, or re-run without --partial-on-error to fail fast"
                    .to_string()
            },
            |first| first.remediation.clone(),
        );
        ExitError::tool(message, &remediation).with_mode(mode)
    }
}

/// Print plain-text provider error summaries to stderr only (never stdout,
/// never GitHub `::error::` workflow commands outside `--annotate`).
pub fn emit_stderr_summary(errors: &[ProviderErrorInfo]) {
    for e in errors {
        eprintln!(
            "provider error ({}): {} [{}; tool: {}]",
            e.provider,
            e.message.replace('\n', " "),
            e.kind,
            e.tool
        );
        eprintln!("  remediation: {}", e.remediation);
        let unevaluated = if e.affected_thresholds.is_empty() {
            "(none configured)".to_string()
        } else {
            e.affected_thresholds.join(", ")
        };
        eprintln!("  unevaluated thresholds: {unevaluated}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProviderErrorInfo;

    fn sample_error(kind: &str) -> ProviderErrorInfo {
        ProviderErrorInfo {
            provider: "unused_deps".into(),
            kind: kind.into(),
            tool: "cargo-machete".into(),
            message: "boom".into(),
            remediation: "install cargo-machete".into(),
            affected_thresholds: vec!["max_unused_deps".into()],
        }
    }

    #[test]
    fn partial_exit_precedence_and_fail_open_and_legacy() {
        for mode in [ExitCodeMode::Standard, ExitCodeMode::Legacy] {
            assert_eq!(
                resolve_partial_exit_code(true, false, false, mode),
                apply_exit_mode(1, mode)
            );
            assert_eq!(
                resolve_partial_exit_code(true, true, true, mode),
                apply_exit_mode(1, mode)
            );
            assert_eq!(
                resolve_partial_exit_code(false, true, true, mode),
                apply_exit_mode(4, mode)
            );
            assert_eq!(
                resolve_partial_exit_code(false, false, false, mode),
                apply_exit_mode(3, mode)
            );
            assert_eq!(resolve_partial_exit_code(false, false, true, mode), 0);
        }
        let tool_errs = vec![sample_error(KIND_EXECUTION_FAILED)];
        let timeout_errs = vec![sample_error(KIND_TIMEOUT)];
        for mode in [ExitCodeMode::Standard, ExitCodeMode::Legacy] {
            assert_eq!(
                partial_exit_error(&tool_errs, mode).exit_code(),
                resolve_partial_exit_code(false, false, false, mode)
            );
            assert_eq!(
                partial_exit_error(&timeout_errs, mode).exit_code(),
                resolve_partial_exit_code(false, true, true, mode)
            );
        }
    }

    #[test]
    fn affected_thresholds_only_include_configured_gates() {
        let mut config = Config::default();
        config.thresholds.max_unused_deps = Some(0);
        config.thresholds.max_function_lines = None;
        config.thresholds.max_function_statements = Some(30);
        assert_eq!(
            affected_thresholds("unused_deps", &config),
            vec!["max_unused_deps".to_string()]
        );
        assert_eq!(
            affected_thresholds("function_size", &config),
            vec!["max_function_statements".to_string()]
        );
        assert!(affected_thresholds("coverage", &config) == vec!["min_line_coverage".to_string()]);
        assert_eq!(canonical_provider_name("mock-unused-deps"), "unused_deps");
    }

    #[test]
    fn unevaluated_thresholds_are_not_evaluated_from_empty_data() {
        let mut config = Config::default();
        config.thresholds.max_unused_deps = Some(0);
        config.thresholds.max_dead_code_items = Some(0);
        let errors = vec![sample_error(KIND_EXECUTION_FAILED)];
        let uneval = unevaluated_set(&errors);
        let filtered = thresholds_excluding(&config, &uneval);
        assert_eq!(filtered.max_unused_deps, None);
        assert_eq!(filtered.max_dead_code_items, Some(0));
        assert!(has_timeout(&[sample_error(KIND_TIMEOUT)]));
        assert!(!has_timeout(&errors));
        assert_ne!(KIND_TIMEOUT, KIND_EXECUTION_FAILED);
        assert_ne!(KIND_PARSE_FAILED, KIND_TOOL_NOT_FOUND);

        let missing = MetricError::ToolNotFound {
            tool: "cargo".into(),
        };
        let crashed = MetricError::CommandExit {
            command: "cargo".into(),
            status: 101,
            stderr: "boom".into(),
        };
        let unparsed = MetricError::ParseError {
            provider: "coverage".into(),
            source: anyhow::anyhow!("not json"),
        };
        assert_eq!(missing.kind(), KIND_TOOL_NOT_FOUND);
        assert_eq!(crashed.kind(), KIND_EXECUTION_FAILED);
        assert_eq!(unparsed.kind(), KIND_PARSE_FAILED);
        assert_eq!(unparsed.tool_label(), "cargo-llvm-cov");
    }

    #[test]
    fn partial_exit_error_on_empty_slice_does_not_panic() {
        let standard = partial_exit_error(&[], ExitCodeMode::Standard);
        assert_eq!(standard.exit_code(), 3);
        assert!(standard.remediation.is_some());
        let legacy = partial_exit_error(&[], ExitCodeMode::Legacy);
        assert_eq!(legacy.exit_code(), 1);
    }
}
