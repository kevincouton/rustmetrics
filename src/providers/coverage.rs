use crate::model::{relative_posix_path, CoverageSummary, FileCoverage};
use crate::providers::{MetricError, MetricProvider, ProviderOutput};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct CoverageProvider {
    command: String,
    branch: bool,
    per_file: bool,
    uncovered_lines: bool,
}

impl CoverageProvider {
    pub fn new(command: String) -> Self {
        Self::with_branch(command, true)
    }

    pub fn with_branch(command: String, branch: bool) -> Self {
        Self {
            command,
            branch,
            per_file: false,
            uncovered_lines: false,
        }
    }

    /// Enable per-file coverage from the single llvm-cov JSON run. When
    /// `uncovered_lines` is true, per-file data is auto-enabled.
    pub fn with_per_file(mut self, per_file: bool, uncovered_lines: bool) -> Self {
        self.uncovered_lines = uncovered_lines;
        self.per_file = per_file || uncovered_lines;
        self
    }

    fn summary_args(&self, branch: bool) -> Vec<&'static str> {
        let mut args = vec!["llvm-cov", "--json"];
        if !self.per_file {
            args.push("--summary-only");
        }
        if branch {
            args.push("--branch");
        }
        args
    }

    fn run_summary(
        &self,
        crate_root: &Path,
        branch: bool,
    ) -> Result<std::process::Output, MetricError> {
        let mut cmd = if self.command == "cargo-llvm-cov" {
            let mut c = Command::new("cargo");
            c.args(self.summary_args(branch));
            c
        } else {
            Command::new(&self.command)
        };
        cmd.current_dir(crate_root);
        crate::providers::sanitize_nested_coverage_env(&mut cmd);
        cmd.output().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                MetricError::ToolNotFound {
                    tool: self.command.clone(),
                }
            } else {
                MetricError::CommandFailed {
                    command: self.command.clone(),
                    source: e,
                }
            }
        })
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
        let data = first_data(text)?;
        let summary = Self::summary_from_totals(&data.totals);
        let mut by_file: BTreeMap<String, FileCoverage> = BTreeMap::new();
        for raw_file in &data.files {
            if let Some(fc) = file_coverage_from_json(raw_file, crate_root) {
                by_file
                    .entry(fc.file.to_string_lossy().into_owned())
                    .and_modify(|existing| {
                        if fc.uncovered_lines.len() > existing.uncovered_lines.len() {
                            existing.uncovered_lines.clone_from(&fc.uncovered_lines);
                        }
                    })
                    .or_insert(fc);
            }
        }
        Ok((summary, by_file.into_values().collect()))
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

fn file_coverage_from_json(raw: &LlvmCovFile, crate_root: &Path) -> Option<FileCoverage> {
    let rel = relative_posix_path(Path::new(&raw.filename), crate_root)?;
    if rel.is_empty() {
        return None;
    }
    let (line_counts, uncovered_lines) = line_counts_from_segments(&raw.segments);
    let (lines_covered, lines_total, line_rate) = match &raw.summary {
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
    Some(FileCoverage {
        file: PathBuf::from(rel),
        lines_covered,
        lines_total,
        line_rate,
        uncovered_lines,
    })
}

/// Derive per-line max hit count and uncovered executable lines from llvm-cov segments.
/// Segment tuple layout (verified against llvm-cov 0.9.4 + LCOV DA output):
/// `[line, column, execution_count, has_count, is_region_entry, is_gap_region]`.
fn line_counts_from_segments(
    segments: &[Vec<serde_json::Value>],
) -> (BTreeMap<u64, u64>, Vec<u64>) {
    let mut line_counts: BTreeMap<u64, u64> = BTreeMap::new();
    for seg in segments {
        let line = seg.first().and_then(serde_json::Value::as_u64);
        let count = seg.get(2).and_then(serde_json::Value::as_u64);
        let has_count = seg
            .get(3)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let is_gap = seg
            .get(5)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        if let (Some(line), Some(count)) = (line, count) {
            if has_count && !is_gap {
                let entry = line_counts.entry(line).or_insert(0);
                *entry = (*entry).max(count);
            }
        }
    }
    let uncovered: BTreeSet<u64> = line_counts
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(line, _)| *line)
        .collect();
    (line_counts, uncovered.into_iter().collect())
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
        let mut output = self.run_summary(crate_root, self.branch)?;
        if self.command == "cargo-llvm-cov"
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
        if self.per_file {
            let (summary, mut files) = self.parse_full_json(&stdout, crate_root)?;
            if !self.uncovered_lines {
                for file in &mut files {
                    file.uncovered_lines.clear();
                }
            }
            eprintln!(
                "coverage: {:.1}% lines covered ({} / {} lines; {} files)",
                summary.line_rate * 100.0,
                summary.lines_covered,
                summary.lines_total,
                files.len()
            );
            return Ok(ProviderOutput::CoverageWithFiles(summary, files));
        }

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
    fn per_file_drops_summary_only_and_uncovered_implies_per_file() {
        let provider = CoverageProvider::with_branch("cargo-llvm-cov".to_string(), true)
            .with_per_file(true, false);
        assert_eq!(
            provider.summary_args(true),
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
                "segments": [[1, 1, 1, true, true, false], [2, 1, 0, true, true, false], [2, 9, 0, false, false, false]]
              },
              {
                "filename": "/work/crate/src/a.rs",
                "summary": { "lines": { "count": 8, "covered": 7, "percent": 87.5 } },
                "segments": [[5, 1, 0, true, true, false], [4, 1, 1, true, true, false], [4, 5, 1, false, false, false]]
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
}
