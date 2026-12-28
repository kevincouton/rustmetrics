use crate::config::DEFAULT_TIMEOUT_SECS;
use crate::model::CoverageSummary;
use crate::providers::exec::{
    push_extra_args, push_unique_flag, run_command_with_timeout, CargoOptions,
};
use crate::providers::{MetricError, MetricProvider, ProviderOutput};
use serde::Deserialize;
use std::path::Path;
use std::process::Command;

pub struct CoverageProvider {
    command: String,
    command_argv: Option<Vec<String>>,
    extra_args: Vec<String>,
    timeout_secs: u64,
    branch: bool,
    cargo: CargoOptions,
}

impl CoverageProvider {
    pub fn new(command: String) -> Self {
        Self::with_branch(command, true)
    }

    pub fn with_branch(command: String, branch: bool) -> Self {
        Self {
            command,
            command_argv: None,
            extra_args: Vec::new(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            branch,
            cargo: CargoOptions::default(),
        }
    }

    pub fn with_branch_flag(mut self, branch: bool) -> Self {
        self.branch = branch;
        self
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

    fn summary_args(&self, branch: bool) -> Vec<&'static str> {
        let mut args = vec!["llvm-cov", "--json", "--summary-only"];
        if branch && !args.contains(&"--branch") {
            args.push("--branch");
        }
        args
    }

    fn is_cargo_llvm_cov(&self) -> bool {
        match &self.command_argv {
            Some(argv) => argv.len() >= 2 && argv[0] == "cargo" && argv[1] == "llvm-cov",
            None => self.command == "cargo-llvm-cov",
        }
    }

    fn program_and_prefix(&self) -> (String, Vec<String>) {
        if let Some(argv) = &self.command_argv {
            (argv[0].clone(), argv[1..].to_vec())
        } else if self.command == "cargo-llvm-cov" {
            ("cargo".to_string(), vec!["llvm-cov".to_string()])
        } else {
            (self.command.clone(), Vec::new())
        }
    }

    /// Build the exact `Command` used for summary coverage (public for inspection/tests).
    pub fn command_for(&self, crate_root: &Path, branch: bool) -> Command {
        let (program, mut args) = self.program_and_prefix();
        let is_cargo = self.is_cargo_llvm_cov();
        for flag in self.summary_args(branch).into_iter().skip(1) {
            push_unique_flag(&mut args, flag);
        }
        if is_cargo {
            for flag in self.cargo.network_flags() {
                push_unique_flag(&mut args, flag);
            }
            push_extra_args(&mut args, &self.cargo.extra_args);
        }
        push_extra_args(&mut args, &self.extra_args);
        let mut cmd = Command::new(&program);
        cmd.args(&args).current_dir(crate_root);
        self.cargo.apply_offline_env(&mut cmd);
        crate::providers::sanitize_nested_coverage_env(&mut cmd);
        cmd
    }

    fn run_summary(
        &self,
        crate_root: &Path,
        branch: bool,
    ) -> Result<std::process::Output, MetricError> {
        let (program, _) = self.program_and_prefix();
        let mut cmd = self.command_for(crate_root, branch);
        run_command_with_timeout(&mut cmd, &program, "coverage", self.timeout_secs)
    }

    pub fn parse_json(&self, text: &str) -> Result<CoverageSummary, MetricError> {
        let report: LlvmCovReport =
            serde_json::from_str(text).map_err(|e| MetricError::ParseError {
                provider: "coverage".to_string(),
                source: e.into(),
            })?;

        let data = report
            .data
            .into_iter()
            .next()
            .ok_or_else(|| MetricError::ParseError {
                provider: "coverage".to_string(),
                source: anyhow::anyhow!("no data section in coverage report"),
            })?;

        let lines = data.totals.lines;
        let line_rate = if lines.count == 0 {
            1.0
        } else {
            lines.percent / 100.0
        };

        Ok(CoverageSummary {
            line_rate,
            branch_rate: data.totals.branches.and_then(|b| {
                if b.count == 0 {
                    None
                } else {
                    Some(b.percent / 100.0)
                }
            }),
            function_rate: data.totals.functions.map(|f| f.percent / 100.0),
            lines_covered: lines.covered,
            lines_total: lines.count,
        })
    }
}

#[derive(Debug, Deserialize)]
struct LlvmCovReport {
    data: Vec<LlvmCovData>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovData {
    totals: LlvmCovTotals,
}

#[derive(Debug, Deserialize)]
struct LlvmCovTotals {
    lines: LlvmCovStat,
    #[serde(default)]
    functions: Option<LlvmCovStat>,
    #[serde(default)]
    branches: Option<LlvmCovStat>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovStat {
    count: u64,
    covered: u64,
    percent: f64,
}

impl MetricProvider for CoverageProvider {
    fn name(&self) -> &'static str {
        "coverage"
    }

    fn collect(&self, crate_root: &Path) -> Result<ProviderOutput, MetricError> {
        let mut output = self.run_summary(crate_root, self.branch)?;
        if self.is_cargo_llvm_cov()
            && self.branch
            && !output.status.success()
            && branch_needs_nightly(&output.stderr)
        {
            eprintln!(
                "warning: branch instrumentation requires a nightly Rust toolchain; re-running coverage without --branch and reporting branch_rate as unmeasured (n/a)"
            );
            output = self.run_summary(crate_root, false)?;
        }

        if !output.status.success() {
            return Err(MetricError::CommandExit {
                command: self.command.clone(),
                status: output.status.code().unwrap_or(-1),
                stderr: String::from_utf8_lossy(&output.stderr).to_string(),
            });
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let summary = self.parse_json(&stdout)?;
        eprintln!(
            "coverage: {:.1}% lines covered ({} / {})",
            summary.line_rate * 100.0,
            summary.lines_covered,
            summary.lines_total
        );
        Ok(ProviderOutput::Coverage(summary))
    }
}

fn branch_needs_nightly(stderr: &[u8]) -> bool {
    let text = String::from_utf8_lossy(stderr);
    (text.contains("coverage-options") || text.contains("--branch"))
        && (text.contains("requires nightly toolchain") || text.contains("nightly compiler"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_args_pass_branch_once_when_enabled() {
        let enabled = CoverageProvider::with_branch("cargo-llvm-cov".to_string(), true);
        assert_eq!(
            enabled.summary_args(enabled.branch),
            vec!["llvm-cov", "--json", "--summary-only", "--branch"]
        );
        let disabled = CoverageProvider::with_branch("cargo-llvm-cov".to_string(), false);
        assert!(!disabled.summary_args(disabled.branch).contains(&"--branch"));
    }

    #[test]
    fn branch_nightly_detector_matches_only_branch_gate_errors() {
        let real = b"warning: --branch flag requires nightly toolchain; consider using `cargo +nightly llvm-cov`\nerror: the option `Z` is only accepted on the nightly compiler";
        assert!(branch_needs_nightly(real));
        assert!(!branch_needs_nightly(b"error: test failed, to rerun pass"));
        assert!(!branch_needs_nightly(
            b"error: linker cc failed with exit code 1"
        ));
    }
}
