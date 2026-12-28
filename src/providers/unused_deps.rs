use crate::config::DEFAULT_TIMEOUT_SECS;
use crate::model::UnusedDependency;
use crate::providers::exec::{
    apply_jobs_env, push_extra_args, push_unique_flag, run_command_with_timeout, CargoOptions,
};
use crate::providers::{MetricError, MetricProvider, ProviderOutput};
use serde::Deserialize;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

const MACHETE_REMEDIATION: &str =
    "install cargo-machete with `cargo install --locked cargo-machete` or pass `--no-unused-deps`";

pub struct UnusedDepsProvider {
    command: String,
    command_argv: Option<Vec<String>>,
    extra_args: Vec<String>,
    timeout_secs: u64,
    cargo: CargoOptions,
    path_env: Option<OsString>,
    quiet: bool,
    jobs: Option<usize>,
}

impl UnusedDepsProvider {
    pub fn new(command: String) -> Self {
        Self {
            command,
            command_argv: None,
            extra_args: Vec::new(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            cargo: CargoOptions::default(),
            path_env: None,
            quiet: false,
            jobs: None,
        }
    }

    pub fn with_command_argv(mut self, command_argv: Option<Vec<String>>) -> Self {
        self.command_argv = command_argv;
        self
    }

    pub fn with_extra_args(mut self, extra_args: Vec<String>) -> Self {
        self.extra_args = extra_args;
        self
    }

    pub fn with_timeout_secs(mut self, timeout_secs: u64) -> Self {
        self.timeout_secs = timeout_secs;
        self
    }

    pub fn with_cargo_options(mut self, cargo: CargoOptions) -> Self {
        self.cargo = cargo;
        self
    }

    pub fn with_quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    /// Override `PATH` on spawned child processes only (never mutates process-global env).
    pub fn with_path_env(mut self, path: impl Into<OsString>) -> Self {
        self.path_env = Some(path.into());
        self
    }

    /// Set `--jobs` parallelism budget on spawned machete/cargo-machete children.
    pub fn with_jobs(mut self, jobs: Option<usize>) -> Self {
        self.jobs = jobs;
        self
    }

    /// Build a machete command (direct binary or `cargo machete` subcommand fallback).
    pub fn command_for(&self, crate_root: &Path) -> Command {
        let (program, prefix) = self.direct_program_and_prefix();
        self.machete_command(crate_root, program, prefix)
    }

    fn direct_program_and_prefix(&self) -> (String, Vec<String>) {
        match &self.command_argv {
            Some(argv) => (argv[0].clone(), argv[1..].to_vec()),
            None => (self.command.clone(), Vec::new()),
        }
    }

    fn can_fallback_to_cargo(&self) -> bool {
        self.command_argv.is_none() && self.command == "cargo-machete"
    }

    fn machete_command(
        &self,
        crate_root: &Path,
        program: String,
        mut args: Vec<String>,
    ) -> Command {
        push_unique_flag(&mut args, "--json");
        push_extra_args(&mut args, &self.extra_args);
        if !args.iter().any(|a| a == ".") {
            args.push(".".to_string());
        }
        let mut cmd = Command::new(&program);
        cmd.args(&args).current_dir(crate_root);
        // cargo-machete has no --offline flag (verified via `cargo machete --help`); use env only.
        self.cargo.apply_offline_env(&mut cmd);
        apply_jobs_env(&mut cmd, self.jobs);
        if let Some(path) = &self.path_env {
            cmd.env("PATH", path);
        }
        crate::providers::sanitize_nested_coverage_env(&mut cmd);
        cmd
    }

    fn run_machete(&self, cmd: &mut Command, label: &str) -> Result<ProviderOutput, MetricError> {
        let output = run_command_with_timeout(cmd, label, "unused_deps", self.timeout_secs)?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        // cargo-machete exits with 1 when unused deps are found and prints pure JSON on stdout.
        match self.parse_json(&stdout) {
            Ok(items) => {
                if !self.quiet {
                    eprintln!("unused_deps: found {} unused dependency(ies)", items.len());
                }
                Ok(ProviderOutput::UnusedDeps(items))
            }
            Err(parse_err) if output.status.success() => Err(parse_err),
            Err(_) => Err(MetricError::CommandExit {
                command: label.to_string(),
                status: output.status.code().unwrap_or(-1),
                stderr: String::from_utf8_lossy(&output.stderr).to_string(),
            }),
        }
    }

    fn collect_with_fallback(&self, crate_root: &Path) -> Result<ProviderOutput, MetricError> {
        let (program, prefix) = self.direct_program_and_prefix();
        let mut direct = self.machete_command(crate_root, program.clone(), prefix);
        match self.run_machete(&mut direct, &program) {
            Err(MetricError::ToolNotFound { .. }) if self.can_fallback_to_cargo() => {}
            other => return other,
        }

        let fallback_label = "cargo machete";
        let mut fallback =
            self.machete_command(crate_root, "cargo".to_string(), vec!["machete".to_string()]);
        match self.run_machete(&mut fallback, fallback_label) {
            Err(MetricError::ToolNotFound { .. }) => Err(MetricError::MacheteNotFound {
                tool: self.command.clone(),
            }),
            Err(MetricError::CommandExit { status, stderr, .. }) => Err(MetricError::CommandExit {
                command: fallback_label.to_string(),
                status,
                stderr: format!("{stderr}\nremediation: {MACHETE_REMEDIATION}"),
            }),
            other => other,
        }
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
        self.collect_with_fallback(crate_root)
    }
}
