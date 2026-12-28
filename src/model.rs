use crate::config::Thresholds;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Format sorted line numbers into compact ranges (`112-113, 118-120`).
///
/// Input is sorted and deduplicated first so unsorted or repeated line numbers
/// never produce duplicate ranges. An empty slice returns `""`.
pub fn format_line_ranges(lines: &[u64]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let sorted: BTreeSet<u64> = lines.iter().copied().collect();
    let values: Vec<u64> = sorted.into_iter().collect();
    let mut parts = Vec::new();
    let mut idx = 0;
    while idx < values.len() {
        let start = values[idx];
        let mut end = start;
        while idx + 1 < values.len() && values[idx + 1] == end + 1 {
            end = values[idx + 1];
            idx += 1;
        }
        if end > start {
            parts.push(format!("{start}-{end}"));
        } else {
            parts.push(start.to_string());
        }
        idx += 1;
    }
    parts.join(", ")
}

/// Convert a path into a `/`-separated path relative to `crate_root` when it
/// lives under `crate_root` (lexically or after canonicalization).
/// Returns `None` when the path is outside `crate_root` or cannot be relativized.
pub fn relative_posix_path(path: &Path, crate_root: &Path) -> Option<String> {
    let strip_from = |base: &Path| -> Option<String> {
        let rel = path.strip_prefix(base).ok()?;
        Some(clean_relative_string(&rel.to_string_lossy()))
    };
    if let Some(rel) = strip_from(crate_root) {
        if !rel.is_empty() {
            return Some(rel);
        }
    }
    if let Ok(canonical_root) = crate_root.canonicalize() {
        let probe = path.canonicalize().unwrap_or_else(|_| {
            crate_root
                .join(path)
                .canonicalize()
                .unwrap_or_else(|_| path.to_path_buf())
        });
        if let Ok(rel) = probe.strip_prefix(&canonical_root) {
            return Some(clean_relative_string(&rel.to_string_lossy()));
        }
    }
    if !path.is_absolute() {
        let s = clean_relative_string(&path.to_string_lossy());
        if !s.is_empty() && s != ".." && !s.starts_with("../") {
            return Some(s);
        }
    }
    None
}

fn clean_relative_string(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    replaced
        .strip_prefix("./")
        .unwrap_or(&replaced)
        .trim_end_matches('/')
        .to_string()
}

/// Display path helper for reporters: strips `crate_root` when possible and
/// normalizes separators to `/`. Falls back to a cleaned relative string.
pub fn display_path(path: &Path, crate_root: &Path) -> String {
    if let Some(rel) = relative_posix_path(path, crate_root) {
        return rel;
    }
    let cleaned = clean_relative_string(&path.to_string_lossy());
    if path.is_absolute() {
        // Avoid leaking machine-specific prefixes for files outside crate_root.
        if let Some(idx) = cleaned.find("/src/") {
            return cleaned[idx + 1..].to_string();
        }
        return path.file_name().map_or_else(
            || "unknown".to_string(),
            |name| name.to_string_lossy().replace('\\', "/"),
        );
    }
    cleaned
}

pub const DEFAULT_MIN_LINES_FOR_LOWEST: usize = 10;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct FileCoverage {
    pub file: PathBuf,
    pub lines_covered: u64,
    pub lines_total: u64,
    pub line_rate: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uncovered_lines: Vec<u64>,
}

/// Bottom-N files by line coverage among files with at least `min_lines`
/// executable lines. Deterministic tie-break by ascending `file` path.
pub fn lowest_coverage_files(
    files: &[FileCoverage],
    min_lines: u64,
    limit: usize,
) -> Vec<&FileCoverage> {
    let mut filtered: Vec<&FileCoverage> = files
        .iter()
        .filter(|f| f.lines_total >= min_lines)
        .collect();
    filtered.sort_by(|a, b| {
        a.line_rate
            .partial_cmp(&b.line_rate)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.file.cmp(&b.file))
    });
    filtered.into_iter().take(limit).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Note,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct CoverageSummary {
    pub line_rate: f64,
    pub branch_rate: Option<f64>,
    pub function_rate: Option<f64>,
    pub lines_covered: u64,
    pub lines_total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct FunctionMetric {
    pub file: PathBuf,
    pub name: String,
    pub line_start: usize,
    pub line_end: usize,
    pub line_count: usize,
    pub statement_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct DeadCodeItem {
    pub file: PathBuf,
    pub name: String,
    pub item_kind: String,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ThresholdViolation {
    pub threshold: String,
    pub actual: f64,
    pub limit: f64,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// Workspace member package name for per-crate gate violations (`None` in single-crate mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ProviderErrorInfo {
    pub provider: String,
    pub kind: String,
    pub tool: String,
    pub message: String,
    pub remediation: String,
    pub affected_thresholds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct DiffCoverage {
    pub base_ref: String,
    pub lines_changed: u64,
    pub lines_covered: u64,
    pub line_rate: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct UnusedDependency {
    pub manifest_path: PathBuf,
    pub package_name: String,
    pub name: String,
}

/// Per-stage wall-clock durations in milliseconds.
///
/// Informational ONLY (environment-dependent): never read by threshold or
/// gate decisions, and never emitted unless `--timings` is explicitly passed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct TimingsMs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dead_code: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unused_deps: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_coverage: Option<u64>,
}

/// Optional build/run metadata attached only when `--meta` or `--timings` is set.
/// Never contains wall-clock timestamps so `--meta` without `--timings` is deterministic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ReportMeta {
    pub rustmetrics_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timings_ms: Option<TimingsMs>,
    /// Logical coverage passes run by rustmetrics (a `--branch` pass that falls back
    /// after nightly rejection counts as 1 logical pass; `0` when replaying
    /// `--coverage-report` or when coverage is not run without a standalone diff pass;
    /// a standalone LCOV diff fallback pass adds to the count).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_invocations: Option<u32>,
    pub truncated: bool,
}

fn default_report_schema_version() -> u32 {
    crate::version::REPORT_SCHEMA_VERSION
}

/// Serialize `crate_root` as `"."` on the wire while keeping the real `PathBuf`
/// in memory for snippet confinement and path relativization.
fn serialize_crate_root_dot<S: serde::Serializer>(
    _: &PathBuf,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(".")
}

/// Per-member gate results in workspace mode. All `file` / `manifest_path` paths inside
/// this struct are workspace-root-relative POSIX paths so they resolve directly against
/// `Report::crate_root` (the workspace root).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct MemberReport {
    /// Cargo package name.
    pub name: String,
    /// Manifest directory relative to workspace root (`/` separators; `"."` for root package).
    pub manifest_dir: String,
    /// Effective thresholds after applying ordered `[[overrides]]` rules.
    #[serde(default)]
    pub thresholds: Thresholds,
    /// Member line coverage sliced from the shared workspace line-hit table (branch/function rates unmeasured in v1).
    #[serde(default)]
    pub coverage: Option<CoverageSummary>,
    /// Dead-code items found in this member (paths relative to workspace root).
    #[serde(default)]
    pub dead_code: Vec<DeadCodeItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub function_sizes: Vec<FunctionMetric>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unused_deps: Vec<UnusedDependency>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_coverage: Option<DiffCoverage>,
    /// Gate violations measured on this member (also present in top-level `threshold_violations`).
    #[serde(default)]
    pub violations: Vec<ThresholdViolation>,
    /// True when this member has no threshold violations and no member-local provider failure.
    pub passed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct Report {
    #[serde(default = "default_report_schema_version")]
    pub schema_version: u32,
    #[serde(serialize_with = "serialize_crate_root_dot")]
    #[schemars(with = "String")]
    pub crate_root: PathBuf,
    #[serde(default)]
    pub coverage: Option<CoverageSummary>,
    #[serde(default)]
    pub dead_code: Vec<DeadCodeItem>,
    #[serde(default)]
    pub function_sizes: Vec<FunctionMetric>,
    #[serde(default)]
    pub threshold_violations: Vec<ThresholdViolation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_coverage: Option<DiffCoverage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unused_deps: Vec<UnusedDependency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ProviderErrorInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_coverage: Vec<FileCoverage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<ReportMeta>,
    /// Per-member results when running in `--workspace` mode (empty and omitted in single-crate mode).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<MemberReport>,
}

/// Pretty JSON Schema (Draft 2020-12) for the versioned `Report` JSON payload.
pub fn report_schema_json() -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(&schemars::schema_for!(Report))
}

impl Report {
    pub fn new(crate_root: PathBuf) -> Self {
        Self {
            schema_version: default_report_schema_version(),
            crate_root,
            coverage: None,
            dead_code: Vec::new(),
            function_sizes: Vec::new(),
            threshold_violations: Vec::new(),
            diff_coverage: None,
            unused_deps: Vec::new(),
            errors: Vec::new(),
            file_coverage: Vec::new(),
            meta: None,
            members: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_serializes_to_lowercase() {
        assert_eq!(
            serde_json::to_string(&Severity::Error).unwrap(),
            "\"error\""
        );
        assert_eq!(
            serde_json::to_string(&Severity::Warning).unwrap(),
            "\"warning\""
        );
        assert_eq!(serde_json::to_string(&Severity::Note).unwrap(), "\"note\"");
    }

    #[test]
    fn severity_deserializes_from_lowercase() {
        assert_eq!(
            serde_json::from_str::<Severity>("\"error\"").unwrap(),
            Severity::Error
        );
        assert_eq!(
            serde_json::from_str::<Severity>("\"warning\"").unwrap(),
            Severity::Warning
        );
        assert_eq!(
            serde_json::from_str::<Severity>("\"note\"").unwrap(),
            Severity::Note
        );
    }

    #[test]
    fn report_new_initializes_empty() {
        let root = PathBuf::from("/tmp/test-crate");
        let report = Report::new(root.clone());

        assert_eq!(report.crate_root, root);
        assert!(report.coverage.is_none());
        assert!(report.dead_code.is_empty());
        assert!(report.function_sizes.is_empty());
        assert!(report.threshold_violations.is_empty());
    }

    #[test]
    fn coverage_summary_round_trips_json() {
        let summary = CoverageSummary {
            line_rate: 0.85,
            branch_rate: Some(0.75),
            function_rate: None,
            lines_covered: 42,
            lines_total: 50,
        };

        let json = serde_json::to_string(&summary).unwrap();
        let parsed: CoverageSummary = serde_json::from_str(&json).unwrap();

        assert!((parsed.line_rate - summary.line_rate).abs() < f64::EPSILON);
        assert_eq!(parsed.branch_rate, summary.branch_rate);
        assert_eq!(parsed.function_rate, summary.function_rate);
        assert_eq!(parsed.lines_covered, summary.lines_covered);
        assert_eq!(parsed.lines_total, summary.lines_total);
    }

    #[test]
    fn function_metric_round_trips_json() {
        let metric = FunctionMetric {
            file: PathBuf::from("src/lib.rs"),
            name: "foo".into(),
            line_start: 10,
            line_end: 25,
            line_count: 16,
            statement_count: 5,
        };

        let json = serde_json::to_string(&metric).unwrap();
        let parsed: FunctionMetric = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed.file, metric.file);
        assert_eq!(parsed.name, metric.name);
        assert_eq!(parsed.line_start, metric.line_start);
        assert_eq!(parsed.line_end, metric.line_end);
        assert_eq!(parsed.line_count, metric.line_count);
        assert_eq!(parsed.statement_count, metric.statement_count);
    }

    #[test]
    fn dead_code_item_round_trips_json() {
        let item = DeadCodeItem {
            file: PathBuf::from("src/lib.rs"),
            name: "unused_fn".into(),
            item_kind: "fn".into(),
            line: 7,
            column: 4,
        };

        let json = serde_json::to_string(&item).unwrap();
        let parsed: DeadCodeItem = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed.file, item.file);
        assert_eq!(parsed.name, item.name);
        assert_eq!(parsed.item_kind, item.item_kind);
        assert_eq!(parsed.line, item.line);
        assert_eq!(parsed.column, item.column);
    }

    #[test]
    fn threshold_violation_round_trips_json() {
        let violation = ThresholdViolation {
            threshold: "function-size".into(),
            actual: 120.0,
            limit: 100.0,
            detail: "function foo is too large".into(),
            file: None,
            line: None,
            member: None,
        };

        let json = serde_json::to_string(&violation).unwrap();
        let parsed: ThresholdViolation = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed.threshold, violation.threshold);
        assert!((parsed.actual - violation.actual).abs() < f64::EPSILON);
        assert!((parsed.limit - violation.limit).abs() < f64::EPSILON);
        assert_eq!(parsed.detail, violation.detail);
    }

    #[test]
    fn format_line_ranges_empty_and_single() {
        assert_eq!(format_line_ranges(&[]), "");
        assert_eq!(format_line_ranges(&[5]), "5");
        assert_eq!(format_line_ranges(&[42, 42]), "42");
    }

    #[test]
    fn format_line_ranges_contiguous_runs_and_pairs() {
        assert_eq!(format_line_ranges(&[3, 4, 5]), "3-5");
        assert_eq!(format_line_ranges(&[113, 112]), "112-113");
    }

    #[test]
    fn format_line_ranges_non_contiguous_and_unsorted_duplicates() {
        assert_eq!(
            format_line_ranges(&[120, 3, 119, 118, 12, 3, 7, 4, 5, 6, 21, 20]),
            "3-7, 12, 20-21, 118-120"
        );
    }

    #[test]
    fn file_coverage_and_report_backward_compatible_json() {
        let old_json = r#"{"crate_root":".","coverage":null,"dead_code":[],"function_sizes":[],"threshold_violations":[]}"#;
        let parsed: Report = serde_json::from_str(old_json).unwrap();
        assert!(parsed.file_coverage.is_empty());
        let out = serde_json::to_string(&parsed).unwrap();
        assert!(!out.contains("file_coverage"), "{out}");

        let fc = FileCoverage {
            file: PathBuf::from("src/api/pay.rs"),
            lines_covered: 82,
            lines_total: 110,
            line_rate: 82.0 / 110.0,
            uncovered_lines: vec![112, 113, 118],
        };
        let mut report = Report::new(PathBuf::from("."));
        report.file_coverage.push(fc);
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["file_coverage"][0]["file"], "src/api/pay.rs");
        assert_eq!(json["file_coverage"][0]["uncovered_lines"][1], 113);
        let round: Report = serde_json::from_value(json).unwrap();
        assert_eq!(round.file_coverage.len(), 1);
    }

    #[test]
    fn lowest_coverage_files_filters_min_lines_and_ties() {
        let files = vec![
            FileCoverage {
                file: PathBuf::from("src/tiny.rs"),
                lines_covered: 0,
                lines_total: 1,
                line_rate: 0.0,
                uncovered_lines: vec![1],
            },
            FileCoverage {
                file: PathBuf::from("src/b.rs"),
                lines_covered: 5,
                lines_total: 20,
                line_rate: 0.25,
                uncovered_lines: vec![],
            },
            FileCoverage {
                file: PathBuf::from("src/a.rs"),
                lines_covered: 5,
                lines_total: 20,
                line_rate: 0.25,
                uncovered_lines: vec![],
            },
        ];
        let lowest = lowest_coverage_files(&files, 10, 10);
        assert_eq!(lowest.len(), 2);
        assert_eq!(lowest[0].file, PathBuf::from("src/a.rs"));
        assert_eq!(lowest[1].file, PathBuf::from("src/b.rs"));
        assert_eq!(lowest_coverage_files(&files, 10, 1).len(), 1);
    }

    #[test]
    fn relative_posix_path_strips_root_and_normalizes_separators() {
        let root = Path::new("/tmp/crate-x");
        assert_eq!(
            relative_posix_path(Path::new("/tmp/crate-x/src/a.rs"), root),
            Some("src/a.rs".to_string())
        );
        assert_eq!(
            relative_posix_path(Path::new("src/a.rs"), root),
            Some("src/a.rs".to_string())
        );
        assert_eq!(relative_posix_path(Path::new("/other/b.rs"), root), None);
    }
}
