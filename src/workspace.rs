//! Workspace-mode orchestration (`--workspace`, `-p/--package`, `--exclude`).
//!
//! Enumerates Cargo workspace members via `cargo metadata --no-deps --format-version 1`,
//! runs one shared `cargo llvm-cov --workspace --json` pass, slices segment line hits per
//! member by manifest-dir prefix, and runs dead-code / function-size / unused-deps providers
//! per member. Exit-code policy stays in `lib.rs::finish_run` (violations -> 1 in both
//! standard and legacy modes; partial-on-error precedence 1 > 4 > 3 > 0 fail-open).

use crate::cli::Args;
use crate::config::{Config, ExitCodeMode, Thresholds, DEFAULT_TIMEOUT_SECS};
use crate::diff::{self, DiffOptions, LineHitMap};
use crate::errors::{ExitError, TIMEOUT_REMEDIATION};
use crate::model::{
    CoverageSummary, DeadCodeItem, DiffCoverage, FileCoverage, FunctionMetric, MemberReport,
    ProviderErrorInfo, Report, ReportMeta, TimingsMs, UnusedDependency,
};
use crate::partial;
use crate::providers::coverage::CoverageProvider;
use crate::providers::dead_code::DeadCodeProvider;
use crate::providers::exec::{
    apply_jobs_env, push_unique_flag, run_command_with_timeout, CargoOptions,
};
use crate::providers::function_size::FunctionSizeProvider;
use crate::providers::unused_deps::UnusedDepsProvider;
use crate::providers::{MetricError, MetricProvider, ProviderOutput};
use crate::runner::{self, SUMMARY_ONLY_DIFF_MSG, SUMMARY_ONLY_DIFF_REMEDIATION};
use anyhow::Result;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// True when workspace mode is requested explicitly (`--workspace`) or implied
/// by member-selection flags (`--package`/`-p`, `--exclude`).
pub fn is_workspace_run(args: &Args) -> bool {
    args.workspace || !args.package.is_empty() || !args.exclude.is_empty()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkspaceMember {
    name: String,
    manifest_dir: String,
    abs_dir: PathBuf,
}

#[derive(Debug)]
struct WorkspaceInventory {
    workspace_root: PathBuf,
    members: Vec<WorkspaceMember>,
}

struct WorkspaceCoverage {
    line_hits: Option<LineHitMap>,
    files: Vec<FileCoverage>,
    failed: bool,
    ran: bool,
    elapsed_ms: u64,
}

struct MemberState {
    thresholds: Thresholds,
    uneval: BTreeSet<String>,
    had_error: bool,
    errors: Vec<ProviderErrorInfo>,
    dead_code: Vec<DeadCodeItem>,
    function_sizes: Vec<FunctionMetric>,
    unused_deps: Vec<UnusedDependency>,
}

impl MemberState {
    fn new(thresholds: Thresholds) -> Self {
        Self {
            thresholds,
            uneval: BTreeSet::new(),
            had_error: false,
            errors: Vec::new(),
            dead_code: Vec::new(),
            function_sizes: Vec::new(),
            unused_deps: Vec::new(),
        }
    }

    fn record_metric_error(&mut self, config: &Config, key: &str, member: &str, e: &MetricError) {
        let mut info = partial::from_metric_error(key, e, config);
        info.affected_thresholds = partial::affected_thresholds_for(&self.thresholds, key);
        info.message = format!("[{member}] {}", info.message);
        self.uneval.extend(info.affected_thresholds.iter().cloned());
        self.had_error = true;
        self.errors.push(info);
    }

    fn record_diff_error(
        &mut self,
        config: &Config,
        member: &str,
        detail: &str,
        kind_override: Option<&str>,
        remediation: Option<&str>,
    ) {
        let mut info = partial::from_diff_error(detail, config);
        info.affected_thresholds = partial::diff_affected_thresholds_for(&self.thresholds);
        info.message = format!("[{member}] {}", info.message);
        if let Some(kind) = kind_override {
            info.kind = kind.to_string();
        }
        if let Some(rem) = remediation {
            info.remediation = rem.to_string();
        }
        self.uneval.extend(info.affected_thresholds.iter().cloned());
        self.had_error = true;
        self.errors.push(info);
    }
}

struct WorkspaceRunner<'a> {
    config: &'a Config,
    args: &'a Args,
    cargo: CargoOptions,
    mode: ExitCodeMode,
    partial_on_error: bool,
    want_diff: bool,
    diff_options: DiffOptions,
    cov_counter: Arc<AtomicU32>,
}

struct MemberRunOut {
    report: MemberReport,
    errors: Vec<ProviderErrorInfo>,
}

struct MemberInputs<'a> {
    m: &'a WorkspaceMember,
    all_members: &'a [WorkspaceMember],
    cov_summary: Option<CoverageSummary>,
    member_hits: Option<&'a LineHitMap>,
}

struct DiffOutcome {
    coverage: Option<DiffCoverage>,
    spawned: u32,
    elapsed_ms: u64,
}

#[derive(Deserialize)]
struct MetadataJson {
    workspace_root: PathBuf,
    workspace_members: Vec<String>,
    packages: Vec<MetadataPackage>,
}

#[derive(Deserialize)]
struct MetadataPackage {
    name: String,
    id: String,
    manifest_path: PathBuf,
}

pub fn run_workspace(config: &Config, args: &Args, cov_counter: Arc<AtomicU32>) -> Result<Report> {
    let cargo = CargoOptions::from_config_and_cli(&config.cargo, args.offline, args.frozen);
    let diff_options = runner::diff_options_for(config, args, cargo.clone());
    let want_diff = config.diff_base.is_some()
        || args.diff_base.is_some()
        || config.thresholds.min_diff_coverage.is_some()
        || config
            .overrides
            .iter()
            .any(|ov| ov.min_diff_coverage.is_some());
    let runner = WorkspaceRunner {
        config,
        args,
        cargo,
        mode: args.exit_code_mode.unwrap_or(config.exit_codes.mode),
        partial_on_error: config.runner.partial_on_error || args.partial_on_error,
        want_diff,
        diff_options,
        cov_counter: Arc::clone(&cov_counter),
    };
    let req_root =
        std::path::absolute(&args.crate_root).unwrap_or_else(|_| args.crate_root.clone());
    let base_ref = runner.preflight_diff(&req_root)?;
    let inv = enumerate_workspace(
        &req_root,
        &runner.cargo,
        args.timeout,
        args.jobs,
        runner.mode,
    )?;
    let selected = runner.select(&inv)?;
    let all_members = inv.members.clone();
    let ws_root = inv.workspace_root;
    let mut report = Report::new(ws_root.clone());
    init_meta(&mut report, args);

    let cov = runner.collect_coverage(&ws_root, &mut report, &cov_counter)?;
    let member_hits = cov
        .line_hits
        .as_ref()
        .map(|hits| attribute_line_hits(hits, &all_members, &selected))
        .unwrap_or_default();
    let member_files = group_files_by_owner(&cov.files, &all_members, &selected);

    let mut extra_diff_passes = 0u32;
    let mut timings = TimingsMs {
        coverage: cov.ran.then_some(cov.elapsed_ms),
        ..TimingsMs::default()
    };
    for m in &selected {
        let summary = member_summary(
            m,
            &member_hits,
            &member_files,
            cov.ran && cov.line_hits.is_some(),
            cov.ran,
        );
        let inputs = MemberInputs {
            m,
            all_members: &all_members,
            cov_summary: summary,
            member_hits: member_hits.get(&m.name),
        };
        let (out, spawned, timings_delta) =
            runner.run_member(&ws_root, inputs, cov.failed, base_ref.clone())?;
        report.errors.extend(out.errors);
        report.members.push(out.report);
        extra_diff_passes = extra_diff_passes.saturating_add(spawned);
        add_timings(&mut timings, &timings_delta);
    }

    finalize_report(&runner, &mut report, &cov, extra_diff_passes, timings);
    Ok(report)
}

fn finalize_report(
    runner: &WorkspaceRunner<'_>,
    report: &mut Report,
    cov: &WorkspaceCoverage,
    extra_diff_passes: u32,
    timings: TimingsMs,
) {
    report.dead_code = report
        .members
        .iter()
        .flat_map(|m| m.dead_code.clone())
        .collect();
    report.function_sizes = report
        .members
        .iter()
        .flat_map(|m| m.function_sizes.clone())
        .collect();
    let mut seen_deps = BTreeSet::new();
    report.unused_deps = report
        .members
        .iter()
        .flat_map(|m| m.unused_deps.clone())
        .filter(|dep| {
            seen_deps.insert((
                dep.package_name.clone(),
                dep.manifest_path.clone(),
                dep.name.clone(),
            ))
        })
        .collect();
    report.threshold_violations = report
        .members
        .iter()
        .flat_map(|m| m.violations.clone())
        .collect();
    if runner.want_diff && !cov.failed && report.members.iter().all(|m| m.diff_coverage.is_some()) {
        report.diff_coverage = aggregate_diff(&report.members);
    }
    runner::normalize_report_paths(report);
    if let Some(meta) = report.meta.as_mut() {
        meta.coverage_invocations = Some(
            runner
                .cov_counter
                .load(Ordering::Relaxed)
                .saturating_add(extra_diff_passes),
        );
        meta.timings_ms = runner.args.timings.then_some(timings);
    }
}

fn init_meta(report: &mut Report, args: &Args) {
    if !(args.meta || args.timings) {
        return;
    }
    report.meta = Some(ReportMeta {
        rustmetrics_version: env!("CARGO_PKG_VERSION").to_string(),
        git_commit: option_env!("RUSTMETRICS_GIT_COMMIT").map(str::to_string),
        timings_ms: args.timings.then(TimingsMs::default),
        truncated: false,
        coverage_invocations: None,
    });
}

fn add_timings(dst: &mut TimingsMs, src: &TimingsMs) {
    macro_rules! acc {
        ($($f:ident),* $(,)?) => {
            $(if let Some(v) = src.$f {
                dst.$f = Some(dst.$f.unwrap_or(0).saturating_add(v));
            })*
        };
    }
    acc!(
        coverage,
        dead_code,
        function_size,
        unused_deps,
        diff_coverage
    );
}

fn aggregate_diff(members: &[MemberReport]) -> Option<DiffCoverage> {
    if members.is_empty() {
        return None;
    }
    let mut changed = 0u64;
    let mut covered = 0u64;
    let mut base = String::new();
    for m in members {
        let dc = m.diff_coverage.as_ref()?;
        changed = changed.saturating_add(dc.lines_changed);
        covered = covered.saturating_add(dc.lines_covered);
        if base.is_empty() {
            base.clone_from(&dc.base_ref);
        }
    }
    let line_rate = if changed == 0 {
        1.0
    } else {
        covered as f64 / changed as f64
    };
    Some(DiffCoverage {
        base_ref: base,
        lines_changed: changed,
        lines_covered: covered,
        line_rate,
    })
}

fn enumerate_workspace(
    req_root: &Path,
    cargo: &CargoOptions,
    timeout_arg: Option<u64>,
    jobs_arg: Option<usize>,
    mode: ExitCodeMode,
) -> Result<WorkspaceInventory> {
    let manifest = req_root.join("Cargo.toml");
    let mut args = vec![
        "metadata".to_string(),
        "--no-deps".to_string(),
        "--format-version".to_string(),
        "1".to_string(),
        "--manifest-path".to_string(),
        manifest.to_string_lossy().into_owned(),
    ];
    for flag in cargo.network_flags() {
        push_unique_flag(&mut args, flag);
    }
    let mut cmd = Command::new("cargo");
    cmd.args(&args).current_dir(req_root);
    cargo.apply_offline_env(&mut cmd);
    apply_jobs_env(&mut cmd, jobs_arg);
    let timeout = timeout_arg.unwrap_or(DEFAULT_TIMEOUT_SECS);
    let out = run_command_with_timeout(&mut cmd, "cargo metadata", "workspace", timeout)
        .map_err(|e| metadata_metric_exit(&e, mode))?;
    if !out.status.success() {
        let stderr: String = String::from_utf8_lossy(&out.stderr)
            .chars()
            .take(2000)
            .collect();
        return Err(ExitError::tool(
            format!(
                "cargo metadata failed (exit {}): {}",
                out.status.code().unwrap_or(-1),
                stderr.trim()
            ),
            "run `cargo metadata --no-deps --format-version 1` in the workspace to inspect manifest errors",
        )
        .with_mode(mode)
        .into());
    }
    let meta: MetadataJson = serde_json::from_slice(&out.stdout).map_err(|e| {
        ExitError::tool(
            format!("failed to parse `cargo metadata` JSON output: {e}"),
            "ensure `cargo metadata --format-version 1` works with the selected Rust toolchain",
        )
        .with_mode(mode)
    })?;
    build_inventory(meta, mode)
}

impl<'a> WorkspaceRunner<'a> {
    fn configured_diff_base(&self) -> Option<&str> {
        self.args
            .diff_base
            .as_deref()
            .or(self.config.diff_base.as_deref())
    }

    fn preflight_diff(&self, req_root: &Path) -> Result<Option<String>> {
        if !self.want_diff {
            return Ok(None);
        }
        let base = diff::resolve_base_ref(req_root, self.configured_diff_base());
        diff::preflight_diff_base(req_root, &base, self.diff_options.diff_mode)
            .map_err(|e| runner::diff_error_exit(&e, self.mode))?;
        Ok(Some(base))
    }

    fn select(&self, inv: &WorkspaceInventory) -> Result<Vec<WorkspaceMember>> {
        let all_names: BTreeSet<&str> = inv.members.iter().map(|m| m.name.as_str()).collect();
        let unknown: BTreeSet<String> = self
            .args
            .package
            .iter()
            .filter(|name| !all_names.contains(name.as_str()))
            .cloned()
            .collect();
        if !unknown.is_empty() {
            let listed = unknown.into_iter().collect::<Vec<_>>().join("`, `");
            let available = all_names.into_iter().collect::<Vec<_>>().join(", ");
            return Err(ExitError::config(
                format!(
                    "unknown workspace package(s) `{listed}`; available workspace packages: {available}"
                ),
                "pass valid workspace member names to --package/-p (check `cargo metadata --no-deps` for package names)",
            )
            .with_mode(self.mode)
            .into());
        }
        let include: BTreeSet<&str> = self.args.package.iter().map(String::as_str).collect();
        let exclude: BTreeSet<&str> = self.args.exclude.iter().map(String::as_str).collect();
        let mut selected: Vec<WorkspaceMember> = inv
            .members
            .iter()
            .filter(|m| include.is_empty() || include.contains(m.name.as_str()))
            .filter(|m| !exclude.contains(m.name.as_str()))
            .cloned()
            .collect();
        selected.sort_by(|a, b| (&a.name, &a.manifest_dir).cmp(&(&b.name, &b.manifest_dir)));
        if selected.is_empty() {
            return Err(ExitError::config(
                "workspace member selection produced 0 packages (check --package/--exclude filters)",
                "broaden --package or remove --exclude entries so at least one workspace member is selected",
            )
            .with_mode(self.mode)
            .into());
        }
        Ok(selected)
    }

    fn collect_coverage(
        &self,
        ws_root: &Path,
        report: &mut Report,
        counter: &Arc<AtomicU32>,
    ) -> Result<WorkspaceCoverage> {
        let cov = &self.config.providers.coverage;
        if !cov.enabled || self.args.no_coverage {
            return Ok(WorkspaceCoverage {
                line_hits: None,
                files: Vec::new(),
                failed: false,
                ran: false,
                elapsed_ms: 0,
            });
        }
        let is_agent = matches!(
            self.args.format.trim().to_ascii_lowercase().as_str(),
            "agent" | "llm"
        );
        let uncovered_lines = self.args.uncovered_lines || cov.uncovered_lines || is_agent;
        let per_file_wanted =
            self.args.per_file_coverage || cov.per_file || uncovered_lines || is_agent;
        let provider = self.coverage_provider(cov, uncovered_lines, counter);

        let started = Instant::now();
        let collected = provider.collect(ws_root);
        let elapsed_ms = elapsed_ms(started);
        self.coverage_outcome(collected, per_file_wanted, elapsed_ms, report)
    }

    fn coverage_provider(
        &self,
        cov: &crate::config::CoverageProviderConfig,
        uncovered_lines: bool,
        counter: &Arc<AtomicU32>,
    ) -> CoverageProvider {
        CoverageProvider::with_branch(cov.command.clone(), cov.branch)
            .with_command_argv(cov.command_argv.clone())
            .with_extra_args(cov.extra_args.clone())
            .with_timeout_secs(self.args.timeout.unwrap_or(cov.timeout_secs))
            .with_cargo_options(self.cargo.clone())
            .with_per_file(true, uncovered_lines)
            .with_quiet(self.args.quiet)
            .with_report_path(self.args.coverage_report.clone())
            .with_keep_artifacts(self.args.keep_coverage_artifacts)
            .with_invocation_counter(Arc::clone(counter))
            .with_jobs(self.args.jobs)
            .with_workspace(true)
    }

    fn coverage_outcome(
        &self,
        collected: std::result::Result<ProviderOutput, MetricError>,
        per_file_wanted: bool,
        elapsed_ms: u64,
        report: &mut Report,
    ) -> Result<WorkspaceCoverage> {
        match collected {
            Ok(ProviderOutput::CoverageDetailed {
                summary,
                files,
                line_hits,
            }) => {
                report.coverage = Some(summary);
                let all_files = files.unwrap_or_default();
                if per_file_wanted {
                    let mut shown = all_files.clone();
                    if let Some(pat) = &self.args.file_filter {
                        shown.retain(|fc| {
                            let rel = fc.file.to_string_lossy().replace('\\', "/");
                            runner::glob_match(pat, &rel)
                        });
                    }
                    shown.sort_by(|a, b| a.file.cmp(&b.file));
                    report.file_coverage = shown;
                }
                Ok(WorkspaceCoverage {
                    line_hits,
                    files: all_files,
                    failed: false,
                    ran: true,
                    elapsed_ms,
                })
            }
            Err(e) if !self.partial_on_error => {
                Err(runner::provider_fail_fast_exit("coverage", &e, self.mode).into())
            }
            Err(e) => {
                let mut info = partial::from_metric_error("coverage", &e, self.config);
                if self.want_diff
                    && !info
                        .affected_thresholds
                        .iter()
                        .any(|k| k == "min_diff_coverage")
                {
                    info.affected_thresholds
                        .push("min_diff_coverage".to_string());
                }
                info.message = format!("[workspace coverage] {}", info.message);
                report.errors.push(info);
                Ok(WorkspaceCoverage {
                    line_hits: None,
                    files: Vec::new(),
                    failed: true,
                    ran: false,
                    elapsed_ms,
                })
            }
            Ok(_) => Ok(WorkspaceCoverage {
                line_hits: None,
                files: Vec::new(),
                failed: false,
                ran: false,
                elapsed_ms,
            }),
        }
    }
}

fn metadata_metric_exit(e: &MetricError, mode: ExitCodeMode) -> anyhow::Error {
    if matches!(e, MetricError::Timeout { .. }) {
        ExitError::timeout(
            format!("cargo metadata timed out: {}", e.summary()),
            TIMEOUT_REMEDIATION,
        )
        .with_mode(mode)
        .into()
    } else {
        ExitError::tool(
            format!("failed to run `cargo metadata --no-deps`: {}", e.summary()),
            "ensure `cargo` is installed and on PATH, or check workspace manifest paths",
        )
        .with_mode(mode)
        .into()
    }
}

fn build_inventory(meta: MetadataJson, mode: ExitCodeMode) -> Result<WorkspaceInventory> {
    let ws_root =
        std::fs::canonicalize(&meta.workspace_root).unwrap_or_else(|_| meta.workspace_root.clone());
    let member_ids: BTreeSet<&str> = meta.workspace_members.iter().map(String::as_str).collect();
    let mut members = Vec::new();
    for pkg in &meta.packages {
        if !member_ids.contains(pkg.id.as_str()) {
            continue;
        }
        let dir = pkg.manifest_path.parent().unwrap_or(Path::new("."));
        let manifest_dir = manifest_dir_rel(dir, &ws_root);
        let abs_dir = if manifest_dir == "." {
            ws_root.clone()
        } else {
            ws_root.join(&manifest_dir)
        };
        members.push(WorkspaceMember {
            name: pkg.name.clone(),
            manifest_dir,
            abs_dir,
        });
    }
    members.sort_by(|a, b| (&a.name, &a.manifest_dir).cmp(&(&b.name, &b.manifest_dir)));
    if members.is_empty() {
        return Err(ExitError::config(
            "Cargo workspace has no resolvable workspace members",
            "verify `[workspace] members` in root Cargo.toml lists at least one package",
        )
        .with_mode(mode)
        .into());
    }
    Ok(WorkspaceInventory {
        workspace_root: ws_root,
        members,
    })
}

fn manifest_dir_rel(dir: &Path, ws_root: &Path) -> String {
    let rel = dir.strip_prefix(ws_root).unwrap_or(dir);
    let s = rel.to_string_lossy().replace('\\', "/");
    let clean = s.trim_start_matches("./").trim_end_matches('/');
    if clean.is_empty() || clean == "." {
        ".".to_string()
    } else {
        clean.to_string()
    }
}

fn member_prefix(manifest_dir: &str) -> String {
    if manifest_dir.is_empty() || manifest_dir == "." {
        String::new()
    } else {
        format!("{}/", manifest_dir.trim_end_matches('/'))
    }
}

fn owner_index(posix_path: &str, members: &[WorkspaceMember]) -> Option<usize> {
    members
        .iter()
        .enumerate()
        .filter_map(|(idx, m)| {
            let prefix = member_prefix(&m.manifest_dir);
            posix_path
                .starts_with(&prefix)
                .then_some((idx, prefix.len()))
        })
        .max_by_key(|(_, len)| *len)
        .map(|(idx, _)| idx)
}

fn belongs_to_member(
    ws_rel_file: &Path,
    m: &WorkspaceMember,
    selected: &[WorkspaceMember],
) -> bool {
    let posix = ws_rel_file.to_string_lossy().replace('\\', "/");
    if posix.is_empty() || posix.starts_with('/') || posix == ".." || posix.starts_with("../") {
        return false;
    }
    owner_index(&posix, selected).is_none_or(|idx| selected[idx].name == m.name)
}

/// Lexically collapse `.` and `..` segments without touching the filesystem.
/// Leading `..` segments that escape a relative root are preserved so callers
/// can detect paths outside the workspace; absolute paths never pop past `/`.
fn lexical_normalize(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy().replace('\\', "/");
    let absolute = raw.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in raw.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    if absolute {
        PathBuf::from(format!("/{}", parts.join("/")))
    } else {
        PathBuf::from(parts.join("/"))
    }
}

fn attribute_line_hits(
    global: &LineHitMap,
    all_members: &[WorkspaceMember],
    selected: &[WorkspaceMember],
) -> BTreeMap<String, LineHitMap> {
    let selected_names: BTreeSet<&str> = selected.iter().map(|m| m.name.as_str()).collect();
    let mut out: BTreeMap<String, LineHitMap> = selected
        .iter()
        .map(|m| (m.name.clone(), BTreeMap::new()))
        .collect();
    for (file, counts) in global {
        let posix = file.to_string_lossy().replace('\\', "/");
        if let Some(idx) = owner_index(&posix, all_members) {
            let m = &all_members[idx];
            let plen = member_prefix(&m.manifest_dir).len();
            if selected_names.contains(m.name.as_str()) && plen < posix.len() {
                let rel = PathBuf::from(&posix[plen..]);
                out.entry(m.name.clone())
                    .or_default()
                    .entry(rel)
                    .or_insert_with(|| counts.clone());
            }
        }
    }
    out
}

fn group_files_by_owner(
    files: &[FileCoverage],
    all_members: &[WorkspaceMember],
    selected: &[WorkspaceMember],
) -> BTreeMap<String, Vec<FileCoverage>> {
    let selected_names: BTreeSet<&str> = selected.iter().map(|m| m.name.as_str()).collect();
    let mut out: BTreeMap<String, Vec<FileCoverage>> = selected
        .iter()
        .map(|m| (m.name.clone(), Vec::new()))
        .collect();
    for fc in files {
        let posix = fc.file.to_string_lossy().replace('\\', "/");
        if let Some(idx) = owner_index(&posix, all_members) {
            if !selected_names.contains(all_members[idx].name.as_str()) {
                continue;
            }
            out.entry(all_members[idx].name.clone())
                .or_default()
                .push(fc.clone());
        }
    }
    out
}

fn hits_totals(hits: &LineHitMap) -> (u64, u64) {
    let mut covered = 0u64;
    let mut total = 0u64;
    for counts in hits.values() {
        for c in counts.values() {
            total += 1;
            if *c > 0 {
                covered += 1;
            }
        }
    }
    (covered, total)
}

fn coverage_summary_from_counts(covered: u64, total: u64) -> CoverageSummary {
    let line_rate = if total == 0 {
        1.0
    } else {
        covered as f64 / total as f64
    };
    CoverageSummary {
        line_rate,
        branch_rate: None,
        function_rate: None,
        lines_covered: covered,
        lines_total: total,
    }
}

fn member_summary(
    m: &WorkspaceMember,
    member_hits: &BTreeMap<String, LineHitMap>,
    member_files: &BTreeMap<String, Vec<FileCoverage>>,
    has_global_hits: bool,
    coverage_ran: bool,
) -> Option<CoverageSummary> {
    if !coverage_ran {
        return None;
    }
    if has_global_hits {
        let (covered, total) = member_hits.get(&m.name).map_or((0, 0), hits_totals);
        return Some(coverage_summary_from_counts(covered, total));
    }
    let files = member_files.get(&m.name)?;
    let covered: u64 = files.iter().map(|f| f.lines_covered).sum();
    let total: u64 = files.iter().map(|f| f.lines_total).sum();
    Some(coverage_summary_from_counts(covered, total))
}

fn member_file_to_ws(file: &Path, m: &WorkspaceMember, ws_root: &Path) -> PathBuf {
    if file.is_absolute() {
        let norm_file = lexical_normalize(file);
        let norm_root = lexical_normalize(ws_root);
        if let Ok(stripped) = norm_file.strip_prefix(&norm_root) {
            return lexical_normalize(stripped);
        }
        let canon_root = ws_root
            .canonicalize()
            .unwrap_or_else(|_| ws_root.to_path_buf());
        if let Ok(canon) = file.canonicalize() {
            if let Ok(stripped) = canon.strip_prefix(&canon_root) {
                return lexical_normalize(stripped);
            }
        }
        return lexical_normalize(Path::new(&crate::model::display_path(file, ws_root)));
    }
    let raw_s = file.to_string_lossy().replace('\\', "/");
    let raw = raw_s.strip_prefix("./").unwrap_or(&raw_s);
    let prefix = member_prefix(&m.manifest_dir);
    if !prefix.is_empty() && raw.starts_with(&prefix) {
        return lexical_normalize(Path::new(raw));
    }
    if m.abs_dir.join(raw).exists() || !ws_root.join(raw).exists() {
        lexical_normalize(Path::new(&format!("{prefix}{raw}")))
    } else {
        lexical_normalize(Path::new(raw))
    }
}

impl<'a> WorkspaceRunner<'a> {
    fn run_member(
        &self,
        ws_root: &Path,
        inputs: MemberInputs<'_>,
        cov_failed: bool,
        base_ref: Option<String>,
    ) -> Result<(MemberRunOut, u32, TimingsMs)> {
        let MemberInputs {
            m,
            all_members,
            cov_summary,
            member_hits,
        } = inputs;
        let effective = self
            .config
            .effective_thresholds_for(&m.name, &m.manifest_dir);
        let mut state = MemberState::new(effective);
        if cov_failed {
            for key in partial::affected_thresholds_for(&state.thresholds, "coverage") {
                state.uneval.insert(key);
            }
            if self.want_diff {
                for key in partial::diff_affected_thresholds_for(&state.thresholds) {
                    state.uneval.insert(key);
                }
            }
        }

        let mut timings = TimingsMs::default();
        self.collect_dead_code(ws_root, m, all_members, &mut state, &mut timings)?;
        self.collect_function_sizes(ws_root, m, all_members, &mut state, &mut timings)?;
        self.collect_unused_deps(ws_root, m, all_members, &mut state, &mut timings)?;
        let diff = self.collect_member_diff(m, member_hits, cov_failed, base_ref, &mut state)?;
        timings.diff_coverage = (diff.elapsed_ms > 0).then_some(diff.elapsed_ms);

        let filtered = partial::thresholds_value_excluding(&state.thresholds, &state.uneval);
        let mut violations = runner::collect_threshold_violations(
            cov_summary.as_ref(),
            &state.function_sizes,
            state.dead_code.len(),
            diff.coverage.as_ref(),
            state.unused_deps.len(),
            &filtered,
        );
        for v in &mut violations {
            v.member = Some(m.name.clone());
        }
        let passed = violations.is_empty() && !state.had_error && !cov_failed;
        let report = MemberReport {
            name: m.name.clone(),
            manifest_dir: m.manifest_dir.clone(),
            thresholds: state.thresholds,
            coverage: cov_summary,
            dead_code: state.dead_code,
            function_sizes: state.function_sizes,
            unused_deps: state.unused_deps,
            diff_coverage: diff.coverage,
            violations,
            passed,
        };
        Ok((
            MemberRunOut {
                report,
                errors: state.errors,
            },
            diff.spawned,
            timings,
        ))
    }

    fn collect_dead_code(
        &self,
        ws_root: &Path,
        m: &WorkspaceMember,
        all_members: &[WorkspaceMember],
        state: &mut MemberState,
        timings: &mut TimingsMs,
    ) -> Result<()> {
        let dc = &self.config.providers.dead_code;
        if !dc.enabled || self.args.no_dead_code {
            return Ok(());
        }
        let provider = DeadCodeProvider::new(dc.rustflags.clone())
            .with_command_argv(dc.command_argv.clone())
            .with_extra_args(dc.extra_args.clone())
            .with_timeout_secs(self.args.timeout.unwrap_or(dc.timeout_secs))
            .with_cargo_options(self.cargo.clone())
            .with_quiet(self.args.quiet)
            .with_workspace(false)
            .with_jobs(self.args.jobs);
        let started = Instant::now();
        let collected = provider.collect(&m.abs_dir);
        timings.dead_code = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        match collected {
            Ok(ProviderOutput::DeadCode(items)) => {
                for mut item in items {
                    item.file = member_file_to_ws(&item.file, m, ws_root);
                    if belongs_to_member(&item.file, m, all_members) {
                        state.dead_code.push(item);
                    }
                }
                Ok(())
            }
            Err(e) if !self.partial_on_error => {
                Err(runner::provider_fail_fast_exit("dead_code", &e, self.mode).into())
            }
            Err(e) => {
                state.record_metric_error(self.config, "dead_code", &m.name, &e);
                Ok(())
            }
            Ok(_) => Ok(()),
        }
    }

    fn collect_function_sizes(
        &self,
        ws_root: &Path,
        m: &WorkspaceMember,
        all_members: &[WorkspaceMember],
        state: &mut MemberState,
        timings: &mut TimingsMs,
    ) -> Result<()> {
        if !self.config.providers.function_size.enabled || self.args.no_function_size {
            return Ok(());
        }
        let provider = FunctionSizeProvider::new().with_quiet(self.args.quiet);
        let started = Instant::now();
        let collected = provider.collect(&m.abs_dir);
        timings.function_size =
            Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        match collected {
            Ok(ProviderOutput::FunctionSizes(metrics)) => {
                for mut f in metrics {
                    f.file = member_file_to_ws(&f.file, m, ws_root);
                    if belongs_to_member(&f.file, m, all_members) {
                        state.function_sizes.push(f);
                    }
                }
                Ok(())
            }
            Err(e) if !self.partial_on_error => {
                Err(runner::provider_fail_fast_exit("function_size", &e, self.mode).into())
            }
            Err(e) => {
                state.record_metric_error(self.config, "function_size", &m.name, &e);
                Ok(())
            }
            Ok(_) => Ok(()),
        }
    }

    fn collect_unused_deps(
        &self,
        ws_root: &Path,
        m: &WorkspaceMember,
        all_members: &[WorkspaceMember],
        state: &mut MemberState,
        timings: &mut TimingsMs,
    ) -> Result<()> {
        let ud = &self.config.providers.unused_deps;
        if !(ud.enabled || self.args.unused_deps) || self.args.no_unused_deps {
            return Ok(());
        }
        let provider = UnusedDepsProvider::new(ud.command.clone())
            .with_command_argv(ud.command_argv.clone())
            .with_extra_args(ud.extra_args.clone())
            .with_timeout_secs(self.args.timeout.unwrap_or(ud.timeout_secs))
            .with_cargo_options(self.cargo.clone())
            .with_quiet(self.args.quiet)
            .with_jobs(self.args.jobs);
        let started = Instant::now();
        let collected = provider.collect(&m.abs_dir);
        timings.unused_deps =
            Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        match collected {
            Ok(ProviderOutput::UnusedDeps(items)) => {
                let mut seen = BTreeSet::new();
                for mut dep in items {
                    let norm = member_file_to_ws(&dep.manifest_path, m, ws_root);
                    if !belongs_to_member(&norm, m, all_members) {
                        continue;
                    }
                    if seen.insert((dep.package_name.clone(), norm.clone(), dep.name.clone())) {
                        dep.manifest_path = norm;
                        state.unused_deps.push(dep);
                    }
                }
                Ok(())
            }
            Err(e) if !self.partial_on_error => {
                Err(runner::provider_fail_fast_exit("unused_deps", &e, self.mode).into())
            }
            Err(e) => {
                state.record_metric_error(self.config, "unused_deps", &m.name, &e);
                Ok(())
            }
            Ok(_) => Ok(()),
        }
    }

    fn collect_member_diff(
        &self,
        m: &WorkspaceMember,
        member_hits: Option<&LineHitMap>,
        cov_failed: bool,
        base_ref: Option<String>,
        state: &mut MemberState,
    ) -> Result<DiffOutcome> {
        if !self.want_diff || cov_failed {
            return Ok(DiffOutcome {
                coverage: None,
                spawned: 0,
                elapsed_ms: 0,
            });
        }
        let base = base_ref.unwrap_or_else(|| {
            diff::resolve_base_ref(&self.args.crate_root, self.configured_diff_base())
        });
        let started = Instant::now();
        if let Some(hits) = member_hits {
            let collected =
                diff::collect_from_line_hits(&m.abs_dir, &base, hits, &self.diff_options);
            return self.finish_diff(collected, 0, elapsed_ms(started), m, state);
        }
        if self.args.coverage_report.is_some() {
            let elapsed = elapsed_ms(started);
            if !self.partial_on_error {
                return Err(
                    ExitError::tool(SUMMARY_ONLY_DIFF_MSG, SUMMARY_ONLY_DIFF_REMEDIATION)
                        .with_mode(self.mode)
                        .into(),
                );
            }
            state.record_diff_error(
                self.config,
                &m.name,
                SUMMARY_ONLY_DIFF_MSG,
                Some(partial::KIND_PARSE_FAILED),
                Some(SUMMARY_ONLY_DIFF_REMEDIATION),
            );
            return Ok(DiffOutcome {
                coverage: None,
                spawned: 0,
                elapsed_ms: elapsed,
            });
        }
        let collected = diff::collect_with_options(&m.abs_dir, &base, &self.diff_options);
        let spawned = u32::from(collected.is_ok() || runner::err_spawned_lcov(&collected));
        self.finish_diff(collected, spawned, elapsed_ms(started), m, state)
    }

    fn finish_diff(
        &self,
        collected: Result<DiffCoverage>,
        spawned: u32,
        elapsed_ms: u64,
        m: &WorkspaceMember,
        state: &mut MemberState,
    ) -> Result<DiffOutcome> {
        match collected {
            Ok(dc) => Ok(DiffOutcome {
                coverage: Some(dc),
                spawned,
                elapsed_ms,
            }),
            Err(e) if !self.partial_on_error => Err(runner::diff_error_exit(&e, self.mode).into()),
            Err(e) => {
                let timeout = runner::is_timeout_chain(&e);
                state.record_diff_error(
                    self.config,
                    &m.name,
                    &format!("{e:#}"),
                    timeout.then_some(partial::KIND_TIMEOUT),
                    timeout.then_some(TIMEOUT_REMEDIATION),
                );
                Ok(DiffOutcome {
                    coverage: None,
                    spawned,
                    elapsed_ms,
                })
            }
        }
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn member(name: &str, dir: &str, root: &Path) -> WorkspaceMember {
        WorkspaceMember {
            name: name.to_string(),
            manifest_dir: dir.to_string(),
            abs_dir: if dir == "." {
                root.to_path_buf()
            } else {
                root.join(dir)
            },
        }
    }

    #[test]
    fn owner_index_longest_prefix_and_attribute_hits() {
        let root = Path::new("/tmp/ws");
        let members = vec![
            member("root-pkg", ".", root),
            member("foo", "crates/foo", root),
            member("foo-bar", "crates/foo-bar", root),
        ];
        assert_eq!(owner_index("src/main.rs", &members), Some(0));
        assert_eq!(owner_index("crates/foo/src/lib.rs", &members), Some(1));
        assert_eq!(owner_index("crates/foo-bar/src/lib.rs", &members), Some(2));

        let mut global: LineHitMap = BTreeMap::new();
        global.insert(PathBuf::from("src/main.rs"), [(1u64, 1u64), (2, 0)].into());
        global.insert(
            PathBuf::from("crates/foo/src/lib.rs"),
            [(1u64, 1u64), (2, 1)].into(),
        );
        global.insert(
            PathBuf::from("crates/foo-bar/src/lib.rs"),
            [(1u64, 0u64)].into(),
        );
        let attributed = attribute_line_hits(&global, &members, &members);
        assert_eq!(attributed["root-pkg"].len(), 1);
        let only_root = vec![members[0].clone()];
        let attr_subset = attribute_line_hits(&global, &members, &only_root);
        assert_eq!(attr_subset.len(), 1);
        assert_eq!(hits_totals(&attr_subset["root-pkg"]), (1, 2));
        assert!(belongs_to_member(
            Path::new("src/lib.rs"),
            &members[0],
            &members
        ));
        assert!(!belongs_to_member(
            Path::new("crates/foo/src/lib.rs"),
            &members[0],
            &members
        ));
        assert!(belongs_to_member(
            Path::new("crates/foo/src/lib.rs"),
            &members[1],
            &members
        ));
        assert!(attributed["root-pkg"].contains_key(Path::new("src/main.rs")));
        assert_eq!(hits_totals(&attributed["foo"]), (2, 2));
        assert_eq!(hits_totals(&attributed["foo-bar"]), (0, 1));

        let files = vec![
            FileCoverage {
                file: PathBuf::from("crates/foo/src/lib.rs"),
                lines_covered: 8,
                lines_total: 10,
                line_rate: 0.8,
                uncovered_lines: vec![],
            },
            FileCoverage {
                file: PathBuf::from("src/main.rs"),
                lines_covered: 4,
                lines_total: 4,
                line_rate: 1.0,
                uncovered_lines: vec![],
            },
        ];
        let grouped = group_files_by_owner(&files, &members, &members);
        assert_eq!(grouped["foo"].len(), 1);
        assert_eq!(grouped["root-pkg"].len(), 1);
        let s = member_summary(&members[1], &attributed, &grouped, false, true).unwrap();
        assert_eq!(s.lines_covered, 8);
        assert_eq!(s.lines_total, 10);
        assert!(s.branch_rate.is_none());
        assert!(member_summary(&members[1], &attributed, &grouped, false, false).is_none());
        let empty_s = member_summary(&members[1], &BTreeMap::new(), &grouped, true, true).unwrap();
        assert_eq!(empty_s.line_rate, 1.0);
        assert_eq!(coverage_summary_from_counts(3, 7).line_rate, 3.0 / 7.0);
    }

    #[test]
    fn manifest_dir_and_member_file_to_ws_normalization() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path();
        std::fs::create_dir_all(ws.join("crates/foo/src")).unwrap();
        std::fs::create_dir_all(ws.join("src")).unwrap();
        std::fs::write(ws.join("crates/foo/src/lib.rs"), "pub fn a() {}\n").unwrap();
        std::fs::write(ws.join("crates/foo/Cargo.toml"), "[package]\n").unwrap();
        std::fs::write(ws.join("src/main.rs"), "fn main() {}\n").unwrap();

        let m = member("foo", "crates/foo", ws);
        assert_eq!(manifest_dir_rel(ws, ws), ".");
        assert_eq!(manifest_dir_rel(&ws.join("crates/foo/"), ws), "crates/foo");
        let expected = PathBuf::from("crates/foo/src/lib.rs");
        assert_eq!(
            member_file_to_ws(&ws.join("crates/foo/src/lib.rs"), &m, ws),
            expected
        );
        assert_eq!(
            member_file_to_ws(Path::new("crates/foo/src/lib.rs"), &m, ws),
            expected
        );
        assert_eq!(member_file_to_ws(Path::new("src/lib.rs"), &m, ws), expected);
        assert_eq!(
            member_file_to_ws(Path::new("Cargo.toml"), &m, ws),
            PathBuf::from("crates/foo/Cargo.toml")
        );
        let root_m = member("root", ".", ws);
        assert_eq!(
            member_file_to_ws(Path::new("src/main.rs"), &root_m, ws),
            PathBuf::from("src/main.rs")
        );
    }

    #[test]
    fn aggregate_diff_sums_and_rates() {
        assert!(aggregate_diff(&[]).is_none());
        let mk = |cov: Option<DiffCoverage>| MemberReport {
            name: "m".into(),
            manifest_dir: ".".into(),
            thresholds: Thresholds::default(),
            coverage: None,
            dead_code: vec![],
            function_sizes: vec![],
            unused_deps: vec![],
            diff_coverage: cov,
            violations: vec![],
            passed: true,
        };
        assert!(aggregate_diff(&[mk(None)]).is_none());
        let d1 = DiffCoverage {
            base_ref: "main".into(),
            lines_changed: 4,
            lines_covered: 2,
            line_rate: 0.5,
        };
        let d2 = DiffCoverage {
            base_ref: "main".into(),
            lines_changed: 6,
            lines_covered: 6,
            line_rate: 1.0,
        };
        let agg = aggregate_diff(&[mk(Some(d1)), mk(Some(d2))]).unwrap();
        assert_eq!(agg.lines_changed, 10);
        assert_eq!(agg.lines_covered, 8);
        assert!((agg.line_rate - 0.8).abs() < f64::EPSILON);
        let zero = aggregate_diff(&[mk(Some(DiffCoverage {
            base_ref: "main".into(),
            lines_changed: 0,
            lines_covered: 0,
            line_rate: 1.0,
        }))])
        .unwrap();
        assert_eq!(zero.line_rate, 1.0);
    }

    #[test]
    fn member_file_to_ws_collapses_dotdot_before_ownership() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path();
        for dir in ["crates/foo/src", "crates/foo-bar/src"] {
            std::fs::create_dir_all(ws.join(dir)).unwrap();
        }
        std::fs::write(ws.join("crates/foo/Cargo.toml"), "[package]\n").unwrap();
        std::fs::write(ws.join("crates/foo-bar/Cargo.toml"), "[package]\n").unwrap();
        let members = vec![
            member("root-pkg", ".", ws),
            member("foo", "crates/foo", ws),
            member("foo-bar", "crates/foo-bar", ws),
        ];
        let m_root = &members[0];
        let m_foo = &members[1];
        let m_foo_bar = &members[2];

        // Target exists on disk, so the member-prefix join branch runs.
        let cross = member_file_to_ws(Path::new("../foo-bar/Cargo.toml"), m_foo, ws);
        assert_eq!(cross, PathBuf::from("crates/foo-bar/Cargo.toml"));
        assert!(belongs_to_member(&cross, m_foo_bar, &members));
        assert!(!belongs_to_member(&cross, m_foo, &members));
        assert!(!belongs_to_member(&cross, m_root, &members));

        let src_cross = member_file_to_ws(Path::new("../foo-bar/src/lib.rs"), m_foo, ws);
        assert_eq!(src_cross, PathBuf::from("crates/foo-bar/src/lib.rs"));
        assert!(!belongs_to_member(&src_cross, m_foo, &members));
        assert!(belongs_to_member(&src_cross, m_foo_bar, &members));

        // Interior ../ that resolves back inside a member directory.
        let inner = member_file_to_ws(
            Path::new("crates/foo/../../crates/foo-bar/Cargo.toml"),
            m_foo,
            ws,
        );
        assert_eq!(inner, PathBuf::from("crates/foo-bar/Cargo.toml"));
        assert!(!belongs_to_member(&inner, m_foo, &members));
        assert!(belongs_to_member(&inner, m_foo_bar, &members));

        // Escapes above workspace root are never claimed by root "" prefix.
        let escape = member_file_to_ws(Path::new("../../../outside/Cargo.toml"), m_foo, ws);
        assert_eq!(escape, PathBuf::from("../outside/Cargo.toml"));
        // One level less stays inside the workspace and belongs to root.
        let inside_root = member_file_to_ws(Path::new("../../outside/Cargo.toml"), m_foo, ws);
        assert_eq!(inside_root, PathBuf::from("outside/Cargo.toml"));
        for m in &members {
            assert!(!belongs_to_member(&escape, m, &members));
        }
        let root_escape = member_file_to_ws(Path::new("../crates/foo/Cargo.toml"), m_root, ws);
        assert!(!belongs_to_member(&root_escape, m_root, &members));
        assert!(!belongs_to_member(&root_escape, m_foo, &members));

        // Absolute path with interior .. is normalized before strip_prefix.
        let abs = member_file_to_ws(&ws.join("crates/foo/../foo-bar/Cargo.toml"), m_foo, ws);
        assert_eq!(abs, PathBuf::from("crates/foo-bar/Cargo.toml"));
        assert!(belongs_to_member(&abs, m_foo_bar, &members));

        // Normal ./ manifest and member-relative paths stay unchanged.
        assert_eq!(
            member_file_to_ws(Path::new("./Cargo.toml"), m_foo, ws),
            PathBuf::from("crates/foo/Cargo.toml")
        );
        assert_eq!(
            lexical_normalize(Path::new("/a/b/../c/./d")),
            PathBuf::from("/a/c/d")
        );
    }
}
