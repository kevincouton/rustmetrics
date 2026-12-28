use crate::config::DEFAULT_TIMEOUT_SECS;
use crate::model::DiffCoverage;
use crate::providers::exec::{
    push_extra_args, push_unique_flag, run_command_with_timeout, CargoOptions,
};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Options for diff-coverage LCOV execution (defaults preserve historical behavior).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffOptions {
    pub coverage_command: String,
    pub command_argv: Option<Vec<String>>,
    pub extra_args: Vec<String>,
    pub timeout_secs: u64,
    pub cargo: CargoOptions,
    pub quiet: bool,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            coverage_command: "cargo-llvm-cov".to_string(),
            command_argv: None,
            extra_args: Vec::new(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            cargo: CargoOptions::default(),
            quiet: false,
        }
    }
}

/// Parse unified=0 git diff text into added line numbers per new-file path.
pub fn parse_added_lines(diff: &str) -> BTreeMap<PathBuf, BTreeSet<u64>> {
    let mut result: BTreeMap<PathBuf, BTreeSet<u64>> = BTreeMap::new();
    let mut current_file: Option<PathBuf> = None;
    let mut new_line: u64 = 0;
    let mut in_hunk = false;

    for raw in diff.lines() {
        if let Some(rest) = raw.strip_prefix("+++ b/") {
            current_file = Some(PathBuf::from(rest));
            in_hunk = false;
            continue;
        }
        if raw.starts_with("+++ ") {
            current_file = None;
            in_hunk = false;
            continue;
        }
        if raw.starts_with("@@") {
            in_hunk = false;
            if let Some(start) = parse_hunk_new_start(raw) {
                new_line = start;
                in_hunk = true;
            }
            continue;
        }
        if !in_hunk {
            continue;
        }
        if let Some(file) = &current_file {
            if raw.starts_with('+') {
                result.entry(file.clone()).or_default().insert(new_line);
                new_line += 1;
            } else if raw.starts_with(' ') {
                new_line += 1;
            }
        }
    }
    result
}

fn parse_hunk_new_start(header: &str) -> Option<u64> {
    for token in header.split_whitespace() {
        if let Some(rest) = token.strip_prefix('+') {
            return rest.split(',').next()?.parse::<u64>().ok();
        }
    }
    None
}

/// Parse LCOV tracefile text into (file path -> (line -> hit count)) maps.
pub fn parse_lcov(lcov: &str) -> BTreeMap<PathBuf, BTreeMap<u64, u64>> {
    let mut out: BTreeMap<PathBuf, BTreeMap<u64, u64>> = BTreeMap::new();
    let mut current: Option<PathBuf> = None;
    for raw in lcov.lines() {
        if let Some(sf) = raw.strip_prefix("SF:") {
            current = Some(PathBuf::from(sf.trim()));
        } else if let Some(da) = raw.strip_prefix("DA:") {
            let mut parts = da.split(',');
            let line_no = parts.next().and_then(|s| s.parse::<u64>().ok());
            let hits = parts.next().and_then(|s| s.parse::<u64>().ok());
            if let (Some(file), Some(ln), Some(h)) = (&current, line_no, hits) {
                out.entry(file.clone()).or_default().insert(ln, h);
            }
        } else if raw.trim() == "end_of_record" {
            current = None;
        }
    }
    out
}

fn find_lcov_lines<'a>(
    lcov_map: &'a BTreeMap<PathBuf, BTreeMap<u64, u64>>,
    relative: &Path,
) -> Option<&'a BTreeMap<u64, u64>> {
    lcov_map.get(relative).or_else(|| {
        lcov_map
            .iter()
            .find(|(k, _)| k.ends_with(relative))
            .map(|(_, v)| v)
    })
}

/// Compute diff coverage from unified diff text and LCOV text. Pure & unit-testable.
pub fn compute_from_texts(base_ref: &str, diff_text: &str, lcov_text: &str) -> DiffCoverage {
    let added = parse_added_lines(diff_text);
    let lcov_map = parse_lcov(lcov_text);
    let mut changed: u64 = 0;
    let mut covered: u64 = 0;

    for (file, lines) in &added {
        let Some(line_hits) = find_lcov_lines(&lcov_map, file) else {
            continue;
        };
        for ln in lines {
            if let Some(hits) = line_hits.get(ln) {
                changed += 1;
                if *hits > 0 {
                    covered += 1;
                }
            }
        }
    }

    let line_rate = if changed == 0 {
        1.0
    } else {
        covered as f64 / changed as f64
    };
    DiffCoverage {
        base_ref: base_ref.to_string(),
        lines_changed: changed,
        lines_covered: covered,
        line_rate,
    }
}

fn ref_exists(crate_root: &Path, git_ref: &str) -> bool {
    Command::new("git")
        .args(["rev-parse", "--verify", "--quiet", git_ref])
        .current_dir(crate_root)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Resolve base ref from override/config, GitHub Actions env, or origin/main -> main.
pub fn resolve_base_ref(crate_root: &Path, configured: Option<&str>) -> String {
    if let Some(b) = configured {
        return b.to_string();
    }
    if let Ok(b) = std::env::var("GITHUB_BASE_REF") {
        if !b.trim().is_empty() {
            let remote = format!("origin/{b}");
            if ref_exists(crate_root, &remote) {
                return remote;
            }
            if ref_exists(crate_root, &b) {
                return b;
            }
        }
    }
    if ref_exists(crate_root, "origin/main") {
        "origin/main".to_string()
    } else {
        "main".to_string()
    }
}

/// Build the LCOV coverage command used by diff coverage (public for inspection/tests).
pub fn diff_coverage_command(options: &DiffOptions) -> Command {
    let (program, mut args, is_cargo) = match &options.command_argv {
        Some(argv) => {
            let is_cargo = argv.len() >= 2 && argv[0] == "cargo" && argv[1] == "llvm-cov";
            (argv[0].clone(), argv[1..].to_vec(), is_cargo)
        }
        None if options.coverage_command == "cargo-llvm-cov" => {
            ("cargo".to_string(), vec!["llvm-cov".to_string()], true)
        }
        None => (options.coverage_command.clone(), Vec::new(), false),
    };
    if is_cargo {
        push_unique_flag(&mut args, "--lcov");
        for flag in options.cargo.network_flags() {
            push_unique_flag(&mut args, flag);
        }
        push_extra_args(&mut args, &options.cargo.extra_args);
    }
    push_extra_args(&mut args, &options.extra_args);
    let mut cmd = Command::new(program);
    cmd.args(args);
    options.cargo.apply_offline_env(&mut cmd);
    crate::providers::sanitize_nested_coverage_env(&mut cmd);
    cmd
}

pub fn collect(crate_root: &Path, base_ref: &str, coverage_command: &str) -> Result<DiffCoverage> {
    collect_with_quiet(crate_root, base_ref, coverage_command, false)
}

/// Convenience wrapper threading `quiet` with default timeout/argv options.
pub fn collect_with_quiet(
    crate_root: &Path,
    base_ref: &str,
    coverage_command: &str,
    quiet: bool,
) -> Result<DiffCoverage> {
    let options = DiffOptions {
        coverage_command: coverage_command.to_string(),
        quiet,
        ..DiffOptions::default()
    };
    collect_with_options(crate_root, base_ref, &options)
}

pub fn collect_with_options(
    crate_root: &Path,
    base_ref: &str,
    options: &DiffOptions,
) -> Result<DiffCoverage> {
    let mut git_cmd = Command::new("git");
    git_cmd
        .args([
            "-c",
            "core.quotePath=false",
            "diff",
            "--unified=0",
            base_ref,
            "--",
            "*.rs",
        ])
        .current_dir(crate_root);
    crate::providers::sanitize_nested_coverage_env(&mut git_cmd);
    let diff_out = git_cmd
        .output()
        .context("failed to run git diff for diff coverage")?;
    if !diff_out.status.success() {
        anyhow::bail!(
            "git diff against '{base_ref}' failed: {}",
            String::from_utf8_lossy(&diff_out.stderr).trim()
        );
    }

    let mut cov_cmd = diff_coverage_command(options);
    cov_cmd.current_dir(crate_root);
    let cov_out = run_command_with_timeout(
        &mut cov_cmd,
        &options.coverage_command,
        "diff_coverage",
        options.timeout_secs,
    )?;
    if !cov_out.status.success() {
        anyhow::bail!(
            "coverage tool for diff coverage exited with {}: {}",
            cov_out.status,
            String::from_utf8_lossy(&cov_out.stderr)
                .chars()
                .take(1000)
                .collect::<String>()
        );
    }

    let diff_text = String::from_utf8_lossy(&diff_out.stdout);
    let lcov_text = String::from_utf8_lossy(&cov_out.stdout);
    let result = compute_from_texts(base_ref, &diff_text, &lcov_text);
    if !options.quiet {
        eprintln!(
            "diff_coverage: {:.1}% of {} changed executable lines covered (base {base_ref})",
            result.line_rate * 100.0,
            result.lines_changed
        );
    }
    Ok(result)
}
