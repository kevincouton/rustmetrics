use crate::model::DiffCoverage;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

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

fn is_missing_ref_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    [
        "bad revision",
        "unknown revision",
        "bad object",
        "could not parse object",
        "ambiguous argument",
        "invalid symmetric difference",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_hex_sha(s: &str) -> bool {
    s.len() >= 4 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn shell_quote(s: &str) -> String {
    let escaped = s.replace('\'', "'\\''");
    format!("'{escaped}'")
}

fn looks_like_tag(name: &str) -> bool {
    !name.contains('/')
        && name.starts_with('v')
        && name.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
}

/// Return `(remote, branch)` only for branch-like refs (never tags or hex SHAs).
/// Bare branch names (including `feature/foo`) default to `origin`; `origin/...`,
/// `upstream/...`, and explicit `refs/remotes/<remote>/<branch>` select a remote.
fn branch_target(base_ref: &str) -> Option<(String, String)> {
    if is_hex_sha(base_ref) || base_ref.starts_with("refs/tags/") || looks_like_tag(base_ref) {
        return None;
    }
    let (remote, branch) = if let Some(branch) = base_ref.strip_prefix("refs/heads/") {
        ("origin", branch)
    } else if let Some(rest) = base_ref.strip_prefix("refs/remotes/") {
        rest.split_once('/')?
    } else if let Some(rest) = base_ref.strip_prefix("origin/") {
        ("origin", rest)
    } else if let Some(rest) = base_ref.strip_prefix("upstream/") {
        ("upstream", rest)
    } else {
        ("origin", base_ref)
    };
    let valid = !remote.is_empty()
        && !branch.is_empty()
        && !branch.contains("refs/")
        && !is_hex_sha(branch);
    valid.then(|| (remote.to_string(), branch.to_string()))
}

fn fetch_hint_commands(base_ref: &str) -> String {
    let Some((remote, branch)) = branch_target(base_ref) else {
        return "git fetch --depth=100 origin (or git fetch --unshallow)".to_string();
    };
    let remote_q = shell_quote(&remote);
    let branch_q = shell_quote(&branch);
    let simple = format!("git fetch --depth=100 {remote_q} {branch_q}");
    if remote != "origin" {
        return simple;
    }
    let refspec = shell_quote(&format!(
        "+refs/heads/{branch}:refs/remotes/{remote}/{branch}"
    ));
    format!("{simple} or git fetch --depth=100 {remote_q} {refspec}")
}

/// Format a failed `git diff` error, appending shallow-clone remediation when the base ref is missing.
pub fn format_git_diff_error(base_ref: &str, stderr: &str, ref_missing: bool) -> String {
    let mut msg = format!("git diff against '{base_ref}' failed: {}", stderr.trim());
    if !ref_missing || !is_missing_ref_stderr(stderr) {
        return msg;
    }
    msg.push_str(&format!(
        "\nref '{base_ref}' not found locally; in shallow CI clones run: git fetch --unshallow (or set diff_base to a fetched ref). GitHub Actions: actions/checkout fetch-depth: 0. Targeted fetch: {}.",
        fetch_hint_commands(base_ref)
    ));
    msg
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

pub fn collect(crate_root: &Path, base_ref: &str, coverage_command: &str) -> Result<DiffCoverage> {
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
        let stderr = String::from_utf8_lossy(&diff_out.stderr);
        let ref_missing = !ref_exists(crate_root, base_ref);
        anyhow::bail!(format_git_diff_error(base_ref, &stderr, ref_missing));
    }

    let mut cov_cmd = if coverage_command == "cargo-llvm-cov" {
        let mut c = Command::new("cargo");
        c.args(["llvm-cov", "--lcov"]);
        c
    } else {
        Command::new(coverage_command)
    };
    cov_cmd.current_dir(crate_root);
    crate::providers::sanitize_nested_coverage_env(&mut cov_cmd);
    let cov_out = cov_cmd
        .output()
        .context("failed to run coverage tool for diff coverage")?;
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
    eprintln!(
        "diff_coverage: {:.1}% of {} changed executable lines covered (base {base_ref})",
        result.line_rate * 100.0,
        result.lines_changed
    );
    Ok(result)
}
