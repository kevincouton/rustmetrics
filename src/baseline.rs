//! `--update-baseline` coverage ratchet (`#47`): comment-preserving numeric rewrite.

use crate::cli::Args;
use crate::config::{Config, ExitCodeMode};
use crate::config_lines::set_threshold_number;
use crate::errors::{ExitError, CONFIG_REMEDIATION};
use crate::model::Report;
use anyhow::Result;
use std::path::{Path, PathBuf};

/// Coverage threshold keys supported by `--baseline-keys`.
pub const BASELINE_KEYS: [&str; 4] = [
    "min_line_coverage",
    "min_branch_coverage",
    "min_function_coverage",
    "min_diff_coverage",
];
pub const DEFAULT_PRECISION: u32 = 2;
pub const MAX_PRECISION: u32 = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaselineOptions {
    pub keys: Vec<String>,
    pub allow_lower: bool,
    pub precision: u32,
}

impl BaselineOptions {
    pub fn from_args(args: &Args, mode: ExitCodeMode) -> Result<Self, ExitError> {
        let raw = args
            .baseline_keys
            .clone()
            .unwrap_or_else(|| vec!["min_line_coverage".to_string()]);
        let mut keys: Vec<String> = Vec::new();
        for item in raw {
            let k = item.trim();
            if k.is_empty() {
                return Err(ExitError::config(
                    "--baseline-keys must be a comma-separated list of non-empty key names",
                    CONFIG_REMEDIATION,
                )
                .with_mode(mode));
            }
            if !BASELINE_KEYS.contains(&k) {
                return Err(ExitError::config(
                    format!(
                        "unknown --baseline-keys entry `{k}`; valid keys: {}",
                        BASELINE_KEYS.join(", ")
                    ),
                    CONFIG_REMEDIATION,
                )
                .with_mode(mode));
            }
            if !keys.iter().any(|existing| existing == k) {
                keys.push(k.to_string());
            }
        }
        let precision = args.precision.unwrap_or(DEFAULT_PRECISION);
        if precision > MAX_PRECISION {
            return Err(ExitError::config(
                format!(
                    "invalid --precision {precision}: expected an integer in 0..={MAX_PRECISION}"
                ),
                CONFIG_REMEDIATION,
            )
            .with_mode(mode));
        }
        Ok(Self {
            keys,
            allow_lower: args.allow_lower,
            precision,
        })
    }
}

/// Floors a non-negative rate fraction to `precision` decimal places of the
/// stored fraction (e.g. `precision = 2` -> whole percentage points: `0.9352` -> `0.93`).
///
/// Uses exact integer arithmetic on the shortest decimal digits of `rate` (never
/// `(rate * 100.0).floor()`, which suffers from `0.29 * 100.0 = 28.999999...` float
/// representation bugs). Returns `(value, toml_literal)` where the literal always
/// has a decimal point so TOML deserializes it as float even at precision 0.
pub fn floor_rate(rate: f64, precision: u32) -> (f64, String) {
    let s = format!("{rate}");
    let (int_str, frac_str) = s.split_once('.').unwrap_or((s.as_str(), ""));
    let whole: u64 = int_str.parse().unwrap_or(0);
    let p = precision as usize;
    let mut padded = frac_str.to_string();
    while padded.len() < p {
        padded.push('0');
    }
    let kept = &padded[..p];
    let frac_val: u64 = if p == 0 { 0 } else { kept.parse().unwrap_or(0) };
    let scale = 10_u64.pow(precision);
    let value = (whole * scale + frac_val) as f64 / scale as f64;
    let literal = if p == 0 {
        format!("{whole}.0")
    } else {
        format!("{whole}.{kept}")
    };
    (value, literal)
}

/// Resolves the config file to rewrite using crate-local `Config::load_for_root`
/// candidates (`--config` -> `<crate_root>/.rustmetrics.toml` -> `<crate_root>/rustmetrics.toml`).
/// Refuses CWD fallback files or guessed new files without an explicit `--config`.
pub fn resolve_baseline_target(args: &Args, mode: ExitCodeMode) -> Result<PathBuf, ExitError> {
    if let Some(path) = &args.config {
        if path.is_file() {
            return Ok(path.clone());
        }
        return Err(ExitError::config(
            format!(
                "--update-baseline config file does not exist: {}",
                path.display()
            ),
            CONFIG_REMEDIATION,
        )
        .with_mode(mode));
    }
    for name in [".rustmetrics.toml", "rustmetrics.toml"] {
        let candidate = args.crate_root.join(name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(ExitError::config(
        format!(
            "refusing --update-baseline: no crate-local config found in {} (refusing to write CWD fallback or create a file outside crate root without explicit --config <path>)",
            args.crate_root.display()
        ),
        "pass --config <path> explicitly or place rustmetrics.toml inside the crate root",
    )
    .with_mode(mode))
}

fn measured_rate(report: &Report, key: &str) -> Option<f64> {
    match key {
        "min_line_coverage" => report.coverage.as_ref().map(|c| c.line_rate),
        "min_branch_coverage" => report.coverage.as_ref().and_then(|c| c.branch_rate),
        "min_function_coverage" => report.coverage.as_ref().and_then(|c| c.function_rate),
        "min_diff_coverage" => report.diff_coverage.as_ref().map(|d| d.line_rate),
        _ => None,
    }
}

fn effective_threshold(config: &Config, key: &str) -> Option<f64> {
    match key {
        "min_line_coverage" => config.thresholds.min_line_coverage,
        "min_branch_coverage" => config.thresholds.min_branch_coverage,
        "min_function_coverage" => config.thresholds.min_function_coverage,
        "min_diff_coverage" => config.thresholds.min_diff_coverage,
        _ => None,
    }
}

fn atomic_write(path: &Path, content: &[u8], mode: ExitCodeMode) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .map_or_else(|| "rustmetrics.toml".into(), |s| s.to_os_string());
    let tmp = parent.join(format!(
        ".{}.baseline-{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let write_res = std::fs::write(&tmp, content).and_then(|()| {
        if let Ok(meta) = std::fs::metadata(path) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, path)
    });
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(ExitError::tool(
            format!("failed to write baseline to {}: {e}", path.display()),
            "check file and directory permissions on the config file",
        )
        .with_mode(mode)
        .into());
    }
    Ok(())
}

struct PlannedChange {
    key: String,
    old_display: String,
    new_literal: String,
}

/// Validates and applies baseline updates in memory first (so any refusal leaves
/// the file 100% byte-identical), then writes atomically and prints the diff to stdout.
pub fn run_update(
    config: &Config,
    report: &Report,
    mode: ExitCodeMode,
    target: &Path,
    opts: &BaselineOptions,
) -> Result<()> {
    let original_bytes = std::fs::read(target).map_err(|e| {
        ExitError::tool(
            format!("failed to read config {}: {e}", target.display()),
            "check config file read permissions",
        )
        .with_mode(mode)
    })?;
    let original = String::from_utf8(original_bytes).map_err(|e| {
        ExitError::config(
            format!("config {} is not valid UTF-8: {e}", target.display()),
            CONFIG_REMEDIATION,
        )
        .with_mode(mode)
    })?;

    let mut work = original.clone();
    let mut changes: Vec<PlannedChange> = Vec::new();
    for key in &opts.keys {
        let rate = measured_rate(report, key).ok_or_else(|| {
            ExitError::config(
                format!(
                    "cannot update baseline `{key}`: metric is unmeasured (coverage disabled via --no-coverage, branch counters unavailable, or diff_base not configured)"
                ),
                "enable the relevant measurement (remove --no-coverage, enable branch, or pass --diff-base) before pinning its baseline",
            )
            .with_mode(mode)
        })?;
        let (proposed, literal) = floor_rate(rate, opts.precision);
        let (next_work, old_raw) = set_threshold_number(&work, key, &literal)
            .map_err(|msg| ExitError::config(msg, CONFIG_REMEDIATION).with_mode(mode))?;
        check_not_lower(
            effective_threshold(config, key),
            proposed,
            key,
            &literal,
            opts,
            mode,
        )
        .map_err(anyhow::Error::new)?;
        work = next_work;
        changes.push(PlannedChange {
            key: key.clone(),
            old_display: old_raw.unwrap_or_else(|| "unset".to_string()),
            new_literal: literal,
        });
    }

    if work != original {
        atomic_write(target, work.as_bytes(), mode)?;
    }
    println!(
        "updated {} (precision {})",
        target.display(),
        opts.precision
    );
    for c in &changes {
        println!("{}: {} -> {}", c.key, c.old_display, c.new_literal);
    }
    Ok(())
}

fn check_not_lower(
    existing: Option<f64>,
    proposed: f64,
    key: &str,
    literal: &str,
    opts: &BaselineOptions,
    mode: ExitCodeMode,
) -> Result<(), ExitError> {
    let Some(cur) = existing else {
        return Ok(());
    };
    if proposed < cur - 1e-12 && !opts.allow_lower {
        return Err(ExitError::config(
            format!(
                "measured {literal} ({}%) is below current gate {cur} ({}%) for {key}; run without --allow-lower blocked; add tests or pass --allow-lower to explicitly lower",
                proposed * 100.0,
                cur * 100.0
            ),
            "add tests to raise coverage or pass --allow-lower to explicitly lower the gate",
        )
        .with_mode(mode));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_rate_exact_decimals_and_tricky_floats() {
        assert_eq!(floor_rate(0.9352, 2), (0.93, "0.93".to_string()));
        assert_eq!(floor_rate(0.93526, 2), (0.93, "0.93".to_string()));
        assert_eq!(floor_rate(0.93526, 4), (0.9352, "0.9352".to_string()));
        assert_eq!(floor_rate(0.93526, 3), (0.935, "0.935".to_string()));
        assert_eq!(floor_rate(0.9352, 0), (0.0, "0.0".to_string()));
        assert_eq!(floor_rate(1.0, 0), (1.0, "1.0".to_string()));
        assert_eq!(floor_rate(1.0, 2), (1.0, "1.00".to_string()));
        assert_eq!(floor_rate(0.85, 2), (0.85, "0.85".to_string()));
        assert_eq!(floor_rate(0.29, 2), (0.29, "0.29".to_string()));
        assert_eq!(floor_rate(0.8499999999999999, 2).1, "0.84");
        for p in [0, 1, 2, 4] {
            let (v, text) = floor_rate(0.87654, p);
            assert!(v <= 0.87654, "never rounds up: {v} > 0.87654");
            assert!(text.contains('.'));
        }
    }
}
