use crate::config::{DiffMode, DEFAULT_TIMEOUT_SECS};
use crate::model::{relative_posix_path, DiffCoverage};
pub use crate::providers::coverage::LineHitMap;
use crate::providers::exec::{
    apply_jobs_env, push_extra_args, push_unique_flag, run_command_with_timeout, CargoOptions,
};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Options for diff-coverage collection (defaults preserve historical behavior).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffOptions {
    pub coverage_command: String,
    pub command_argv: Option<Vec<String>>,
    pub extra_args: Vec<String>,
    pub timeout_secs: u64,
    pub cargo: CargoOptions,
    pub quiet: bool,
    pub diff_mode: DiffMode,
    pub include_untracked: bool,
    /// Optional `--jobs` budget for standalone diff `llvm-cov` runs (`CARGO_BUILD_JOBS`).
    pub jobs: Option<usize>,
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
            diff_mode: DiffMode::WorkingTree,
            include_untracked: false,
            jobs: None,
        }
    }
}

/// Parse unified=0 git diff text into added line numbers per new-file path.
/// Handles both `+++ b/path` and git C-quoted `+++ "b/path"` headers (`\"`, `\\`,
/// `\n`, `\t`, `\NNN` octal escapes), skips `/dev/null` deletions, and strips `b/`.
pub fn parse_added_lines(diff: &str) -> BTreeMap<PathBuf, BTreeSet<u64>> {
    let mut result: BTreeMap<PathBuf, BTreeSet<u64>> = BTreeMap::new();
    let mut current_file: Option<PathBuf> = None;
    let mut new_line: u64 = 0;
    let mut in_hunk = false;

    for raw in diff.lines() {
        if let Some(rest) = raw.strip_prefix("+++ ") {
            current_file = diff_new_path(rest).map(PathBuf::from);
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

fn diff_new_path(rest: &str) -> Option<String> {
    let rest = rest.trim_end_matches('\r');
    if rest == "/dev/null" {
        return None;
    }
    let decoded = if let Some(quoted) = rest.strip_prefix('"') {
        unquote_git_quoted_body(quoted)?
    } else {
        rest.to_string()
    };
    if decoded == "/dev/null" {
        return None;
    }
    let rel = decoded.strip_prefix("b/").unwrap_or(&decoded);
    if rel.is_empty() {
        None
    } else {
        Some(rel.to_string())
    }
}

/// Decode the inside of a git C-style double-quoted path (after the opening `"`).
/// Decodes escape sequences to raw bytes first (so octal UTF-8 sequences like
/// `\303\251` become `é`), then converts to a string without ever panicking on
/// malformed UTF-8, unknown escapes, or a trailing backslash.
fn unquote_git_quoted_body(body: &str) -> Option<String> {
    let mut chars = body.chars().peekable();
    let mut bytes: Vec<u8> = Vec::new();
    let mut closed = false;
    while let Some(c) = chars.next() {
        if c == '"' {
            closed = true;
            break;
        }
        if c != '\\' {
            let mut buf = [0u8; 4];
            bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match chars.next() {
            None => break,
            Some('a') => bytes.push(0x07),
            Some('b') => bytes.push(0x08),
            Some('f') => bytes.push(0x0c),
            Some('n') => bytes.push(b'\n'),
            Some('r') => bytes.push(b'\r'),
            Some('t') => bytes.push(b'\t'),
            Some('v') => bytes.push(0x0b),
            Some('\\') => bytes.push(b'\\'),
            Some('"') => bytes.push(b'"'),
            Some(first @ '0'..='7') => {
                let mut val = first.to_digit(8).unwrap_or(0);
                for _ in 0..2 {
                    let Some(next) = chars.peek().and_then(|ch| ch.to_digit(8)) else {
                        break;
                    };
                    val = val * 8 + next;
                    chars.next();
                }
                bytes.push(val as u8);
            }
            Some(other) => {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    if !closed {
        return None;
    }
    match String::from_utf8(bytes) {
        Ok(s) => Some(s),
        Err(err) => Some(String::from_utf8_lossy(err.as_bytes()).into_owned()),
    }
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

fn find_line_hits<'a>(map: &'a LineHitMap, relative: &Path) -> Option<&'a BTreeMap<u64, u64>> {
    if let Some(hits) = map.get(relative) {
        return Some(hits);
    }
    // Defensive fallback ONLY for an unambiguous (unique) suffix match — never bridge bases arbitrarily.
    let mut matches = map.iter().filter(|(k, _)| {
        k.components().count() > relative.components().count() && k.ends_with(relative)
    });
    let (_, first) = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(first)
}

fn compute_from_added(
    base_ref: &str,
    added: &BTreeMap<PathBuf, BTreeSet<u64>>,
    line_hits: &LineHitMap,
) -> DiffCoverage {
    let mut changed: u64 = 0;
    let mut covered: u64 = 0;
    for (file, lines) in added {
        let Some(hits_for_file) = find_line_hits(line_hits, file) else {
            continue;
        };
        for ln in lines {
            if let Some(hits) = hits_for_file.get(ln) {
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

/// Compute diff coverage from unified diff text and LCOV text. Pure & unit-testable.
pub fn compute_from_texts(base_ref: &str, diff_text: &str, lcov_text: &str) -> DiffCoverage {
    compute_from_added(
        base_ref,
        &parse_added_lines(diff_text),
        &parse_lcov(lcov_text),
    )
}

/// Compute diff coverage by intersecting added/untracked line numbers with per-line
/// hit counts (from full JSON segments or an LCOV tracefile). Pure & unit-testable.
pub fn compute_from_line_hits(
    base_ref: &str,
    added: &BTreeMap<PathBuf, BTreeSet<u64>>,
    line_hits: &LineHitMap,
) -> DiffCoverage {
    compute_from_added(base_ref, added, line_hits)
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

/// Build the LCOV coverage command used for standalone diff coverage (public for inspection/tests).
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
    apply_jobs_env(&mut cmd, options.jobs);
    crate::providers::sanitize_nested_coverage_env(&mut cmd);
    cmd
}

fn git_command(crate_root: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(crate_root);
    crate::providers::sanitize_nested_coverage_env(&mut cmd);
    cmd
}

fn base_commit_sha(crate_root: &Path, base_ref: &str) -> Result<String> {
    let rev_spec = format!("{base_ref}^{{commit}}");
    let out = git_command(
        crate_root,
        &["rev-parse", "--verify", "--quiet", rev_spec.as_str()],
    )
    .output()
    .context("failed to run git rev-parse for diff coverage")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = if stderr.trim().is_empty() {
            format!("fatal: bad revision '{base_ref}'")
        } else {
            stderr.trim().to_string()
        };
        let ref_missing = !ref_exists(crate_root, base_ref);
        anyhow::bail!(format_git_diff_error(base_ref, &detail, ref_missing));
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if sha.is_empty() {
        anyhow::bail!(
            "git diff against '{base_ref}' failed: git rev-parse returned empty commit sha"
        );
    }
    Ok(sha)
}

fn diff_target_commit(crate_root: &Path, base_ref: &str, mode: DiffMode) -> Result<String> {
    let base_sha = base_commit_sha(crate_root, base_ref)?;
    if mode == DiffMode::WorkingTree {
        return Ok(base_sha);
    }
    let out = git_command(crate_root, &["merge-base", base_sha.as_str(), "HEAD"])
        .output()
        .context("failed to run git merge-base for diff coverage")?;
    if !out.status.success() {
        anyhow::bail!(
            "git diff against '{base_ref}' failed: git merge-base failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if sha.is_empty() {
        anyhow::bail!("git diff against '{base_ref}' failed: git merge-base returned empty sha");
    }
    Ok(sha)
}

/// Validate the diff base ref (and merge-base with `HEAD` in merge-base mode) without
/// running `git diff` or spawning any coverage command. Returns target sha on success.
pub fn preflight_diff_base(crate_root: &Path, base_ref: &str, mode: DiffMode) -> Result<String> {
    diff_target_commit(crate_root, base_ref, mode)
}

/// Git worktree prefix of `crate_root` relative to `git rev-parse --show-toplevel`
/// (e.g. `"sub/"` for a subdirectory crate root, `""` at the git top level).
fn git_prefix_for_root(crate_root: &Path) -> Result<String> {
    let out = git_command(
        crate_root,
        &["-c", "core.quotePath=false", "rev-parse", "--show-prefix"],
    )
    .output()
    .context("failed to run git rev-parse --show-prefix for diff coverage")?;
    if !out.status.success() {
        anyhow::bail!(
            "git rev-parse --show-prefix failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .trim_end_matches(['\r', '\n'])
        .to_string())
}

/// Convert a git-top-level-relative path into a canonical `crate_root`-relative
/// `PathBuf` key (POSIX `/` components, no `.`/`..`). Paths outside `crate_root`
/// (not starting with `prefix`) or escaping via `..` return `None`.
fn crate_relative_key(repo_rel: &str, prefix: &str) -> Option<PathBuf> {
    let rel = repo_rel.strip_prefix(prefix)?;
    let mut out = PathBuf::new();
    for part in rel.split('/') {
        match part {
            "" | "." => continue,
            ".." => return None,
            other => out.push(other),
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

fn untracked_added_lines(
    crate_root: &Path,
    prefix: &str,
) -> Result<BTreeMap<PathBuf, BTreeSet<u64>>> {
    // `--full-name` makes git ls-files paths git-top-level-relative (same base as git diff).
    let out = git_command(
        crate_root,
        &[
            "-c",
            "core.quotePath=false",
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--full-name",
            "--",
            "*.rs",
        ],
    )
    .output()
    .context("failed to run git ls-files for untracked diff lines")?;
    if !out.status.success() {
        anyhow::bail!(
            "git ls-files for untracked files failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let mut out_map: BTreeMap<PathBuf, BTreeSet<u64>> = BTreeMap::new();
    for raw_path in out.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let Some(rel) = crate_relative_key(&String::from_utf8_lossy(raw_path), prefix) else {
            continue;
        };
        let Ok(bytes) = std::fs::read(crate_root.join(&rel)) else {
            continue;
        };
        let count = file_line_count(&bytes);
        if count > 0 {
            out_map.entry(rel).or_default().extend(1..=count);
        }
    }
    Ok(out_map)
}

/// Normalize LCOV `SF:` keys into `crate_root`-relative keys, dropping files outside
/// `crate_root` so standalone LCOV shares the exact key space of `collect_added_lines`
/// and `line_hits` (never relying on suffix matching between sibling crates).
fn lcov_hits_for_root(crate_root: &Path, lcov: LineHitMap) -> LineHitMap {
    let root = std::path::absolute(crate_root).unwrap_or_else(|_| crate_root.to_path_buf());
    let mut out = LineHitMap::new();
    for (path, hits) in lcov {
        let candidate = if path.is_absolute() {
            path
        } else {
            root.join(&path)
        };
        if let Some(rel) = relative_posix_path(&candidate, &root) {
            if !rel.is_empty() && rel != ".." && !rel.starts_with("../") {
                out.insert(PathBuf::from(rel), hits);
            }
        }
    }
    out
}

fn file_line_count(bytes: &[u8]) -> u64 {
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count() as u64;
    newlines + u64::from(!bytes.is_empty() && !bytes.ends_with(b"\n"))
}

/// Collect added line numbers per `.rs` file for `diff_mode`, optionally merging untracked
/// `.rs` files (lines `1..=N` still intersected with executable line hits by the caller).
///
/// Merge-base subtlety: `git diff` hunk `+start,count` numbers refer to the working tree
/// file, and `cargo llvm-cov` measures the working tree file. Diffing `<merge_base_sha>`
/// against the working tree (`git diff <merge_base_sha>` — NOT `<base>...HEAD`) maps every
/// `+` line number directly to the working tree file AND includes uncommitted working-tree
/// edits, whereas `<base>...HEAD` diffs committed `HEAD` only and can shift line numbers
/// relative to working-tree coverage.
pub fn collect_added_lines(
    crate_root: &Path,
    base_ref: &str,
    options: &DiffOptions,
) -> Result<BTreeMap<PathBuf, BTreeSet<u64>>> {
    let target_commit = diff_target_commit(crate_root, base_ref, options.diff_mode)?;
    let diff_out = git_command(
        crate_root,
        &[
            "-c",
            "core.quotePath=false",
            "diff",
            "--unified=0",
            target_commit.as_str(),
            "--",
            "*.rs",
        ],
    )
    .output()
    .context("failed to run git diff for diff coverage")?;
    if !diff_out.status.success() {
        let stderr = String::from_utf8_lossy(&diff_out.stderr);
        let ref_missing = !ref_exists(crate_root, base_ref);
        anyhow::bail!(format_git_diff_error(base_ref, &stderr, ref_missing));
    }
    // Single path-boundary normalization: every returned key is `crate_root`-relative.
    let prefix = git_prefix_for_root(crate_root)?;
    let mut added: BTreeMap<PathBuf, BTreeSet<u64>> = BTreeMap::new();
    for (file, lines) in parse_added_lines(&String::from_utf8_lossy(&diff_out.stdout)) {
        if let Some(key) = crate_relative_key(&file.to_string_lossy(), &prefix) {
            added.entry(key).or_default().extend(lines);
        }
    }
    if options.include_untracked {
        for (file, lines) in untracked_added_lines(crate_root, &prefix)? {
            added.entry(file).or_default().extend(lines);
        }
    }
    Ok(added)
}

fn emit_diff_progress(result: &DiffCoverage, quiet: bool) {
    if !quiet {
        eprintln!(
            "diff_coverage: {:.1}% of {} changed executable lines covered (base {})",
            result.line_rate * 100.0,
            result.lines_changed,
            result.base_ref
        );
    }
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

/// Compute diff coverage using already-collected line hit counts — runs git diff only,
/// NEVER spawns a `cargo llvm-cov` subprocess (single-pass coverage sharing).
pub fn collect_from_line_hits(
    crate_root: &Path,
    base_ref: &str,
    line_hits: &LineHitMap,
    options: &DiffOptions,
) -> Result<DiffCoverage> {
    let added = collect_added_lines(crate_root, base_ref, options)?;
    let result = compute_from_line_hits(base_ref, &added, line_hits);
    emit_diff_progress(&result, options.quiet);
    Ok(result)
}

/// Standalone diff coverage with its own `cargo llvm-cov --lcov` run. Used only when
/// whole-crate coverage is disabled (`--no-coverage`) or a custom live coverage command
/// returns no segment data; normal coverage+diff runs share one pass via `collect_from_line_hits`.
pub fn collect_with_options(
    crate_root: &Path,
    base_ref: &str,
    options: &DiffOptions,
) -> Result<DiffCoverage> {
    let added = collect_added_lines(crate_root, base_ref, options)?;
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
    let lcov_map = lcov_hits_for_root(
        crate_root,
        parse_lcov(&String::from_utf8_lossy(&cov_out.stdout)),
    );
    let result = compute_from_added(base_ref, &added, &lcov_map);
    emit_diff_progress(&result, options.quiet);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unquotes_git_c_style_paths_with_spaces_quotes_octals_and_escapes() {
        let diff = concat!(
            "--- /dev/null\n+++ \"b/src/my file.rs\"\n@@ -0,0 +1,2 @@\n+a\n+b\n",
            "+++ \"b/src/a\\\"b\\\\c.rs\"\n@@ -0,0 +1,1 @@\n+x\n",
            "+++ \"b/src/caf\\303\\251.rs\"\n@@ -0,0 +1,1 @@\n+y\n",
            "+++ \"b/src/new\\nline\\012x\\t\\y.rs\"\n@@ -0,0 +1,1 @@\n+z\n",
            "--- a/src/gone.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-old\n",
            "+++ b/src/unquoted space.rs\n@@ -0,0 +1,1 @@\n+u\n",
            "+++ \"b/src/unclosed\\\"\n@@ -0,0 +1,1 @@\n+q\n",
            "+++ \"b/src/trailingbackslash\\\\\" \n"
        );
        let added = parse_added_lines(diff);
        assert_eq!(
            added.get(Path::new("src/my file.rs")).map(|s| s.len()),
            Some(2)
        );
        assert!(added.contains_key(Path::new("src/a\"b\\c.rs")));
        assert!(added.contains_key(Path::new("src/café.rs")));
        assert!(added.contains_key(Path::new("src/unquoted space.rs")));
        assert!(!added.contains_key(Path::new("/dev/null")));
        // Escaped newline/tab bytes and unknown escape never panic; path decoded or safely skipped.
        assert!(added.keys().all(|p| !p.to_string_lossy().is_empty()));
        let newline_paths: Vec<_> = added
            .keys()
            .filter(|p| p.to_string_lossy().contains("new\nline"))
            .collect();
        assert_eq!(
            newline_paths.len(),
            1,
            "decoded \\n and \\012 paths: {added:?}"
        );
    }

    #[test]
    fn unquote_never_panics_on_invalid_utf8_octal_or_trailing_backslash() {
        let diff = "+++ \"b/src/bad\\377\\000\\777\\\"\n@@ -0,0 +1,1 @@\n+x\n+++ \"b/src/dangling\\\n@@ -0,0 +1,1 @@\n+y\n";
        let added = parse_added_lines(diff);
        assert!(added.len() <= 2);
    }
}
