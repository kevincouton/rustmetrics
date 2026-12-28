use crate::config::DEFAULT_TIMEOUT_SECS;
use crate::model::DeadCodeItem;
use crate::providers::exec::{
    apply_jobs_env, push_extra_args, push_unique_flag, run_command_with_timeout, CargoOptions,
};
use crate::providers::{MetricError, MetricProvider, ProviderOutput};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct DeadCodeProvider {
    rustflags: String,
    command_argv: Option<Vec<String>>,
    extra_args: Vec<String>,
    timeout_secs: u64,
    cargo: CargoOptions,
    quiet: bool,
    workspace: bool,
    jobs: Option<usize>,
}

impl DeadCodeProvider {
    pub fn new(rustflags: String) -> Self {
        Self {
            rustflags,
            command_argv: None,
            extra_args: Vec::new(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            cargo: CargoOptions::default(),
            quiet: false,
            workspace: true,
            jobs: None,
        }
    }

    /// Control `--workspace` on `cargo check` (default true; per-member workspace runs disable it).
    pub fn with_workspace(mut self, workspace: bool) -> Self {
        self.workspace = workspace;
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

    pub fn with_quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    /// Set `--jobs` cargo parallelism budget (applied as `CARGO_BUILD_JOBS` unless explicit `-j`/`--jobs` in args).
    pub fn with_jobs(mut self, jobs: Option<usize>) -> Self {
        self.jobs = jobs;
        self
    }

    /// Build the exact `cargo check` `Command` (public for inspection/tests).
    pub fn command_for(&self, crate_root: &Path) -> Command {
        let (program, mut args) = match &self.command_argv {
            Some(argv) => (argv[0].clone(), argv[1..].to_vec()),
            None => ("cargo".to_string(), vec!["check".to_string()]),
        };
        for default_arg in ["--workspace", "--all-targets", "--message-format=json"] {
            if default_arg == "--workspace" && !self.workspace {
                continue;
            }
            push_unique_flag(&mut args, default_arg);
        }
        let is_cargo_check =
            program == "cargo" && args.first().map(String::as_str) == Some("check");
        if is_cargo_check {
            for flag in self.cargo.network_flags() {
                push_unique_flag(&mut args, flag);
            }
            push_extra_args(&mut args, &self.cargo.extra_args);
        }
        push_extra_args(&mut args, &self.extra_args);

        let mut cmd = Command::new(program);
        cmd.args(&args)
            .current_dir(crate_root)
            .env("RUSTFLAGS", self.rustflags_env())
            .env("CARGO_TARGET_DIR", dead_code_target_dir(crate_root));
        self.cargo.apply_offline_env(&mut cmd);
        apply_jobs_env(&mut cmd, self.jobs);
        crate::providers::sanitize_nested_coverage_env(&mut cmd);
        cmd
    }

    pub fn parse_messages(&self, jsonl: &str, crate_root: PathBuf) -> Vec<DeadCodeItem> {
        self.parse_output(jsonl, crate_root).0
    }

    fn parse_output(&self, jsonl: &str, _crate_root: PathBuf) -> (Vec<DeadCodeItem>, bool) {
        let mut items = Vec::new();
        let mut seen = BTreeSet::new();
        let mut has_error = false;

        for line in jsonl.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }

            let Ok(message): Result<CargoMessage, _> = serde_json::from_str(line) else {
                continue;
            };

            if message.reason != "compiler-message" {
                continue;
            }

            if message.message.level == "error" {
                has_error = true;
                continue;
            }

            let Some(code) = message.message.code.as_ref() else {
                continue;
            };

            if code.code != "dead_code" {
                continue;
            }

            let Some(span) = message.message.spans.first() else {
                continue;
            };

            let name = extract_name(&message.message.message);
            let item_kind = infer_kind(&message.message.message);
            let key = (
                span.file_name.clone(),
                span.line_start,
                span.column_start,
                name.clone(),
            );
            if !seen.insert(key) {
                continue;
            }

            items.push(DeadCodeItem {
                file: PathBuf::from(&span.file_name),
                name,
                item_kind,
                line: span.line_start,
                column: span.column_start,
            });
        }

        (items, has_error)
    }

    fn rustflags_env(&self) -> String {
        let clean_extra = |s: &str| -> String {
            s.split_whitespace()
                .filter(|t| !t.contains("instrument-coverage") && *t != "--cfg=coverage")
                .collect::<Vec<_>>()
                .join(" ")
        };
        let base = clean_extra(&self.rustflags);
        match std::env::var("RUSTFLAGS") {
            Ok(existing) if !existing.trim().is_empty() => {
                let existing_clean = clean_extra(&existing);
                if existing_clean.is_empty() {
                    base
                } else {
                    format!("{existing_clean} {base}")
                }
            }
            _ => base,
        }
    }
}

fn extract_name(message: &str) -> String {
    if let Some(start) = message.find('`') {
        if let Some(end) = message[start + 1..].find('`') {
            return message[start + 1..start + 1 + end].to_string();
        }
    }
    "unknown".to_string()
}

fn infer_kind(message: &str) -> String {
    if message.contains("function") {
        "function".to_string()
    } else if message.contains("constant") {
        "constant".to_string()
    } else if message.contains("struct") {
        "struct".to_string()
    } else if message.contains("enum") {
        "enum".to_string()
    } else if message.contains("static") {
        "static".to_string()
    } else {
        "item".to_string()
    }
}

#[derive(Debug, Deserialize)]
struct CargoMessage {
    reason: String,
    message: CompilerMessage,
}

#[derive(Debug, Deserialize)]
struct CompilerMessage {
    code: Option<MessageCode>,
    level: String,
    message: String,
    spans: Vec<MessageSpan>,
}

#[derive(Debug, Deserialize)]
struct MessageCode {
    code: String,
}

#[derive(Debug, Deserialize)]
struct MessageSpan {
    file_name: String,
    line_start: usize,
    column_start: usize,
}

fn dead_code_target_dir(crate_root: &Path) -> PathBuf {
    match std::env::var("CARGO_TARGET_DIR") {
        Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir).join("rustmetrics-dead-code"),
        _ => crate_root.join("target").join("rustmetrics-dead-code"),
    }
}

impl MetricProvider for DeadCodeProvider {
    fn name(&self) -> &'static str {
        "dead_code"
    }

    fn collect(&self, crate_root: &Path) -> Result<ProviderOutput, MetricError> {
        let mut cmd = self.command_for(crate_root);
        let output =
            run_command_with_timeout(&mut cmd, "cargo check", "dead_code", self.timeout_secs)?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let (items, has_error) = self.parse_output(&stdout, crate_root.to_path_buf());

        if has_error || (!output.status.success() && items.is_empty()) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(MetricError::CommandExit {
                command: "cargo check".to_string(),
                status: output.status.code().unwrap_or(-1),
                stderr: stderr.to_string(),
            });
        }

        if !self.quiet {
            eprintln!("dead_code: found {} dead-code item(s)", items.len());
        }
        Ok(ProviderOutput::DeadCode(items))
    }
}
