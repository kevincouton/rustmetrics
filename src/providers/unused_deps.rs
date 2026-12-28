use crate::model::UnusedDependency;
use crate::providers::{MetricError, MetricProvider, ProviderOutput};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct UnusedDepsProvider {
    command: String,
    quiet: bool,
}

impl UnusedDepsProvider {
    pub fn new(command: String) -> Self {
        Self {
            command,
            quiet: false,
        }
    }

    pub fn with_quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    pub fn parse_json(&self, text: &str) -> Result<Vec<UnusedDependency>, MetricError> {
        let report: MacheteReport =
            serde_json::from_str(text).map_err(|e| MetricError::ParseError {
                provider: "unused_deps".to_string(),
                source: e.into(),
            })?;

        let mut items = Vec::new();
        for entry in report.crates {
            let package_name = entry.package_name.unwrap_or_default();
            for name in entry.unused {
                items.push(UnusedDependency {
                    manifest_path: PathBuf::from(
                        entry.manifest_path.as_deref().unwrap_or("Cargo.toml"),
                    ),
                    package_name: package_name.clone(),
                    name,
                });
            }
        }
        Ok(items)
    }
}

#[derive(Debug, Deserialize)]
struct MacheteReport {
    #[serde(default)]
    crates: Vec<MacheteCrate>,
}

#[derive(Debug, Deserialize)]
struct MacheteCrate {
    #[serde(default)]
    manifest_path: Option<String>,
    package_name: Option<String>,
    #[serde(default)]
    unused: Vec<String>,
}

impl MetricProvider for UnusedDepsProvider {
    fn name(&self) -> &'static str {
        "unused_deps"
    }

    fn collect(&self, crate_root: &Path) -> Result<ProviderOutput, MetricError> {
        let mut cmd = Command::new(&self.command);
        cmd.arg("--json").arg(".").current_dir(crate_root);
        crate::providers::sanitize_nested_coverage_env(&mut cmd);
        let output = cmd.output().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                MetricError::ToolNotFound {
                    tool: self.command.clone(),
                }
            } else {
                MetricError::CommandFailed {
                    command: self.command.clone(),
                    source: e,
                }
            }
        })?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        // cargo-machete exits with 1 when unused deps are found and prints JSON.
        match self.parse_json(&stdout) {
            Ok(items) => {
                if !self.quiet {
                    eprintln!("unused_deps: found {} unused dependency(ies)", items.len());
                }
                return Ok(ProviderOutput::UnusedDeps(items));
            }
            Err(parse_err) if output.status.success() => {
                return Err(parse_err);
            }
            Err(_) => {}
        }

        Err(MetricError::CommandExit {
            command: self.command.clone(),
            status: output.status.code().unwrap_or(-1),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        })
    }
}
