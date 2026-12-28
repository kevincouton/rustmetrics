mod strict;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
#[error("{0}")]
pub struct ConfigError(pub String);

pub fn is_config_error(err: &anyhow::Error) -> bool {
    err.downcast_ref::<ConfigError>().is_some()
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "lowercase")]
pub enum ExitCodeMode {
    /// New taxonomy: 0 pass, 1 violations, 2 config/CLI, 3 tool, 4 timeout.
    #[default]
    #[value(name = "standard")]
    Standard,
    /// Legacy compatibility: every non-zero run failure exits 1.
    #[value(name = "legacy")]
    Legacy,
}

/// Base semantics for diff coverage (`git diff <base>` vs `merge-base` commit).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub enum DiffMode {
    /// Two-dot `git diff <base>` comparing `<base>` commit to the working tree (default).
    #[default]
    #[value(name = "working-tree")]
    WorkingTree,
    /// `git diff <merge-base-sha>` where `<merge-base-sha>` is `git merge-base <base> HEAD`.
    #[value(name = "merge-base")]
    MergeBase,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(deny_unknown_fields)]
pub struct ExitCodesConfig {
    pub mode: ExitCodeMode,
}

/// Default per-provider command timeout in seconds (10 minutes).
pub const DEFAULT_TIMEOUT_SECS: u64 = 600;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct CoverageProviderConfig {
    pub enabled: bool,
    #[serde(default = "default_coverage_command")]
    pub command: String,
    /// Structured argv replacing program + `cargo llvm-cov` prefix (mutually exclusive with non-default `command`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_argv: Option<Vec<String>>,
    /// Extra discrete argv elements appended before `--` (never shell-split; a literal `"--"` starts verbatim test-runner args after `--`).
    #[serde(default)]
    pub extra_args: Vec<String>,
    /// Per-provider command timeout in seconds; `0` disables the timeout.
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    /// Measure branch coverage via `cargo llvm-cov --branch` (default: true).
    #[serde(default = "default_branch")]
    pub branch: bool,
    /// Populate per-file coverage (`file_coverage`) from the single llvm-cov JSON run.
    #[serde(default)]
    pub per_file: bool,
    /// Include `uncovered_lines` in `file_coverage` (auto-enables `per_file`).
    #[serde(default)]
    pub uncovered_lines: bool,
    /// Minimum executable lines for lowest-coverage file rankings (default: 10).
    #[serde(default = "default_min_lines_for_lowest")]
    pub min_lines_for_lowest: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct DeadCodeProviderConfig {
    pub enabled: bool,
    #[serde(default = "default_dead_code_rustflags")]
    pub rustflags: String,
    /// Structured argv replacing `["cargo", "check"]` prefix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_argv: Option<Vec<String>>,
    /// Extra discrete argv elements appended to `cargo check` last.
    #[serde(default)]
    pub extra_args: Vec<String>,
    /// Per-provider command timeout in seconds; `0` disables the timeout.
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct FunctionSizeProviderConfig {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct UnusedDepsProviderConfig {
    pub enabled: bool,
    #[serde(default = "default_machete_command")]
    pub command: String,
    /// Structured argv replacing program prefix (e.g. `["cargo", "machete"]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_argv: Option<Vec<String>>,
    /// Extra discrete argv elements passed before the `.` path argument.
    #[serde(default)]
    pub extra_args: Vec<String>,
    /// Per-provider command timeout in seconds; `0` disables the timeout.
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(deny_unknown_fields)]
pub struct CargoConfig {
    /// Pass `--offline` to `cargo llvm-cov` / `cargo check` and set `CARGO_NET_OFFLINE=true`.
    pub offline: bool,
    /// Pass `--frozen` to `cargo llvm-cov` / `cargo check` and set `CARGO_NET_OFFLINE=true` (supersedes `offline`).
    pub frozen: bool,
    /// Extra discrete flags passed to `cargo llvm-cov` / `cargo check` after rustmetrics flags
    /// (before `--` by default; a literal `"--"` starts verbatim test-runner args after `--`).
    pub extra_args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ProvidersConfig {
    #[serde(default = "default_coverage")]
    pub coverage: CoverageProviderConfig,
    #[serde(default = "default_dead_code")]
    pub dead_code: DeadCodeProviderConfig,
    #[serde(default = "default_function_size")]
    pub function_size: FunctionSizeProviderConfig,
    #[serde(default = "default_unused_deps")]
    pub unused_deps: UnusedDepsProviderConfig,
}

fn default_coverage_command() -> String {
    "cargo-llvm-cov".to_string()
}

fn default_timeout_secs() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

fn default_branch() -> bool {
    true
}

fn default_strict_config() -> bool {
    true
}

fn default_dead_code_rustflags() -> String {
    "-W dead_code".to_string()
}

fn default_min_lines_for_lowest() -> usize {
    crate::model::DEFAULT_MIN_LINES_FOR_LOWEST
}

fn default_coverage() -> CoverageProviderConfig {
    CoverageProviderConfig {
        enabled: true,
        command: default_coverage_command(),
        command_argv: None,
        extra_args: Vec::new(),
        timeout_secs: default_timeout_secs(),
        branch: default_branch(),
        per_file: false,
        uncovered_lines: false,
        min_lines_for_lowest: default_min_lines_for_lowest(),
    }
}

fn default_dead_code() -> DeadCodeProviderConfig {
    DeadCodeProviderConfig {
        enabled: true,
        rustflags: default_dead_code_rustflags(),
        command_argv: None,
        extra_args: Vec::new(),
        timeout_secs: default_timeout_secs(),
    }
}

fn default_machete_command() -> String {
    "cargo-machete".to_string()
}

fn default_unused_deps() -> UnusedDepsProviderConfig {
    UnusedDepsProviderConfig {
        enabled: false,
        command: default_machete_command(),
        command_argv: None,
        extra_args: Vec::new(),
        timeout_secs: default_timeout_secs(),
    }
}

fn default_function_size() -> FunctionSizeProviderConfig {
    FunctionSizeProviderConfig { enabled: true }
}

impl Default for ProvidersConfig {
    fn default() -> Self {
        Self {
            coverage: default_coverage(),
            dead_code: default_dead_code(),
            function_size: default_function_size(),
            unused_deps: default_unused_deps(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(deny_unknown_fields)]
pub struct Thresholds {
    pub min_line_coverage: Option<f64>,
    pub max_function_lines: Option<usize>,
    pub max_dead_code_items: Option<usize>,
    pub min_branch_coverage: Option<f64>,
    pub min_function_coverage: Option<f64>,
    pub max_function_statements: Option<usize>,
    pub max_unused_deps: Option<usize>,
    pub min_diff_coverage: Option<f64>,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            min_line_coverage: Some(0.80),
            max_function_lines: Some(100),
            max_dead_code_items: Some(0),
            min_branch_coverage: None,
            min_function_coverage: None,
            max_function_statements: None,
            max_unused_deps: None,
            min_diff_coverage: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(deny_unknown_fields)]
pub struct GovernanceConfig {
    /// Base git ref whose config is used to detect gate loosening (None = off).
    pub verify_against: Option<String>,
    /// Allow loosening gates without emitting `gate_loosened` violations.
    pub allow_relax: bool,
    /// Dotted or short threshold/provider keys to protect; unset or empty = protect all.
    /// Non-empty entries are validated (unknown entries fail config validation).
    pub protected_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(deny_unknown_fields)]
pub struct RunnerConfig {
    /// Continue running other providers when one fails, recording report.errors.
    pub partial_on_error: bool,
    /// Loud opt-in: exit 0 on non-timeout provider failure with no violations (never default).
    pub partial_on_error_fail_open: bool,
    /// Run metric providers concurrently on scoped threads (results folded in registration order).
    pub parallel_providers: bool,
}

/// Ordered per-member threshold override rule (`[[overrides]]`).
///
/// Exactly one of `match` (POSIX manifest-dir glob relative to workspace root) or `package`
/// (exact Cargo package name) must be set. Listed threshold fields replace root `[thresholds]`;
/// unlisted fields inherit the root value. Rules are evaluated in document order: first match wins.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(deny_unknown_fields)]
pub struct OverrideConfig {
    /// Glob matched against workspace-member manifest dir relative to workspace root (POSIX, `"."` for root package).
    pub r#match: Option<String>,
    /// Exact Cargo package name matched instead of `match` (mutually exclusive with `match`).
    pub package: Option<String>,
    pub min_line_coverage: Option<f64>,
    pub max_function_lines: Option<usize>,
    pub max_dead_code_items: Option<usize>,
    pub min_branch_coverage: Option<f64>,
    pub min_function_coverage: Option<f64>,
    pub max_function_statements: Option<usize>,
    pub max_unused_deps: Option<usize>,
    pub min_diff_coverage: Option<f64>,
}

impl OverrideConfig {
    /// Apply listed threshold fields on top of `base` (`match`/`package` ignored).
    pub fn effective_thresholds(&self, base: &Thresholds) -> Thresholds {
        let mut t = base.clone();
        macro_rules! apply {
            ($($field:ident),* $(,)?) => {
                $(if self.$field.is_some() {
                    t.$field = self.$field;
                })*
            };
        }
        apply!(
            min_line_coverage,
            max_function_lines,
            max_dead_code_items,
            min_branch_coverage,
            min_function_coverage,
            max_function_statements,
            max_unused_deps,
            min_diff_coverage,
        );
        t
    }

    fn matches_member(&self, package_name: &str, manifest_dir: &str) -> bool {
        if let Some(pkg) = self.package.as_deref() {
            return pkg == package_name;
        }
        if let Some(glob) = self.r#match.as_deref() {
            return crate::runner::glob_match(glob, manifest_dir);
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(deny_unknown_fields)]
pub struct Config {
    /// Reject unknown TOML keys (default: true). Setting false is deprecated.
    #[serde(default = "default_strict_config")]
    pub strict_config: bool,
    pub diff_base: Option<String>,
    #[serde(default)]
    pub diff_mode: DiffMode,
    #[serde(default)]
    pub include_untracked: bool,
    pub providers: ProvidersConfig,
    pub thresholds: Thresholds,
    pub exit_codes: ExitCodesConfig,
    pub cargo: CargoConfig,
    pub runner: RunnerConfig,
    pub governance: GovernanceConfig,
    /// Ordered per-member overrides; first matching rule wins (document order).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<OverrideConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            strict_config: true,
            diff_base: None,
            diff_mode: DiffMode::default(),
            include_untracked: false,
            providers: ProvidersConfig::default(),
            thresholds: Thresholds::default(),
            exit_codes: ExitCodesConfig::default(),
            cargo: CargoConfig::default(),
            runner: RunnerConfig::default(),
            governance: GovernanceConfig::default(),
            overrides: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub config: Config,
    pub source: Option<PathBuf>,
}

impl Config {
    pub fn load(path: Option<&Path>) -> Result<Self> {
        Ok(Self::load_for_root_with_strict(path, Path::new("."), None)?.config)
    }

    pub fn load_for_root(path: Option<&Path>, crate_root: &Path) -> Result<Self> {
        Ok(Self::load_for_root_with_strict(path, crate_root, None)?.config)
    }

    pub fn load_for_root_with_strict(
        path: Option<&Path>,
        crate_root: &Path,
        strict_override: Option<bool>,
    ) -> Result<LoadedConfig> {
        Self::load_for_root_with_strict_quiet(path, crate_root, strict_override, false)
    }

    pub fn load_for_root_with_strict_quiet(
        path: Option<&Path>,
        crate_root: &Path,
        strict_override: Option<bool>,
        quiet: bool,
    ) -> Result<LoadedConfig> {
        if let Some(path) = path {
            return Self::from_file(path, strict_override, quiet)
                .map(|(config, source)| LoadedConfig {
                    config,
                    source: Some(source),
                })
                .map_err(anyhow::Error::new);
        }

        for candidate in default_config_candidates(crate_root) {
            if candidate.is_file() {
                return Self::from_file(&candidate, strict_override, quiet)
                    .map(|(config, source)| LoadedConfig {
                        config,
                        source: Some(source),
                    })
                    .map_err(anyhow::Error::new);
            }
        }

        Ok(LoadedConfig {
            config: Config::default(),
            source: None,
        })
    }

    pub fn from_toml_str(text: &str) -> Result<Self> {
        Self::from_toml_str_with_strict(text, None)
    }

    pub fn from_toml_str_with_strict(text: &str, strict_override: Option<bool>) -> Result<Self> {
        parse_str(text, "<inline config>", strict_override, false).map_err(anyhow::Error::new)
    }

    pub fn validate(&self) -> std::result::Result<(), ConfigError> {
        if self.thresholds.min_branch_coverage.is_some() && !self.providers.coverage.branch {
            return Err(ConfigError(
                "`min_branch_coverage` is set but `[providers.coverage].branch` is disabled — enable `branch = true`".to_string(),
            ));
        }
        if self.diff_base.is_some() && !self.providers.coverage.enabled {
            return Err(ConfigError(
                "`diff_base` is set but `[providers.coverage].enabled` is false — enable coverage or unset `diff_base`".to_string(),
            ));
        }
        for (key, value) in [
            ("min_line_coverage", self.thresholds.min_line_coverage),
            ("min_branch_coverage", self.thresholds.min_branch_coverage),
            (
                "min_function_coverage",
                self.thresholds.min_function_coverage,
            ),
            ("min_diff_coverage", self.thresholds.min_diff_coverage),
        ] {
            if let Some(rate) = value {
                if !(0.0..=1.0).contains(&rate) {
                    return Err(ConfigError(format!(
                        "threshold `{key}` must be between 0.0 and 1.0 inclusive, got {rate}"
                    )));
                }
            }
        }
        validate_exec_spec(
            "providers.coverage",
            &self.providers.coverage.command,
            &default_coverage_command(),
            &self.providers.coverage.command_argv,
        )?;
        validate_exec_spec(
            "providers.unused_deps",
            &self.providers.unused_deps.command,
            &default_machete_command(),
            &self.providers.unused_deps.command_argv,
        )?;
        validate_command_argv(
            "providers.dead_code",
            &self.providers.dead_code.command_argv,
        )?;
        self.validate_protected_keys()?;
        self.validate_overrides()?;
        Ok(())
    }

    /// Effective thresholds for a workspace member (`manifest_dir` POSIX relative to workspace root).
    /// First matching `[[overrides]]` rule in document order wins; otherwise root `thresholds`.
    pub fn effective_thresholds_for(&self, package_name: &str, manifest_dir: &str) -> Thresholds {
        let dir = if manifest_dir.is_empty() {
            "."
        } else {
            manifest_dir
        };
        self.overrides
            .iter()
            .find(|ov| ov.matches_member(package_name, dir))
            .map_or_else(
                || self.thresholds.clone(),
                |ov| ov.effective_thresholds(&self.thresholds),
            )
    }

    fn validate_overrides(&self) -> std::result::Result<(), ConfigError> {
        for (idx, ov) in self.overrides.iter().enumerate() {
            if ov.r#match.is_some() == ov.package.is_some() {
                return Err(ConfigError(format!(
                    "`[[overrides]]` entry #{} must specify exactly one of `match` or `package` (cannot set neither or both)",
                    idx + 1
                )));
            }
            if ov.r#match.as_deref().is_some_and(|m| m.trim().is_empty())
                || ov.package.as_deref().is_some_and(|p| p.trim().is_empty())
            {
                return Err(ConfigError(format!(
                    "`[[overrides]]` entry #{} has an empty `match`/`package` matcher",
                    idx + 1
                )));
            }
            for (key, value) in [
                ("min_line_coverage", ov.min_line_coverage),
                ("min_branch_coverage", ov.min_branch_coverage),
                ("min_function_coverage", ov.min_function_coverage),
                ("min_diff_coverage", ov.min_diff_coverage),
            ] {
                if let Some(rate) = value {
                    if !(0.0..=1.0).contains(&rate) {
                        return Err(ConfigError(format!(
                            "override threshold `{key}` in `[[overrides]]` entry #{} must be between 0.0 and 1.0 inclusive, got {rate}",
                            idx + 1
                        )));
                    }
                }
            }
            if ov.min_branch_coverage.is_some() && !self.providers.coverage.branch {
                return Err(ConfigError(format!(
                    "`min_branch_coverage` is set in `[[overrides]]` entry #{} but `[providers.coverage].branch` is disabled — enable `branch = true`",
                    idx + 1
                )));
            }
        }
        Ok(())
    }

    fn validate_protected_keys(&self) -> std::result::Result<(), ConfigError> {
        let valid = valid_protected_key_names();
        let allowed_refs: Vec<&str> = valid.iter().map(String::as_str).collect();
        for entry in &self.governance.protected_keys {
            let trimmed = entry.trim();
            if trimmed.is_empty() || !valid.iter().any(|v| v == trimmed) {
                let suffix = if trimmed.is_empty() {
                    format!(
                        "; valid entries: {} (or use `protected_keys = []` to protect all)",
                        allowed_refs.join(", ")
                    )
                } else {
                    strict::suggestion_suffix(trimmed, &allowed_refs)
                };
                return Err(ConfigError(format!(
                    "unknown entry `{entry}` in `governance.protected_keys`{suffix}; leaving `protected_keys` unset or `[]` protects all policy keys"
                )));
            }
        }
        Ok(())
    }

    pub fn to_canonical_toml(&self) -> std::result::Result<String, toml::ser::Error> {
        let value = toml::Value::try_from(self)?;
        toml::to_string(&value)
    }

    fn from_file(
        path: &Path,
        strict_override: Option<bool>,
        quiet: bool,
    ) -> std::result::Result<(Self, PathBuf), ConfigError> {
        let content = std::fs::read_to_string(path).map_err(|e| {
            ConfigError(format!(
                "failed to read config from {}: {e}",
                path.display()
            ))
        })?;
        let config = parse_str(
            &content,
            &path.display().to_string(),
            strict_override,
            quiet,
        )?;
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        Ok((config, resolved))
    }
}

fn parse_str(
    text: &str,
    label: &str,
    strict_override: Option<bool>,
    quiet: bool,
) -> std::result::Result<Config, ConfigError> {
    let value: toml::Value = toml::from_str(text)
        .map_err(|e| ConfigError(format!("failed to parse config from {label}: {e}")))?;
    let file_strict = value
        .get("strict_config")
        .and_then(toml::Value::as_bool)
        .unwrap_or(true);
    let strict = strict_override.unwrap_or(file_strict);
    strict::check_tables(&value, strict)
        .map_err(|msg| ConfigError(format!("failed to parse config from {label}: {msg}")))?;

    let mut config: Config = value
        .try_into()
        .map_err(|e| ConfigError(format!("failed to parse config from {label}: {e}")))?;
    if strict_override.is_some() {
        config.strict_config = strict;
    }
    config
        .validate()
        .map_err(|e| ConfigError(format!("config validation failed for {label}: {}", e.0)))?;
    if !config.strict_config && !quiet {
        eprintln!(
            "warning: strict_config = false is deprecated (supported for one minor cycle); remove it to enable strict unknown-key validation"
        );
    }
    Ok(config)
}

fn validate_exec_spec(
    table: &str,
    command: &str,
    default_command: &str,
    command_argv: &Option<Vec<String>>,
) -> std::result::Result<(), ConfigError> {
    validate_command_argv(table, command_argv)?;
    if command.is_empty() || command.chars().any(char::is_whitespace) {
        return Err(ConfigError(format!(
            "[{table}] `command` must be a binary name/path without arguments; use `extra_args` or `command_argv` to pass arguments (got `{command}`; for binary paths containing spaces use `command_argv`)"
        )));
    }
    if command_argv.is_some() && command != default_command {
        return Err(ConfigError(format!(
            "[{table}].command_argv is mutually exclusive with overriding `{table}.command` (got command = `{command}`); remove `command` or use default `{default_command}`"
        )));
    }
    Ok(())
}

fn validate_command_argv(
    table: &str,
    command_argv: &Option<Vec<String>>,
) -> std::result::Result<(), ConfigError> {
    if let Some(argv) = command_argv {
        if argv.is_empty() || argv[0].trim().is_empty() {
            return Err(ConfigError(format!(
                "[{table}].command_argv must be a non-empty array whose first element is a binary program (got {argv:?})"
            )));
        }
    }
    Ok(())
}

fn default_config_candidates(crate_root: &Path) -> [PathBuf; 4] {
    [
        crate_root.join(".rustmetrics.toml"),
        crate_root.join("rustmetrics.toml"),
        PathBuf::from(".rustmetrics.toml"),
        PathBuf::from("rustmetrics.toml"),
    ]
}

/// Best-effort read of `[exit_codes].mode` from a readable, syntactically valid TOML
/// file before strict-key/serde/validation checks may fail. Returns `None` when the
/// file cannot be read, TOML syntax is invalid, or `mode` is absent/not standard|legacy.
pub(crate) fn preparse_exit_code_mode(
    path: Option<&Path>,
    crate_root: &Path,
) -> Option<ExitCodeMode> {
    let candidate = match path {
        Some(p) => p.to_path_buf(),
        None => default_config_candidates(crate_root)
            .into_iter()
            .find(|c| c.is_file())?,
    };
    let text = std::fs::read_to_string(candidate).ok()?;
    let value: toml::Value = toml::from_str(&text).ok()?;
    match value.get("exit_codes")?.get("mode")?.as_str()? {
        "standard" => Some(ExitCodeMode::Standard),
        "legacy" => Some(ExitCodeMode::Legacy),
        _ => None,
    }
}

pub fn config_schema_json() -> std::result::Result<String, serde_json::Error> {
    serde_json::to_string_pretty(&schemars::schema_for!(Config))
}

/// All accepted non-empty `governance.protected_keys` entries, derived from the
/// parity-tested `strict` key allowlists (which match `Thresholds` / `ProvidersConfig`
/// schemars fields) plus the supported group/short aliases used by governance.
pub(crate) fn valid_protected_key_names() -> Vec<String> {
    let mut out: Vec<String> = vec!["thresholds".to_string(), "providers".to_string()];
    for t in strict::THRESHOLD_KEYS {
        out.push((*t).to_string());
        out.push(format!("thresholds.{t}"));
    }
    for p in strict::PROVIDER_KEYS {
        out.push(format!("{p}.enabled"));
        out.push(format!("providers.{p}.enabled"));
    }
    for extra in [
        "providers.dead_code.rustflags",
        "dead_code.rustflags",
        "rustflags",
        "providers.coverage.command",
        "coverage.command",
        "providers.coverage.branch",
        "coverage.branch",
        "providers.unused_deps.command",
        "unused_deps.command",
    ] {
        out.push(extra.to_string());
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod per_file_config_tests {
    use super::*;

    #[test]
    fn coverage_per_file_defaults_and_partial_toml() {
        let cfg = Config::from_toml_str("[providers.coverage]\nenabled = true\n").unwrap();
        assert!(!cfg.providers.coverage.per_file);
        assert!(!cfg.providers.coverage.uncovered_lines);
        assert_eq!(cfg.providers.coverage.min_lines_for_lowest, 10);

        let cfg2 = Config::from_toml_str(
            "[providers.coverage]\nenabled = true\nper_file = true\nuncovered_lines = true\nmin_lines_for_lowest = 25\n",
        )
        .unwrap();
        assert!(cfg2.providers.coverage.per_file);
        assert!(cfg2.providers.coverage.uncovered_lines);
        assert_eq!(cfg2.providers.coverage.min_lines_for_lowest, 25);
        assert!(cfg2.providers.coverage.enabled);
    }

    #[test]
    fn effective_toml_round_trips_with_new_coverage_keys() {
        let cfg = Config::default();
        let toml_text = cfg.to_canonical_toml().unwrap();
        let parsed = Config::from_toml_str(&toml_text).unwrap();
        assert_eq!(parsed, cfg);
        assert!(config_schema_json()
            .unwrap()
            .contains("min_lines_for_lowest"));
    }

    #[test]
    fn diff_mode_and_include_untracked_defaults_toml_schema_and_round_trip() {
        let default = Config::from_toml_str("").unwrap();
        assert_eq!(default.diff_mode, DiffMode::WorkingTree);
        assert!(!default.include_untracked);

        let parsed =
            Config::from_toml_str("diff_mode = \"merge-base\"\ninclude_untracked = true\n")
                .unwrap();
        assert_eq!(parsed.diff_mode, DiffMode::MergeBase);
        assert!(parsed.include_untracked);

        let toml_text = parsed.to_canonical_toml().unwrap();
        assert_eq!(Config::from_toml_str(&toml_text).unwrap(), parsed);

        let schema: serde_json::Value =
            serde_json::from_str(&config_schema_json().unwrap()).unwrap();
        let required: Vec<&str> = schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .collect();
        assert!(!required.contains(&"diff_mode"));
        assert!(!required.contains(&"include_untracked"));
        let values: Vec<&str> = schema["$defs"]["DiffMode"]["oneOf"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["const"].as_str())
            .collect();
        assert_eq!(values, ["working-tree", "merge-base"]);

        let misplaced = Config::from_toml_str("[providers]\ninclude_untracked = true\n")
            .expect_err("top-level key under [providers] rejected");
        assert!(format!("{misplaced:#}").contains("above"));
    }
}

#[cfg(test)]
mod overrides_tests {
    use super::*;

    #[test]
    fn partial_override_inheritance_and_first_match_wins() {
        let text = r#"
[thresholds]
min_line_coverage = 0.80
max_function_lines = 100
max_dead_code_items = 3

[[overrides]]
match = "crates/legacy-*"
min_line_coverage = 0.10
max_function_lines = 150

[[overrides]]
match = "crates/*"
min_line_coverage = 0.95

[[overrides]]
package = "special-crate"
min_diff_coverage = 0.5
"#;
        let cfg = Config::from_toml_str(text).unwrap();
        assert_eq!(cfg.overrides.len(), 3);
        let legacy = cfg.effective_thresholds_for("legacy-adapter", "crates/legacy-adapter");
        assert_eq!(legacy.min_line_coverage, Some(0.10));
        assert_eq!(legacy.max_function_lines, Some(150));
        assert_eq!(legacy.max_dead_code_items, Some(3));
        assert_eq!(legacy.min_branch_coverage, None);
        // Second glob `crates/*` overlaps `crates/core-calc` but not `crates/legacy-x` for first rule:
        let core = cfg.effective_thresholds_for("core-calc", "crates/core-calc");
        assert_eq!(core.min_line_coverage, Some(0.95));
        let special = cfg.effective_thresholds_for("special-crate", "crates/legacy-special");
        assert_eq!(special.min_line_coverage, Some(0.10));
        assert_eq!(special.min_diff_coverage, None);
        let root_pkg = cfg.effective_thresholds_for("root-pkg", ".");
        assert_eq!(root_pkg.min_line_coverage, Some(0.80));

        let reversed = Config::from_toml_str(
            "[[overrides]]\nmatch = \"crates/*\"\nmin_line_coverage = 0.95\n[[overrides]]\nmatch = \"crates/legacy-*\"\nmin_line_coverage = 0.10\n",
        )
        .unwrap();
        assert_eq!(
            reversed
                .effective_thresholds_for("legacy-adapter", "crates/legacy-adapter")
                .min_line_coverage,
            Some(0.95)
        );
    }

    #[test]
    fn root_package_dot_glob_and_package_name_matcher() {
        let cfg = Config::from_toml_str(
            "[[overrides]]\nmatch = \".\"\nmin_line_coverage = 0.55\n[[overrides]]\npackage = \"exact-name\"\nmax_dead_code_items = 7\n",
        )
        .unwrap();
        assert_eq!(
            cfg.effective_thresholds_for("any-root", ".")
                .min_line_coverage,
            Some(0.55)
        );
        assert_eq!(
            cfg.effective_thresholds_for("exact-name", "nested/dir")
                .max_dead_code_items,
            Some(7)
        );
        assert_eq!(
            cfg.effective_thresholds_for("exact-name", "nested/dir")
                .min_line_coverage,
            Some(0.80)
        );
    }

    #[test]
    fn non_empty_overrides_canonical_toml_round_trips() {
        let cfg = Config::from_toml_str(
            "diff_base = \"origin/main\"\n[thresholds]\nmin_line_coverage = 0.8\nmin_diff_coverage = 0.5\n[[overrides]]\nmatch = \"crates/legacy-*\"\nmin_line_coverage = 0.1\nmax_function_lines = 150\n[[overrides]]\npackage = \"pay\"\nmin_diff_coverage = 0.95\n",
        )
        .unwrap();
        let canonical = cfg.to_canonical_toml().unwrap();
        let back: Config = toml::from_str(&canonical).unwrap();
        assert_eq!(back, cfg);
        assert_eq!(back.overrides.len(), 2);
    }

    #[test]
    fn invalid_override_rules_fail_validation_and_schema_is_optional() {
        for bad in [
            "[[overrides]]\nmin_line_coverage = 0.5\n",
            "[[overrides]]\nmatch = \"a\"\npackage = \"b\"\n",
            "[[overrides]]\nmatch = \"\"\n",
            "[[overrides]]\npackage = \"\"\n",
            "[[overrides]]\nmatch = \"a\"\nmin_line_coverage = 1.2\n",
            "[[overrides]]\nmatch = \"a\"\nmin_diff_coverage = -0.1\n",
            "[providers.coverage]\nbranch = false\n[[overrides]]\nmatch = \"a\"\nmin_branch_coverage = 0.5\n",
        ] {
            assert!(
                Config::from_toml_str(bad).is_err(),
                "expected rejection for:\n{bad}"
            );
        }

        let schema: serde_json::Value =
            serde_json::from_str(&config_schema_json().unwrap()).unwrap();
        let cfg_required = schema["required"].as_array().cloned().unwrap_or_default();
        assert!(!cfg_required.contains(&serde_json::json!("overrides")));
        let ov_def = &schema["$defs"]["OverrideConfig"];
        assert_eq!(ov_def["additionalProperties"], serde_json::json!(false));
        assert_eq!(ov_def.get("required"), None);
        assert!(ov_def["properties"].get("match").is_some());
        assert!(ov_def["properties"].get("r#match").is_none());
        assert!(ov_def["properties"].get("min_line_coverage").is_some());
    }

    #[test]
    fn strict_overrides_reject_typos_and_non_tables() {
        let err = Config::from_toml_str("[[overrides]]\nmatch = \"a\"\nmin_line_covrage = 0.5\n")
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("did you mean `min_line_coverage`"),
            "{err:#}"
        );
        assert!(Config::from_toml_str("[overrides]\nmatch = \"a\"\n").is_err());
        assert!(Config::from_toml_str("overrides = [42]\n").is_err());
        // Relaxed strict_config = false skips unknown-key allowlist but still validates types/shape.
        let relaxed = Config::from_toml_str_with_strict(
            "strict_config = false\n[[overrides]]\nmatch = \"a\"\nmin_line_covrage = 0.5\n",
            None,
        )
        .unwrap();
        assert_eq!(relaxed.overrides.len(), 1);
    }
}

#[cfg(test)]
mod governance_key_tests {
    use super::*;

    #[test]
    fn every_valid_protected_key_alias_passes_validate() {
        for entry in valid_protected_key_names() {
            let mut cfg = Config::default();
            cfg.governance.protected_keys = vec![entry.clone()];
            assert!(cfg.validate().is_ok(), "alias `{entry}` must validate");
        }
        for bad in ["min_line_coverge", "", "  ", "enabled", "coverage.branchx"] {
            let mut cfg = Config::default();
            cfg.governance.protected_keys = vec![bad.to_string()];
            assert!(cfg.validate().is_err(), "`{bad}` must fail validation");
        }
    }

    #[test]
    fn threshold_key_allowlist_matches_thresholds_struct_fields() {
        let schema = serde_json::to_value(schemars::schema_for!(Thresholds)).unwrap();
        let props: std::collections::BTreeSet<String> = schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        let listed: std::collections::BTreeSet<String> = strict::THRESHOLD_KEYS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        assert_eq!(props, listed);
    }
}
