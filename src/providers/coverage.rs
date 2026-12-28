use crate::config::DEFAULT_TIMEOUT_SECS;
use crate::model::{relative_posix_path, CoverageSummary, FileCoverage};
use crate::providers::exec::{
    apply_jobs_env, push_extra_args, push_unique_flag, run_command_with_timeout, CargoOptions,
};
use crate::providers::{MetricError, MetricProvider, ProviderOutput};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Per-file map of LLVM file-level line execution counts (`line -> hit count`).
pub type LineHitMap = BTreeMap<PathBuf, BTreeMap<u64, u64>>;

pub struct CoverageProvider {
    command: String,
    command_argv: Option<Vec<String>>,
    extra_args: Vec<String>,
    timeout_secs: u64,
    branch: bool,
    cargo: CargoOptions,
    per_file: bool,
    uncovered_lines: bool,
    quiet: bool,
    report_path: Option<PathBuf>,
    keep_artifacts: bool,
    workspace: bool,
    invocations: Arc<AtomicU32>,
    jobs: Option<usize>,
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
            per_file: false,
            uncovered_lines: false,
            quiet: false,
            report_path: None,
            keep_artifacts: false,
            workspace: false,
            invocations: Arc::new(AtomicU32::new(0)),
            jobs: None,
        }
    }

    /// Pass `--workspace` to `cargo llvm-cov` (single shared workspace pass).
    pub fn with_workspace(mut self, workspace: bool) -> Self {
        self.workspace = workspace;
        self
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

    pub fn with_quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    /// Enable per-file coverage from the single llvm-cov JSON run. When
    /// `uncovered_lines` is true, per-file data is auto-enabled.
    pub fn with_per_file(mut self, per_file: bool, uncovered_lines: bool) -> Self {
        self.uncovered_lines = uncovered_lines;
        self.per_file = per_file || uncovered_lines;
        self
    }

    pub fn with_report_path(mut self, report_path: Option<PathBuf>) -> Self {
        self.report_path = report_path;
        self
    }

    pub fn with_keep_artifacts(mut self, keep: bool) -> Self {
        self.keep_artifacts = keep;
        self
    }

    pub fn with_invocation_counter(mut self, counter: Arc<AtomicU32>) -> Self {
        self.invocations = counter;
        self
    }

    /// Set `--jobs` cargo parallelism budget (applied as `CARGO_BUILD_JOBS` unless explicit `-j`/`--jobs` in args).
    pub fn with_jobs(mut self, jobs: Option<usize>) -> Self {
        self.jobs = jobs;
        self
    }

    /// Default llvm-cov arguments: always full `--json` (never `--summary-only`) so one
    /// test-execution pass supplies `totals` summary, per-file rows, and segment line hits.
    fn json_args(&self, branch: bool) -> Vec<&'static str> {
        let mut args = vec!["llvm-cov", "--json"];
        if branch {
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

    /// Build the exact `Command` used for full-JSON coverage (public for inspection/tests).
    pub fn command_for(&self, crate_root: &Path, branch: bool) -> Command {
        let (program, mut args) = self.program_and_prefix();
        let is_cargo = self.is_cargo_llvm_cov();
        for flag in self.json_args(branch).into_iter().skip(1) {
            push_unique_flag(&mut args, flag);
        }
        if self.workspace {
            push_unique_flag(&mut args, "--workspace");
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
        apply_jobs_env(&mut cmd, self.jobs);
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
        let data = first_data(text)?;
        Ok(Self::summary_from_totals(&data.totals))
    }

    /// Parse whole-crate summary and per-file coverage from one full `cargo llvm-cov --json` payload.
    /// Whole-crate `line_rate`/`lines_covered`/`lines_total` come from `totals` exactly as `parse_json`.
    pub fn parse_full_json(
        &self,
        text: &str,
        crate_root: &Path,
    ) -> Result<(CoverageSummary, Vec<FileCoverage>), MetricError> {
        let (summary, files, _) = self.parse_full_parts(text, crate_root)?;
        Ok((summary, files))
    }

    /// Parse `totals` summary, per-file rows, and per-line segment hit counts from one payload.
    ///
    /// Relationship between `summary` and `line_hits`: `summary.lines_covered`/`lines_total`
    /// come from llvm-cov's `totals.lines` (sum of per-function `LineCoverage` records), while
    /// `line_hits` is LLVM's whole-file line table from `segments` (identical to LCOV `DA`
    /// records). Because per-function summary counts can double-count shared lines and count
    /// zero-count sub-expressions on executed lines, `lines_total - lines_covered` can exceed
    /// the number of 0-hit whole lines in `line_hits`. Diff coverage intersects added lines
    /// with `line_hits` (so only executable lines count), matching LCOV `DA` semantics.
    fn parse_full_parts(
        &self,
        text: &str,
        crate_root: &Path,
    ) -> Result<(CoverageSummary, Vec<FileCoverage>, Option<LineHitMap>), MetricError> {
        let data = first_data(text)?;
        let summary = Self::summary_from_totals(&data.totals);
        let mut by_file: BTreeMap<String, FileCoverage> = BTreeMap::new();
        let mut hits: LineHitMap = BTreeMap::new();
        let mut has_segments = false;
        for raw_file in &data.files {
            let Some(rel) = relative_posix_path(Path::new(&raw_file.filename), crate_root) else {
                continue;
            };
            if rel.is_empty() {
                continue;
            }
            let fc_file = PathBuf::from(&rel);
            let (line_counts, uncovered_lines) = line_counts_from_segments(&raw_file.segments);
            if !raw_file.segments.is_empty() {
                has_segments = true;
                hits.entry(fc_file.clone())
                    .or_insert_with(|| line_counts.clone());
            }
            let (lines_covered, lines_total, line_rate) = match &raw_file.summary {
                Some(s) => (
                    s.lines.covered,
                    s.lines.count,
                    if s.lines.count == 0 {
                        1.0
                    } else {
                        s.lines.percent / 100.0
                    },
                ),
                None => {
                    let total = line_counts.len() as u64;
                    let covered = total.saturating_sub(uncovered_lines.len() as u64);
                    let rate = if total == 0 {
                        1.0
                    } else {
                        covered as f64 / total as f64
                    };
                    (covered, total, rate)
                }
            };
            let fc = FileCoverage {
                file: fc_file,
                lines_covered,
                lines_total,
                line_rate,
                uncovered_lines,
            };
            by_file
                .entry(rel)
                .and_modify(|existing| {
                    if fc.uncovered_lines.len() > existing.uncovered_lines.len() {
                        existing.uncovered_lines.clone_from(&fc.uncovered_lines);
                    }
                })
                .or_insert(fc);
        }
        let line_hits = has_segments.then_some(hits);
        Ok((summary, by_file.into_values().collect(), line_hits))
    }

    /// Load a precomputed full llvm-cov JSON artifact (used by `--coverage-report`).
    /// Returns `Err(MetricError)` on unreadable file or invalid/summary-less JSON; `line_hits`
    /// is `None` when the JSON is summary-only (lacks non-empty `segments`).
    pub fn load_report_file(
        path: &Path,
        crate_root: &Path,
    ) -> Result<(CoverageSummary, Vec<FileCoverage>, Option<LineHitMap>), MetricError> {
        let text = std::fs::read_to_string(path).map_err(|e| MetricError::CommandFailed {
            command: path.display().to_string(),
            source: std::io::Error::new(
                e.kind(),
                format!("cannot read --coverage-report {}: {e}", path.display()),
            ),
        })?;
        let provider = Self::new("cargo-llvm-cov".to_string());
        provider
            .parse_full_parts(&text, crate_root)
            .map_err(|e| match e {
                MetricError::ParseError { source, .. } => MetricError::ParseError {
                    provider: "coverage".to_string(),
                    source: source.context(format!("in --coverage-report {}", path.display())),
                },
                other => other,
            })
    }

    /// Extract per-line segment hit counts from a precomputed artifact (`None` if summary-only).
    pub fn line_hits_from_report(
        path: &Path,
        crate_root: &Path,
    ) -> Result<Option<LineHitMap>, MetricError> {
        Ok(Self::load_report_file(path, crate_root)?.2)
    }

    fn summary_from_totals(totals: &LlvmCovTotals) -> CoverageSummary {
        let lines = &totals.lines;
        CoverageSummary {
            line_rate: if lines.count == 0 {
                1.0
            } else {
                lines.percent / 100.0
            },
            branch_rate: totals.branches.as_ref().and_then(|b| {
                if b.count == 0 {
                    None
                } else {
                    Some(b.percent / 100.0)
                }
            }),
            function_rate: totals.functions.as_ref().map(|f| f.percent / 100.0),
            lines_covered: lines.covered,
            lines_total: lines.count,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Segment {
    line: u64,
    col: u64,
    count: u64,
    has_count: bool,
    is_region_entry: bool,
    is_gap: bool,
}

impl Segment {
    fn from_value(values: &[serde_json::Value]) -> Option<Self> {
        Some(Self {
            line: values.first()?.as_u64()?,
            col: values
                .get(1)
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            count: values.get(2)?.as_u64()?,
            has_count: values
                .get(3)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            is_region_entry: values
                .get(4)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            is_gap: values
                .get(5)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
        })
    }

    fn is_start_of_region(&self) -> bool {
        !self.is_gap && self.has_count && self.is_region_entry
    }
}

/// Compute LLVM's exact per-line coverage table from llvm-cov `segments` and return
/// `line -> execution_count` for `isMapped()` lines plus uncovered (`count == 0`) lines.
///
/// Segment tuple layout: `[line, col, count, has_count, is_region_entry, is_gap_region]`.
/// This is a faithful port of LLVM's `LineCoverageIterator` + `LineCoverageStats`
/// (`llvm/lib/ProfileData/Coverage/CoverageMapping.cpp`) — the exact same algorithm
/// `llvm-cov export -format=lcov` uses to emit `DA:` records — run purely in-process
/// on the single `cargo llvm-cov --json` pass (no second test execution).
///
/// Note on `summary.lines`: llvm-cov's JSON `summary.lines.count`/`covered` sums
/// `LineCoverage` per function record (`FileCoverageSummary::addFunction`), so lines
/// shared by multiple function records or carrying a zero-count *sub-expression*
/// (e.g. an uncalled closure in `unwrap_or_else` on an otherwise executed line) can
/// make `summary.lines.count - summary.lines.covered` exceed the number of whole-file
/// 0-count mapped lines. We report LLVM's file-level line table (identical to LCOV
/// `DA==0`); when a file has `lines_covered < lines_total` and no whole-line ranges,
/// reporters explicitly label it `ranges unavailable`.
pub(crate) fn line_counts_from_segments(
    segments: &[Vec<serde_json::Value>],
) -> (BTreeMap<u64, u64>, Vec<u64>) {
    let mut segs: Vec<Segment> = segments
        .iter()
        .filter_map(|s| Segment::from_value(s))
        .collect();
    segs.sort_by_key(|s| (s.line, s.col));
    let mut line_counts: BTreeMap<u64, u64> = BTreeMap::new();
    if segs.is_empty() {
        return (line_counts, Vec::new());
    }
    let mut idx = 0;
    let mut line = segs[0].line;
    let mut wrapped: Option<Segment> = None;
    while idx < segs.len() {
        let start = idx;
        while idx < segs.len() && segs[idx].line == line {
            idx += 1;
        }
        let line_segs = &segs[start..idx];
        if let Some(count) = line_execution_count(line_segs, wrapped.as_ref()) {
            line_counts.insert(line, count);
        }
        if let Some(last) = line_segs.last() {
            wrapped = Some(*last);
        }
        line += 1;
    }
    let uncovered: BTreeSet<u64> = line_counts
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(line, _)| *line)
        .collect();
    (line_counts, uncovered.into_iter().collect())
}

/// Returns `None` for unmapped lines, `Some(count)` for LLVM `isMapped()` lines.
fn line_execution_count(line_segs: &[Segment], wrapped: Option<&Segment>) -> Option<u64> {
    let min_region_count = line_segs
        .iter()
        .filter(|s| s.is_start_of_region())
        .take(2)
        .count();
    let start_of_skipped = line_segs
        .first()
        .is_some_and(|s| !s.has_count && s.is_region_entry);
    let mut mapped =
        !start_of_skipped && (wrapped.is_some_and(|w| w.has_count) || min_region_count > 0);
    mapped |= line_segs.iter().any(|s| s.is_region_entry && s.has_count);
    if !mapped {
        return None;
    }
    let mut exec_count = wrapped.map_or(0, |w| w.count);
    if min_region_count > 0 {
        for s in line_segs.iter().filter(|s| s.is_start_of_region()) {
            exec_count = exec_count.max(s.count);
        }
    }
    Some(exec_count)
}

fn first_data(text: &str) -> Result<LlvmCovData, MetricError> {
    let report: LlvmCovReport =
        serde_json::from_str(text).map_err(|e| MetricError::ParseError {
            provider: "coverage".to_string(),
            source: e.into(),
        })?;
    report
        .data
        .into_iter()
        .next()
        .ok_or_else(|| MetricError::ParseError {
            provider: "coverage".to_string(),
            source: anyhow::anyhow!("no data section in coverage report"),
        })
}

#[derive(Debug, Deserialize)]
struct LlvmCovReport {
    data: Vec<LlvmCovData>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovData {
    totals: LlvmCovTotals,
    #[serde(default)]
    files: Vec<LlvmCovFile>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovFile {
    filename: String,
    #[serde(default)]
    summary: Option<LlvmCovFileSummary>,
    #[serde(default)]
    segments: Vec<Vec<serde_json::Value>>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovFileSummary {
    lines: LlvmCovStat,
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
        if let Some(path) = &self.report_path {
            return self.collect_from_report(path, crate_root);
        }
        self.collect_live(crate_root)
    }
}

impl CoverageProvider {
    fn collect_from_report(
        &self,
        path: &Path,
        crate_root: &Path,
    ) -> Result<ProviderOutput, MetricError> {
        let (summary, mut files, line_hits) = Self::load_report_file(path, crate_root)?;
        if self.per_file && !self.uncovered_lines {
            for file in &mut files {
                file.uncovered_lines.clear();
            }
        }
        self.emit_progress(&summary, self.per_file.then_some(files.len()));
        Ok(ProviderOutput::CoverageDetailed {
            summary,
            files: self.per_file.then_some(files),
            line_hits,
        })
    }

    fn collect_live(&self, crate_root: &Path) -> Result<ProviderOutput, MetricError> {
        // One logical coverage pass: the branch-nightly fallback retries rustc flag
        // validation before tests execute, so test binaries never run twice.
        self.invocations.fetch_add(1, Ordering::Relaxed);
        let mut output = self.run_summary(crate_root, self.branch)?;
        if self.is_cargo_llvm_cov()
            && self.branch
            && !output.status.success()
            && branch_needs_nightly(&output.stderr)
        {
            if !self.quiet {
                eprintln!(
                    "warning: branch instrumentation requires a nightly Rust toolchain; re-running coverage without --branch and reporting branch_rate as unmeasured (n/a)"
                );
            }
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
        if self.keep_artifacts {
            write_artifact(crate_root, output.stdout.as_slice())?;
        }
        let (summary, mut files, line_hits) = self.parse_full_parts(&stdout, crate_root)?;
        if self.per_file && !self.uncovered_lines {
            for file in &mut files {
                file.uncovered_lines.clear();
            }
        }
        self.emit_progress(&summary, self.per_file.then_some(files.len()));
        Ok(ProviderOutput::CoverageDetailed {
            summary,
            files: self.per_file.then_some(files),
            line_hits,
        })
    }

    fn emit_progress(&self, summary: &CoverageSummary, file_count: Option<usize>) {
        if self.quiet {
            return;
        }
        if let Some(count) = file_count {
            eprintln!(
                "coverage: {:.1}% lines covered ({} / {} lines; {} files)",
                summary.line_rate * 100.0,
                summary.lines_covered,
                summary.lines_total,
                count
            );
        } else {
            eprintln!(
                "coverage: {:.1}% lines covered ({} / {})",
                summary.line_rate * 100.0,
                summary.lines_covered,
                summary.lines_total
            );
        }
    }
}

fn write_artifact(crate_root: &Path, json: &[u8]) -> Result<PathBuf, MetricError> {
    let dir = crate_root.join("target/rustmetrics-coverage");
    std::fs::create_dir_all(&dir).map_err(|e| artifact_io_error(&dir, e))?;
    let path = dir.join("llvm-cov.json");
    std::fs::write(&path, json).map_err(|e| artifact_io_error(&path, e))?;
    Ok(path)
}

fn artifact_io_error(path: &Path, e: std::io::Error) -> MetricError {
    MetricError::CommandFailed {
        command: path.display().to_string(),
        source: std::io::Error::new(
            e.kind(),
            format!("cannot write coverage artifact {}: {e}", path.display()),
        ),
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
            enabled.json_args(enabled.branch),
            vec!["llvm-cov", "--json", "--branch"]
        );
        let disabled = CoverageProvider::with_branch("cargo-llvm-cov".to_string(), false);
        assert!(!disabled.json_args(disabled.branch).contains(&"--branch"));
    }

    #[test]
    fn default_json_never_requests_summary_only_and_uncovered_implies_per_file() {
        let provider = CoverageProvider::with_branch("cargo-llvm-cov".to_string(), true)
            .with_per_file(true, false);
        assert_eq!(
            provider.json_args(true),
            vec!["llvm-cov", "--json", "--branch"]
        );
        let implied = CoverageProvider::with_branch("cargo-llvm-cov".to_string(), false)
            .with_per_file(false, true);
        assert!(implied.per_file);
        assert!(implied.uncovered_lines);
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

    #[test]
    fn parse_full_json_relative_paths_sorts_and_uncovered_ranges() {
        let provider = CoverageProvider::new("cargo-llvm-cov".to_string());
        let json = r#"{
          "data": [{
            "totals": { "lines": { "count": 12, "covered": 10, "percent": 83.333333 } },
            "files": [
              {
                "filename": "/work/crate/src/b.rs",
                "summary": { "lines": { "count": 4, "covered": 3, "percent": 75.0 } },
                "segments": [[1, 1, 1, true, true, false], [1, 20, 0, true, false, false], [2, 1, 0, true, true, false], [2, 9, 0, false, false, false]]
              },
              {
                "filename": "/work/crate/src/a.rs",
                "summary": { "lines": { "count": 8, "covered": 7, "percent": 87.5 } },
                "segments": [[5, 1, 0, true, true, false], [4, 1, 1, true, true, false], [4, 5, 0, false, false, false]]
              },
              {
                "filename": "/outside/other.rs",
                "summary": { "lines": { "count": 1, "covered": 0, "percent": 0.0 } }
              }
            ]
          }]
        }"#;
        let root = Path::new("/work/crate");
        let (summary, files) = provider.parse_full_json(json, root).unwrap();
        assert!((summary.line_rate - 0.83333333).abs() < 1e-6);
        assert_eq!(summary.lines_covered, 10);
        assert_eq!(summary.lines_total, 12);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].file, PathBuf::from("src/a.rs"));
        assert_eq!(files[0].uncovered_lines, vec![5]);
        assert_eq!(files[1].file, PathBuf::from("src/b.rs"));
        assert_eq!(files[1].uncovered_lines, vec![2]);
    }

    #[test]
    fn parse_full_json_malformed_inputs_return_err_without_panic() {
        let provider = CoverageProvider::new("cargo-llvm-cov".to_string());
        let root = Path::new("/work/crate");
        assert!(provider.parse_full_json("{not json", root).is_err());
        assert!(provider.parse_full_json("{\"data\":[]}", root).is_err());
        assert!(provider.parse_full_json("{\"data\":[{}]}", root).is_err());
    }

    #[test]
    fn segment_line_table_expands_multiline_regions_and_wraps_counts() {
        let provider = CoverageProvider::new("cargo-llvm-cov".to_string());
        // Multi-line region starting at line 10 with count 0, no interior segments
        // until line 14 (covered), plus a closure-like line 20 with both a 9-count
        // region entry and a 0-count sub-region on the same line.
        let json = r#"{
          "data": [{
            "totals": { "lines": { "count": 7, "covered": 3, "percent": 42.857 } },
            "files": [{
              "filename": "/work/crate/src/multi.rs",
              "summary": { "lines": { "count": 7, "covered": 3, "percent": 42.857 } },
              "segments": [
                [10, 1, 0, true, true, false],
                [10, 40, 0, true, false, false],
                [14, 1, 3, true, true, false],
                [16, 1, 0, false, true, false],
                [17, 1, 0, false, false, true],
                [20, 5, 9, true, true, false],
                [20, 65, 0, true, true, false]
              ]
            }]
          }]
        }"#;
        let (_, files) = provider
            .parse_full_json(json, Path::new("/work/crate"))
            .unwrap();
        // 10..=13 inherit wrapped count 0 (has_count=true); 14 and 15 count 3;
        // 16 starts a skipped region (unmapped); 17 gap-only with non-count wrapped (unmapped);
        // 20 has max(9, 0) = 9 so it is covered despite the 0-count sub-expression.
        assert_eq!(files[0].uncovered_lines, vec![10, 11, 12, 13]);
        assert_eq!(files[0].lines_total, 7);
        assert_eq!(files[0].lines_covered, 3);
    }

    #[test]
    fn segment_line_table_skipped_and_non_count_segments_not_falsely_uncovered() {
        // json.rs-style closure fallback: line 8 has region entry count 9 and
        // zero-count region entry count 0; line 8 must NOT be listed uncovered.
        let (counts, unc) = line_counts_from_segments(&[
            vec![
                serde_json::json!(7),
                serde_json::json!(5),
                serde_json::json!(9),
                serde_json::json!(true),
                serde_json::json!(true),
                serde_json::json!(false),
            ],
            vec![
                serde_json::json!(8),
                serde_json::json!(9),
                serde_json::json!(9),
                serde_json::json!(true),
                serde_json::json!(true),
                serde_json::json!(false),
            ],
            vec![
                serde_json::json!(8),
                serde_json::json!(65),
                serde_json::json!(0),
                serde_json::json!(true),
                serde_json::json!(true),
                serde_json::json!(false),
            ],
        ]);
        assert_eq!(counts.get(&8), Some(&9));
        assert!(unc.is_empty());
    }

    #[test]
    fn segment_line_table_llvm_max_of_wrapped_and_region_entry_counts() {
        // LLVM LineCoverageStats takes max(wrapped count, region-entry counts):
        // a 0-count region entry on line 2 with wrapped count 1 from line 1 yields
        // line count 1 (covered), matching llvm-cov's line table.
        let (_, unc) = line_counts_from_segments(&[
            vec![
                serde_json::json!(1),
                serde_json::json!(1),
                serde_json::json!(1),
                serde_json::json!(true),
                serde_json::json!(true),
                serde_json::json!(false),
            ],
            vec![
                serde_json::json!(2),
                serde_json::json!(1),
                serde_json::json!(0),
                serde_json::json!(true),
                serde_json::json!(true),
                serde_json::json!(false),
            ],
        ]);
        assert!(unc.is_empty(), "LLVM max(1, 0) = 1 on line 2, got {unc:?}");
    }
}
