//! Gate-integrity governance (`--verify-gates-against` / `[governance]`, issue #46).
//!
//! Reads base config via `git show <REF>:<repo-relative-path>` without touching the
//! working tree and emits `gate_loosened` threshold violations for weakened gates.

use crate::cli::Args;
use crate::config::{Config, ExitCodeMode, GovernanceConfig};
use crate::config_lines::{find_key_line, find_section_line};
use crate::errors::{ExitError, CONFIG_REMEDIATION};
use crate::model::{Report, ThresholdViolation};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub const GATE_LOOSENED_THRESHOLD: &str = "gate_loosened";
pub const GOVERNANCE_REMEDIATION: &str =
    "restore threshold or get explicit maintainer override via governance.allow_relax";
const GIT_TOOL_REMEDIATION: &str = "verify the base ref exists in this checkout (run `git fetch origin` or `git rev-parse --verify <ref>`); in GitHub Actions set actions/checkout `fetch-depth: 0` so origin/main is not missing from a shallow clone";

/// One policy weakening found between base and current effective config.
#[derive(Debug, Clone, PartialEq)]
pub struct Loosening {
    pub key: String,
    pub base_text: String,
    pub current_text: String,
    pub actual: f64,
    pub limit: f64,
}

fn run_git(crate_root: &Path, git_args: &[&str]) -> std::io::Result<Output> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(crate_root).args(git_args);
    cmd.env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("LLVM_PROFILE_FILE")
        .env_remove("CARGO_LLVM_COV");
    crate::providers::sanitize_nested_coverage_env(&mut cmd);
    cmd.output()
}

fn config_exit(msg: String, mode: ExitCodeMode) -> anyhow::Error {
    ExitError::config(msg, CONFIG_REMEDIATION)
        .with_mode(mode)
        .into()
}

fn tool_exit(msg: String, mode: ExitCodeMode) -> anyhow::Error {
    ExitError::tool(msg, GIT_TOOL_REMEDIATION)
        .with_mode(mode)
        .into()
}

fn validate_ref(ref_name: &str) -> bool {
    !ref_name.is_empty()
        && ref_name.trim() == ref_name
        && !ref_name.starts_with('-')
        && !ref_name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
}

fn repo_root_for(crate_root: &Path, mode: ExitCodeMode) -> Result<PathBuf> {
    let out = run_git(crate_root, &["rev-parse", "--show-toplevel"])
        .map_err(|e| tool_exit(format!("governance: failed to run git: {e}"), mode))?;
    if !out.status.success() {
        return Err(tool_exit(
            format!(
                "governance: {} is not inside a git repository (needed for --verify-gates-against)",
                crate_root.display()
            ),
            mode,
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(PathBuf::from(text.trim()))
}

fn verify_ref_commit(crate_root: &Path, ref_name: &str, mode: ExitCodeMode) -> Result<()> {
    let spec = format!("{ref_name}^{{commit}}");
    let out = run_git(
        crate_root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &spec,
        ],
    )
    .map_err(|e| {
        tool_exit(
            format!("governance: failed to run git rev-parse: {e}"),
            mode,
        )
    })?;
    if out.status.success() {
        Ok(())
    } else {
        Err(tool_exit(
            format!(
                "governance base ref `{ref_name}` was not found in the git repository (fetch it first; shallow clones need full history)"
            ),
            mode,
        ))
    }
}

fn to_repo_relative(path: &Path, repo_root: &Path, canon_root: &Path) -> Option<PathBuf> {
    if path.is_absolute() {
        let cleaned = path
            .strip_prefix(canon_root)
            .or_else(|_| path.strip_prefix(repo_root));
        return cleaned.map(Path::to_path_buf).ok();
    }
    None
}

fn candidate_rel_paths(
    crate_root: &Path,
    config_source: Option<&Path>,
    repo_root: &Path,
) -> Vec<String> {
    let canon_root = std::fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let canon_crate =
        std::fs::canonicalize(crate_root).unwrap_or_else(|_| crate_root.to_path_buf());
    let mut list: Vec<PathBuf> = Vec::new();
    if let Some(src) = config_source {
        if let Some(rel) = to_repo_relative(src, repo_root, &canon_root) {
            list.push(rel);
        }
    }
    for name in [".rustmetrics.toml", "rustmetrics.toml"] {
        let abs = canon_crate.join(name);
        if let Ok(rel) = abs.strip_prefix(&canon_root) {
            list.push(rel.to_path_buf());
        }
    }
    list.push(PathBuf::from("rustmetrics.toml"));
    list.push(PathBuf::from(".rustmetrics.toml"));
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for rel in list {
        let s = rel.to_string_lossy().replace('\\', "/");
        if seen.insert(s.clone()) {
            out.push(s);
        }
    }
    out
}

/// Reads `<ref>:<rel>` from git; `Ok(None)` when that path does not exist at `ref`.
fn git_show_text(
    crate_root: &Path,
    ref_name: &str,
    rel: &str,
    mode: ExitCodeMode,
) -> Result<Option<String>> {
    let spec = format!("{ref_name}:{rel}");
    let out = run_git(crate_root, &["show", &spec])
        .map_err(|e| tool_exit(format!("governance: failed to run git show: {e}"), mode))?;
    if out.status.success() {
        Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()))
    } else {
        Ok(None)
    }
}

fn looks_like_rustmetrics_config(text: &str) -> Option<Config> {
    let value: toml::Value = toml::from_str(text).ok()?;
    let has_policy_table = ["thresholds", "providers", "governance"]
        .iter()
        .any(|k| value.get(k).is_some());
    if !has_policy_table {
        return None;
    }
    Config::from_toml_str(text).ok()
}

/// Parses `git diff --name-status -M -z` output into `(status, old_path, new_path)`
/// tuples. With `-z` each record is `STATUS\0path\0` (or `R<score>\0old\0new\0` for
/// renames/copies) with NO quoting/escaping of spaces or non-ASCII bytes. Token
/// alignment is always advanced by record shape, never broken by non-UTF8 paths.
fn parse_name_status_z(raw: &[u8]) -> Vec<(String, String, Option<String>)> {
    let tokens: Vec<&[u8]> = raw.split(|&b| b == 0).filter(|t| !t.is_empty()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let status = String::from_utf8_lossy(tokens[i]).into_owned();
        if status.starts_with('R') || status.starts_with('C') {
            let (Some(old_b), Some(new_b)) = (tokens.get(i + 1), tokens.get(i + 2)) else {
                break;
            };
            out.push((
                status,
                String::from_utf8_lossy(old_b).into_owned(),
                Some(String::from_utf8_lossy(new_b).into_owned()),
            ));
            i += 3;
        } else {
            let Some(path_b) = tokens.get(i + 1) else {
                break;
            };
            out.push((status, String::from_utf8_lossy(path_b).into_owned(), None));
            i += 2;
        }
    }
    out
}

fn read_policy_config_at(
    crate_root: &Path,
    base_ref: &str,
    rel: &str,
    mode: ExitCodeMode,
) -> Result<Option<(Config, String, String)>> {
    if let Some(text) = git_show_text(crate_root, base_ref, rel, mode)? {
        if let Some(cfg) = looks_like_rustmetrics_config(&text) {
            return Ok(Some((cfg, rel.to_string(), text)));
        }
    }
    Ok(None)
}

/// Fallback for a custom-path base config that was **deleted or renamed away**:
/// considers ONLY old paths with status `D` or rename source `R*` in
/// `git diff --name-status -M -z <base_ref> --` (working tree vs base). Pure
/// additions (`A`) and unrelated tracked `*.toml` never trigger the fallback.
///
/// Deterministic selection:
/// 1. A rename whose destination matches one of `rel_paths` wins directly.
/// 2. Otherwise all `D` / `R*` candidate paths (sorted lexically) that parse at
///    base as a policy `Config` must agree on the exact TOML text; a single unique
///    config is used.
/// 3. Multiple distinct policy configs are ambiguous — never pick one silently;
///    note it on stderr and return `None` so caller uses `Config::default()`.
fn find_tracked_base_config(
    crate_root: &Path,
    base_ref: &str,
    rel_paths: &[String],
    mode: ExitCodeMode,
) -> Result<Option<(Config, String, String)>> {
    let out = run_git(
        crate_root,
        &["diff", "--name-status", "-M", "-z", base_ref, "--"],
    )
    .map_err(|e| tool_exit(format!("governance: failed to run git diff: {e}"), mode))?;
    if !out.status.success() {
        return Ok(None);
    }
    let mut candidate_old_paths: Vec<String> = Vec::new();
    for (status, old_path, new_path) in parse_name_status_z(&out.stdout) {
        let is_delete = status == "D";
        let is_rename_source = status.starts_with('R');
        if !(is_delete || is_rename_source) || !is_candidate_toml_path(&old_path) {
            continue;
        }
        if is_rename_source
            && new_path
                .as_deref()
                .is_some_and(|new_rel| rel_paths.iter().any(|r| r == new_rel))
        {
            if let Some(found) = read_policy_config_at(crate_root, base_ref, &old_path, mode)? {
                eprintln!(
                    "governance: matched renamed base config `{old_path}` -> current path at base `{base_ref}`; comparing against it"
                );
                return Ok(Some(found));
            }
        }
        if !candidate_old_paths.contains(&old_path) {
            candidate_old_paths.push(old_path);
        }
    }
    candidate_old_paths.sort();
    let mut found: Vec<(Config, String, String)> = Vec::new();
    for rel in candidate_old_paths {
        if let Some(item) = read_policy_config_at(crate_root, base_ref, &rel, mode)? {
            if !found.iter().any(|(_, _, text)| text == &item.2) {
                found.push(item);
            }
        }
    }
    if found.len() == 1 {
        let (cfg, rel, text) = found.into_iter().next().unwrap();
        eprintln!(
            "governance: found deleted/renamed-away base config `{rel}` at base `{base_ref}` (candidate paths absent at base); comparing against it"
        );
        return Ok(Some((cfg, rel, text)));
    }
    if found.len() > 1 {
        eprintln!(
            "note: governance: multiple distinct deleted/renamed-away policy configs at base `{base_ref}` (ambiguous: refusing to pick one); using built-in Config::default()"
        );
    }
    Ok(None)
}

fn is_candidate_toml_path(p: &str) -> bool {
    p.ends_with(".toml")
        && !p.ends_with("Cargo.toml")
        && !p
            .split('/')
            .any(|seg| seg == ".cargo" || seg == "target" || seg == ".git")
}

fn read_base_config(
    crate_root: &Path,
    ref_name: &str,
    rel_paths: &[String],
    mode: ExitCodeMode,
) -> Result<(Config, Option<String>, Option<String>)> {
    for rel in rel_paths {
        if let Some(text) = git_show_text(crate_root, ref_name, rel, mode)? {
            let cfg = Config::from_toml_str(&text).map_err(|e| {
                config_exit(
                    format!("governance: base config {rel} at `{ref_name}` is invalid: {e:#}"),
                    mode,
                )
            })?;
            return Ok((cfg, Some(rel.clone()), Some(text)));
        }
    }
    if let Some((cfg, rel, text)) = find_tracked_base_config(crate_root, ref_name, rel_paths, mode)?
    {
        return Ok((cfg, Some(rel), Some(text)));
    }
    eprintln!(
        "governance: no config file found at base `{ref_name}`; comparing against built-in Config::default()"
    );
    Ok((Config::default(), None, None))
}

fn key_protected(protected: &[String], full_key: &str) -> bool {
    if protected.is_empty() {
        return true;
    }
    let short = full_key.strip_prefix("thresholds.");
    let prov_local = full_key.strip_prefix("providers.");
    protected.iter().any(|raw| {
        let p = raw.trim();
        p == full_key
            || short.is_some_and(|s| p == s)
            || prov_local.is_some_and(|s| p == s)
            || (full_key == "providers.dead_code.rustflags" && p == "rustflags")
            || (p == "thresholds" && short.is_some())
            || (p == "providers" && prov_local.is_some())
    })
}

fn raw_threshold_present(raw: Option<&str>, key: &str) -> bool {
    raw.and_then(|t| toml::from_str::<toml::Value>(t).ok())
        .is_some_and(|v| v.get("thresholds").and_then(|t| t.get(key)).is_some())
}

/// True when base explicitly set `thresholds.<key>` and current TOML omits the key.
/// Needed because `#[serde(default)]` silently fills `Some(0.80)`/`Some(100)`/`Some(0)`
/// when a key is deleted, hiding the removal in effective-value-only comparisons.
fn explicit_threshold_removed(base_raw: Option<&str>, cur_raw: Option<&str>, key: &str) -> bool {
    raw_threshold_present(base_raw, key) && !raw_threshold_present(cur_raw, key)
}

fn collect_min_thresholds(
    base: &crate::config::Thresholds,
    cur: &crate::config::Thresholds,
    base_raw: Option<&str>,
    cur_raw: Option<&str>,
    out: &mut Vec<(String, String, String, f64, f64)>,
) {
    let pairs = [
        (
            "min_line_coverage",
            base.min_line_coverage,
            cur.min_line_coverage,
        ),
        (
            "min_branch_coverage",
            base.min_branch_coverage,
            cur.min_branch_coverage,
        ),
        (
            "min_function_coverage",
            base.min_function_coverage,
            cur.min_function_coverage,
        ),
        (
            "min_diff_coverage",
            base.min_diff_coverage,
            cur.min_diff_coverage,
        ),
    ];
    for (key, b, c) in pairs {
        let removed = explicit_threshold_removed(base_raw, cur_raw, key);
        let loosened = removed
            || match (b, c) {
                (Some(bv), Some(cv)) => cv < bv,
                (Some(_), None) => true,
                (None, _) => false,
            };
        if loosened {
            let b_text = b.map_or_else(|| "unset".to_string(), |v| v.to_string());
            let c_text = c.map_or_else(|| "unset".to_string(), |v| v.to_string());
            let current_text = if removed {
                format!("unset (effective {c_text})")
            } else {
                c_text
            };
            out.push((
                format!("thresholds.{key}"),
                b_text,
                current_text,
                c.unwrap_or(0.0),
                b.unwrap_or(0.0),
            ));
        }
    }
}

fn collect_max_thresholds(
    base: &crate::config::Thresholds,
    cur: &crate::config::Thresholds,
    base_raw: Option<&str>,
    cur_raw: Option<&str>,
    out: &mut Vec<(String, String, String, f64, f64)>,
) {
    let pairs = [
        (
            "max_function_lines",
            base.max_function_lines,
            cur.max_function_lines,
        ),
        (
            "max_dead_code_items",
            base.max_dead_code_items,
            cur.max_dead_code_items,
        ),
        (
            "max_function_statements",
            base.max_function_statements,
            cur.max_function_statements,
        ),
        ("max_unused_deps", base.max_unused_deps, cur.max_unused_deps),
    ];
    for (key, b, c) in pairs {
        let removed = explicit_threshold_removed(base_raw, cur_raw, key);
        let loosened = removed
            || match (b, c) {
                (Some(bv), Some(cv)) => cv > bv,
                (Some(_), None) => true,
                (None, _) => false,
            };
        if loosened {
            let b_text = b.map_or_else(|| "unset".to_string(), |v| v.to_string());
            let c_text = c.map_or_else(|| "unset".to_string(), |v| v.to_string());
            let current_text = if removed {
                format!("unset (effective {c_text})")
            } else {
                c_text
            };
            out.push((
                format!("thresholds.{key}"),
                b_text,
                current_text,
                c.map_or(0.0, |v| v as f64),
                b.map_or(0.0, |v| v as f64),
            ));
        }
    }
}

fn collect_provider_rules(
    base: &Config,
    cur: &Config,
    out: &mut Vec<(String, String, String, f64, f64)>,
) {
    let enabled = [
        (
            "coverage",
            base.providers.coverage.enabled,
            cur.providers.coverage.enabled,
        ),
        (
            "dead_code",
            base.providers.dead_code.enabled,
            cur.providers.dead_code.enabled,
        ),
        (
            "function_size",
            base.providers.function_size.enabled,
            cur.providers.function_size.enabled,
        ),
        (
            "unused_deps",
            base.providers.unused_deps.enabled,
            cur.providers.unused_deps.enabled,
        ),
    ];
    for (name, b, c) in enabled {
        if b && !c {
            out.push((
                format!("providers.{name}.enabled"),
                b.to_string(),
                c.to_string(),
                0.0,
                1.0,
            ));
        }
    }
    if base.providers.coverage.branch && !cur.providers.coverage.branch {
        out.push((
            "providers.coverage.branch".to_string(),
            "true".to_string(),
            "false".to_string(),
            0.0,
            1.0,
        ));
    }
}

fn collect_command_and_rustflags_rules(
    base: &Config,
    cur: &Config,
    out: &mut Vec<(String, String, String, f64, f64)>,
) {
    let br = &base.providers.dead_code.rustflags;
    let cr = &cur.providers.dead_code.rustflags;
    if br != cr && rustflags_weakened(br, cr) {
        out.push((
            "providers.dead_code.rustflags".to_string(),
            format!("\"{br}\""),
            format!("\"{cr}\""),
            0.0,
            1.0,
        ));
    }
    let bc = &base.providers.coverage.command;
    let cc = &cur.providers.coverage.command;
    if bc != cc {
        out.push((
            "providers.coverage.command".to_string(),
            format!("\"{bc}\""),
            format!("\"{cc}\""),
            0.0,
            1.0,
        ));
    }
    if (base.providers.unused_deps.enabled || cur.providers.unused_deps.enabled)
        && base.providers.unused_deps.command != cur.providers.unused_deps.command
    {
        out.push((
            "providers.unused_deps.command".to_string(),
            format!("\"{}\"", base.providers.unused_deps.command),
            format!("\"{}\"", cur.providers.unused_deps.command),
            0.0,
            1.0,
        ));
    }
}

fn rustflags_weakened(base: &str, current: &str) -> bool {
    let suspicious = current.split_whitespace().any(|t| {
        t == "-A"
            || t.starts_with("-A")
            || t == "--allow"
            || t.starts_with("--allow=")
            || t == "--cap-lints"
            || t.starts_with("--cap-lints=")
    });
    suspicious || (base.contains("dead_code") && !current.contains("dead_code"))
}

/// Pure policy diff between base and current config, honoring `protected_keys`.
/// `base_raw` / `cur_raw` are the raw TOML texts (None when no config file exists),
/// used to detect deleted explicit keys hidden by serde defaults.
pub fn evaluate_loosenings(
    base: &Config,
    base_raw: Option<&str>,
    current: &Config,
    cur_raw: Option<&str>,
    gov: &GovernanceConfig,
) -> Vec<Loosening> {
    let mut raw = Vec::new();
    collect_min_thresholds(
        &base.thresholds,
        &current.thresholds,
        base_raw,
        cur_raw,
        &mut raw,
    );
    collect_max_thresholds(
        &base.thresholds,
        &current.thresholds,
        base_raw,
        cur_raw,
        &mut raw,
    );
    collect_provider_rules(base, current, &mut raw);
    collect_command_and_rustflags_rules(base, current, &mut raw);
    raw.into_iter()
        .filter(|(key, _, _, _, _)| key_protected(&gov.protected_keys, key))
        .map(|(key, base_text, current_text, actual, limit)| Loosening {
            key,
            base_text,
            current_text,
            actual,
            limit,
        })
        .collect()
}

fn fallback_section(full_key: &str) -> &str {
    if full_key.starts_with("thresholds.") {
        "thresholds"
    } else if full_key.starts_with("providers.") {
        "providers"
    } else {
        ""
    }
}

fn effective_base_ref<'a>(args: &'a Args, config: &'a Config) -> Option<&'a str> {
    args.verify_gates_against
        .as_deref()
        .or(config.governance.verify_against.as_deref())
}

/// Fast pre-flight validation (ref syntax, git repo presence, base ref commit) run
/// BEFORE providers execute so bad/missing refs fail with exit 2/3 immediately.
/// Does nothing (zero git calls) when governance is disabled.
pub fn preflight_gate_governance(args: &Args, config: &Config) -> Result<()> {
    let Some(base_ref) = effective_base_ref(args, config) else {
        return Ok(());
    };
    let mode = args.exit_code_mode.unwrap_or(config.exit_codes.mode);
    if !validate_ref(base_ref) {
        return Err(config_exit(
            format!(
                "invalid governance base ref `{base_ref}`: ref must be non-empty and cannot start with `-` or contain whitespace/control characters"
            ),
            mode,
        ));
    }
    repo_root_for(&args.crate_root, mode)?;
    verify_ref_commit(&args.crate_root, base_ref, mode)?;
    Ok(())
}

/// Runs gate-integrity governance and appends `gate_loosened` entries to `report`.
pub fn apply_gate_governance(
    report: &mut Report,
    args: &Args,
    config: &Config,
    config_source: Option<&Path>,
) -> Result<()> {
    // Ref preflight already ran in `lib.rs::run` before `Runner::run()` (M-4);
    // do not re-run `preflight_gate_governance` here and spawn duplicate git calls.
    let Some(base_ref) = effective_base_ref(args, config) else {
        return Ok(());
    };
    let mode = args.exit_code_mode.unwrap_or(config.exit_codes.mode);
    let repo_root = repo_root_for(&args.crate_root, mode)?;
    let rel_paths = candidate_rel_paths(&args.crate_root, config_source, &repo_root);
    let (base_config, base_rel_path, base_text) =
        read_base_config(&args.crate_root, base_ref, &rel_paths, mode)?;
    let cur_text = config_source.and_then(|p| std::fs::read_to_string(p).ok());

    if base_config.diff_base != config.diff_base {
        eprintln!(
            "note: governance: diff_base changed ({:?} -> {:?}) — informational only, not a loosening",
            base_config.diff_base, config.diff_base
        );
    }
    let loosenings = evaluate_loosenings(
        &base_config,
        base_text.as_deref(),
        config,
        cur_text.as_deref(),
        &config.governance,
    );
    if loosenings.is_empty() {
        return Ok(());
    }
    if config.governance.allow_relax {
        eprintln!(
            "note: governance: {} gate loosening(s) allowed by governance.allow_relax = true",
            loosenings.len()
        );
        return Ok(());
    }

    let canon_root = std::fs::canonicalize(&repo_root).unwrap_or_else(|_| repo_root.clone());
    let file = match config_source {
        Some(src) => {
            to_repo_relative(src, &repo_root, &canon_root).unwrap_or_else(|| src.to_path_buf())
        }
        None => base_rel_path
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("rustmetrics.toml")),
    };
    let line_source = cur_text.as_deref().or(base_text.as_deref());
    push_loosening_violations(report, &loosenings, base_ref, &file, line_source);
    Ok(())
}

fn push_loosening_violations(
    report: &mut Report,
    loosenings: &[Loosening],
    base_ref: &str,
    file: &Path,
    cur_text: Option<&str>,
) {
    for l in loosenings {
        let line = cur_text
            .and_then(|text| {
                find_key_line(text, &l.key)
                    .or_else(|| find_section_line(text, fallback_section(&l.key)))
            })
            .unwrap_or(1);
        let loc_note = if cur_text.is_some() {
            format!(", current config {}:{line}", file.display())
        } else {
            format!(", config {}", file.display())
        };
        let detail = format!(
            "{}: {} -> {} (loosened vs base {base_ref}{loc_note}); {GOVERNANCE_REMEDIATION}",
            l.key, l.base_text, l.current_text
        );
        report.threshold_violations.push(ThresholdViolation {
            threshold: GATE_LOOSENED_THRESHOLD.to_string(),
            actual: l.actual,
            limit: l.limit,
            detail,
            file: Some(file.to_path_buf()),
            line: Some(line),
            member: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_status_z_parser_handles_renames_spaces_and_non_utf8_alignment() {
        let mut raw: Vec<u8> = b"A\0added.toml\0R060\0old dir/\xffbad.toml\0new dir/good name.toml\0D\0del path/\xc3\xa9.toml\0M\tweird\0mod.toml\0"
            .to_vec();
        let parsed = parse_name_status_z(&raw);
        assert_eq!(parsed.len(), 4, "{parsed:?}");
        assert_eq!(parsed[0], ("A".to_string(), "added.toml".to_string(), None));
        assert_eq!(parsed[1].0, "R060");
        assert_eq!(parsed[1].2.as_deref(), Some("new dir/good name.toml"));
        assert_eq!(
            parsed[2],
            ("D".to_string(), "del path/é.toml".to_string(), None)
        );
        assert_eq!(parsed[3].0, "M\tweird");
        assert_eq!(parsed[3].1, "mod.toml");
        raw.truncate(raw.len() - 1); // unterminated trailing record never panics
        assert!(parse_name_status_z(&raw).len() <= 4);
    }

    #[test]
    fn ref_validation_blocks_flag_injection_and_whitespace() {
        assert!(validate_ref("origin/main"));
        assert!(validate_ref("1134dc2bdd3d08547521350d040adadfba11a6fa"));
        assert!(!validate_ref("--output=/tmp/x"));
        assert!(!validate_ref("-o"));
        assert!(!validate_ref(""));
        assert!(!validate_ref(" origin/main"));
        assert!(!validate_ref("origin/main extra"));
    }

    #[test]
    fn rustflags_weakening_detects_allow_and_cap_lints() {
        assert!(rustflags_weakened("-W dead_code", "-A dead_code"));
        assert!(rustflags_weakened("-W dead_code", "--cap-lints allow"));
        assert!(rustflags_weakened("-W dead_code", ""));
        assert!(!rustflags_weakened("-W dead_code", "-W dead_code"));
        assert!(!rustflags_weakened("-W dead_code", "-D dead_code"));
    }

    #[test]
    fn protected_keys_filter_and_allow_relax_semantics() {
        let mut base = Config::default();
        base.thresholds.min_line_coverage = Some(0.9);
        base.thresholds.max_function_lines = Some(100);
        let mut cur = base.clone();
        cur.thresholds.min_line_coverage = Some(0.5);
        cur.thresholds.max_function_lines = Some(200);
        assert_eq!(
            evaluate_loosenings(&base, None, &cur, None, &GovernanceConfig::default()).len(),
            2
        );

        let only_line = GovernanceConfig {
            protected_keys: vec!["min_line_coverage".into()],
            ..GovernanceConfig::default()
        };
        let filtered = evaluate_loosenings(&base, None, &cur, None, &only_line);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].key, "thresholds.min_line_coverage");
    }

    #[test]
    fn every_accepted_protected_key_alias_protects_at_least_one_key() {
        let mut base = Config::default();
        base.thresholds.min_line_coverage = Some(0.9);
        base.thresholds.min_branch_coverage = Some(0.9);
        base.thresholds.min_function_coverage = Some(0.9);
        base.thresholds.min_diff_coverage = Some(0.9);
        base.thresholds.max_function_lines = Some(50);
        base.thresholds.max_function_statements = Some(20);
        base.thresholds.max_dead_code_items = Some(0);
        base.thresholds.max_unused_deps = Some(0);
        base.providers.coverage.branch = true;
        base.providers.unused_deps.enabled = true;

        let mut cur2 = base.clone();
        cur2.thresholds.min_line_coverage = Some(0.5);
        cur2.thresholds.min_branch_coverage = Some(0.5);
        cur2.thresholds.min_function_coverage = Some(0.5);
        cur2.thresholds.min_diff_coverage = Some(0.5);
        cur2.thresholds.max_function_lines = Some(200);
        cur2.thresholds.max_function_statements = Some(90);
        cur2.thresholds.max_dead_code_items = Some(5);
        cur2.thresholds.max_unused_deps = Some(5);
        cur2.providers.coverage.enabled = false;
        cur2.providers.dead_code.enabled = false;
        cur2.providers.function_size.enabled = false;
        cur2.providers.unused_deps.enabled = false;
        cur2.providers.coverage.branch = false;
        cur2.providers.coverage.command = "evil-wrapper".to_string();
        cur2.providers.dead_code.rustflags = "-A dead_code".to_string();
        cur2.providers.unused_deps.command = "evil-machete".to_string();

        let all_keys: Vec<String> =
            evaluate_loosenings(&base, None, &cur2, None, &GovernanceConfig::default())
                .into_iter()
                .map(|l| l.key)
                .collect();
        assert!(all_keys.len() >= 14, "all rule families fire: {all_keys:?}");

        for entry in crate::config::valid_protected_key_names() {
            let list = vec![entry.clone()];
            assert!(
                all_keys.iter().any(|k| key_protected(&list, k)),
                "validated alias `{entry}` must protect at least one policy key"
            );
        }
    }
}
