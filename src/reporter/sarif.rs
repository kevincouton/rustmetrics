//! SARIF 2.1.0 reporter (#44): enriched `driver.rules` with `helpUri` /
//! `fullDescription` / `defaultConfiguration.level` / `properties.tags`,
//! guaranteed `ruleId` membership, structured relative locations on every result,
//! and deterministic line-independent `partialFingerprints` (`rustmetrics/v1`).
//!
//! Severity policy:
//! - `level: "error"` — every `threshold_violations` entry (threshold gates) and
//!   every `provider_error` result from `report.errors` (partial-run failures).
//! - `level: "warning"` — informational per-item `dead_code` and `unused_deps`
//!   findings (gated via `max_dead_code_items` / `max_unused_deps` threshold rules).

use crate::model::{ProviderErrorInfo, Report, ThresholdViolation};
use crate::reporter::{relative_posix_path, relative_posix_uri, Reporter};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub struct SarifReporter;

pub const SARIF_SCHEMA_URL: &str = "https://json.schemastore.org/sarif-2.1.0.json";
pub const RULES_HELP_URI: &str = "https://kevincouton.github.io/rustmetrics/#rules";
pub const FINGERPRINT_KEY: &str = "rustmetrics/v1";
const PROVIDER_ERROR_RULE: &str = "provider_error";
/// Fallback anchor for project-wide violations / provider errors so GitHub Code
/// Scanning never drops alerts that lack a single source file.
const PROJECT_FALLBACK_URI: &str = "Cargo.toml";

struct RuleDoc {
    id: &'static str,
    level: &'static str,
    short: &'static str,
    full: &'static str,
    tag: &'static str,
}

const RULE_DOCS: &[RuleDoc] = &[
    RuleDoc {
        id: "dead_code",
        level: "warning",
        short: "Unused code item reported by rustc",
        full: "Informational per-item finding from rustc's dead_code lint (warning level); enforce a cap with max_dead_code_items.",
        tag: "dead-code",
    },
    RuleDoc {
        id: "max_dead_code_items",
        level: "error",
        short: "Too many dead-code items",
        full: "Fails when dead-code items exceed thresholds.max_dead_code_items.",
        tag: "dead-code",
    },
    RuleDoc {
        id: "max_function_lines",
        level: "error",
        short: "Function exceeds maximum line count",
        full: "Fails when a function's line count exceeds thresholds.max_function_lines.",
        tag: "function-size",
    },
    RuleDoc {
        id: "max_function_statements",
        level: "error",
        short: "Function exceeds maximum statement count",
        full: "Fails when a function's statement count exceeds thresholds.max_function_statements.",
        tag: "function-size",
    },
    RuleDoc {
        id: "max_unused_deps",
        level: "error",
        short: "Too many unused dependencies",
        full: "Fails when unused Cargo dependencies reported by cargo-machete exceed thresholds.max_unused_deps.",
        tag: "dependencies",
    },
    RuleDoc {
        id: "min_branch_coverage",
        level: "error",
        short: "Branch coverage below minimum",
        full: "Fails when branch coverage is below thresholds.min_branch_coverage or unmeasured on a succeeded coverage run (fails closed).",
        tag: "coverage",
    },
    RuleDoc {
        id: "min_diff_coverage",
        level: "error",
        short: "Diff coverage below minimum",
        full: "Fails when changed-line coverage against diff_base is below thresholds.min_diff_coverage, or diff coverage is unmeasured.",
        tag: "coverage",
    },
    RuleDoc {
        id: "min_function_coverage",
        level: "error",
        short: "Function coverage below minimum",
        full: "Fails when function coverage is below thresholds.min_function_coverage or unmeasured on a succeeded coverage run (fails closed).",
        tag: "coverage",
    },
    RuleDoc {
        id: "min_line_coverage",
        level: "error",
        short: "Line coverage below minimum",
        full: "Fails when line coverage is below thresholds.min_line_coverage.",
        tag: "coverage",
    },
    RuleDoc {
        id: "provider_error",
        level: "error",
        short: "rustmetrics provider error (partial run — unevaluated gates)",
        full: "A provider or diff-coverage command failed during a --partial-on-error run; affected thresholds were left unevaluated and listed in errors[].",
        tag: "provider-error",
    },
    RuleDoc {
        id: "unused_deps",
        level: "warning",
        short: "Unused Cargo dependency reported by cargo-machete",
        full: "Informational per-dependency finding from cargo-machete (warning level); enforce a cap with max_unused_deps.",
        tag: "dependencies",
    },
];

fn rule_json(id: &str, level: &str, short: &str, full: &str, tags: &[&str]) -> Value {
    json!({
        "id": id,
        "shortDescription": { "text": short },
        "fullDescription": { "text": full },
        "helpUri": RULES_HELP_URI,
        "defaultConfiguration": { "level": level },
        "properties": { "tags": tags }
    })
}

fn build_rules(results: &[Value]) -> Vec<Value> {
    let mut by_id: BTreeMap<String, Value> = RULE_DOCS
        .iter()
        .map(|d| {
            (
                d.id.to_string(),
                rule_json(d.id, d.level, d.short, d.full, &[d.tag, "rustmetrics"]),
            )
        })
        .collect();
    for result in results {
        if let Some(id) = result.get("ruleId").and_then(Value::as_str) {
            by_id.entry(id.to_string()).or_insert_with(|| {
                rule_json(
                    id,
                    "error",
                    &format!("rustmetrics {id} check"),
                    &format!("Threshold/policy finding emitted under rule `{id}` (dynamically declared so every result ruleId resolves to a unique rule)."),
                    &["rustmetrics", "threshold"],
                )
            });
        }
    }
    by_id.into_values().collect()
}

/// FNV-1a 64-bit hash formatted as 16 lowercase hex characters (pure stdlib, zero deps).
pub fn fnv1a_64_hex(input: &str) -> String {
    let mut hash: u64 = 0xcbf29ce4_84222325;
    for byte in input.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn fingerprints(input: &str) -> Value {
    json!({ FINGERPRINT_KEY: fnv1a_64_hex(input) })
}

fn file_location(uri: String, line: usize, column: usize) -> Value {
    json!({
        "physicalLocation": {
            "artifactLocation": { "uri": uri },
            "region": {
                "startLine": line.max(1),
                "startColumn": column.max(1)
            }
        }
    })
}

fn violation_symbol<'a>(report: &'a Report, v: &ThresholdViolation) -> &'a str {
    let (Some(file), Some(line)) = (v.file.as_deref(), v.line) else {
        return "";
    };
    let rel = relative_posix_path(file, &report.crate_root);
    report
        .function_sizes
        .iter()
        .find(|f| f.line_start == line && relative_posix_path(&f.file, &report.crate_root) == rel)
        .map_or("", |f| f.name.as_str())
}

fn dead_results(report: &Report) -> Vec<Value> {
    report
        .dead_code
        .iter()
        .map(|item| {
            let uri = relative_posix_uri(&item.file, &report.crate_root);
            let fp_input = format!("dead_code\n{uri}\n{}\n{}", item.item_kind, item.name);
            json!({
                "ruleId": "dead_code",
                "level": "warning",
                "message": {
                    "text": format!("unused {} `{}`", item.item_kind, item.name)
                },
                "locations": [file_location(uri, item.line, item.column)],
                "partialFingerprints": fingerprints(&fp_input)
            })
        })
        .collect()
}

fn unused_dep_results(report: &Report) -> Vec<Value> {
    report
        .unused_deps
        .iter()
        .map(|d| {
            let uri = relative_posix_uri(&d.manifest_path, &report.crate_root);
            let fp_input = format!("unused_deps\n{uri}\n{}\n{}", d.package_name, d.name);
            json!({
                "ruleId": "unused_deps",
                "level": "warning",
                "message": {
                    "text": format!("unused dependency `{}` in package `{}`", d.name, d.package_name)
                },
                "locations": [file_location(uri, 1, 1)],
                "partialFingerprints": fingerprints(&fp_input)
            })
        })
        .collect()
}

fn violation_results(report: &Report) -> Vec<Value> {
    report
        .threshold_violations
        .iter()
        .map(|v| {
            let uri = v.file.as_deref().map_or_else(
                || PROJECT_FALLBACK_URI.to_string(),
                |f| relative_posix_uri(f, &report.crate_root),
            );
            let symbol = violation_symbol(report, v);
            let fp_input = format!("{}\n{}\n{}", v.threshold, uri, symbol);
            json!({
                "ruleId": v.threshold,
                "level": "error",
                "message": { "text": v.detail },
                "locations": [file_location(uri, v.line.unwrap_or(1), 1)],
                "partialFingerprints": fingerprints(&fp_input)
            })
        })
        .collect()
}

fn error_message(e: &ProviderErrorInfo) -> String {
    let gates = if e.affected_thresholds.is_empty() {
        "none configured".to_string()
    } else {
        e.affected_thresholds.join(", ")
    };
    format!(
        "provider `{}` failed (kind {}, tool {}): {}. Remediation: {}. Unevaluated thresholds: {}",
        e.provider, e.kind, e.tool, e.message, e.remediation, gates
    )
}

fn render_error_results(report: &Report) -> Vec<Value> {
    report
        .errors
        .iter()
        .map(|e| {
            let msg = error_message(e);
            // Include kind + tool + message so two errors for the same provider
            // (e.g. summary llvm-cov failure and diff lcov failure) never collide.
            let fp_input = format!(
                "{PROVIDER_ERROR_RULE}\n{}\n{}\n{}\n{}",
                e.provider, e.kind, e.tool, e.message
            );
            json!({
                "ruleId": PROVIDER_ERROR_RULE,
                "level": "error",
                "message": { "text": msg },
                "locations": [file_location(PROJECT_FALLBACK_URI.to_string(), 1, 1)],
                "partialFingerprints": fingerprints(&fp_input)
            })
        })
        .collect()
}

impl Reporter for SarifReporter {
    fn render(&self, report: &Report) -> String {
        let mut results = dead_results(report);
        results.extend(unused_dep_results(report));
        results.extend(violation_results(report));
        results.extend(render_error_results(report));

        let rules = build_rules(&results);
        let indices: BTreeMap<String, usize> = rules
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.get("id")?.as_str().map(|id| (id.to_string(), i)))
            .collect();
        for result in &mut results {
            if let Some(id) = result.get("ruleId").and_then(Value::as_str) {
                if let Some(idx) = indices.get(id) {
                    result["ruleIndex"] = json!(idx);
                }
            }
        }

        let sarif = json!({
            "$schema": SARIF_SCHEMA_URL,
            "version": "2.1.0",
            "runs": [{
                "tool": {
                    "driver": {
                        "name": "rustmetrics",
                        "version": env!("CARGO_PKG_VERSION"),
                        "informationUri": "https://github.com/kevincouton/rustmetrics",
                        "rules": rules
                    }
                },
                "results": results
            }]
        });
        serde_json::to_string_pretty(&sarif).unwrap_or_else(|_| "{}".to_string())
    }
}

/// Set of rule IDs declared by static metadata (exposed for site/test cross-checks).
pub fn known_rule_ids() -> BTreeSet<&'static str> {
    RULE_DOCS.iter().map(|d| d.id).collect()
}
