use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverageProviderConfig {
    pub enabled: bool,
    #[serde(default = "default_coverage_command")]
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeadCodeProviderConfig {
    pub enabled: bool,
    #[serde(default = "default_dead_code_rustflags")]
    pub rustflags: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FunctionSizeProviderConfig {
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnusedDepsProviderConfig {
    pub enabled: bool,
    #[serde(default = "default_machete_command")]
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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

fn default_dead_code_rustflags() -> String {
    "-W dead_code".to_string()
}

fn default_coverage() -> CoverageProviderConfig {
    CoverageProviderConfig {
        enabled: true,
        command: default_coverage_command(),
    }
}

fn default_dead_code() -> DeadCodeProviderConfig {
    DeadCodeProviderConfig {
        enabled: true,
        rustflags: default_dead_code_rustflags(),
    }
}

fn default_machete_command() -> String {
    "cargo-machete".to_string()
}

fn default_unused_deps() -> UnusedDepsProviderConfig {
    UnusedDepsProviderConfig {
        enabled: false,
        command: default_machete_command(),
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub diff_base: Option<String>,
    #[serde(default)]
    pub providers: ProvidersConfig,
    #[serde(default)]
    pub thresholds: Thresholds,
}

impl Config {
    pub fn load(path: Option<&Path>) -> Result<Self> {
        Self::load_for_root(path, Path::new("."))
    }

    pub fn load_for_root(path: Option<&Path>, crate_root: &Path) -> Result<Self> {
        if let Some(path) = path {
            return Self::from_file(path);
        }

        let candidates = [
            crate_root.join(".rustmetrics.toml"),
            crate_root.join("rustmetrics.toml"),
            PathBuf::from(".rustmetrics.toml"),
            PathBuf::from("rustmetrics.toml"),
        ];
        for candidate in &candidates {
            if candidate.is_file() {
                return Self::from_file(candidate);
            }
        }

        Ok(Config::default())
    }

    fn from_file(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read config from {}", path.display()))?;
        toml::from_str(&content)
            .with_context(|| format!("failed to parse config from {}", path.display()))
    }
}
