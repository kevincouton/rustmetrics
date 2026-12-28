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
use crate::reporter::{
    relative_posix_artifact as relative_posix_path, relative_posix_uri, Reporter,
};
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
        id: "gate_loosened",
        level: "error",
        short: "Gate loosened against base configuration",
        full: "Flags weakened thresholds, provider gates, or lint flags versus governance.verify_against; restore the gate or obtain maintainer override via governance.allow_relax.",
        tag: "governance",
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
        "name": id,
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

/// Extract a stable config-key prefix from details like
/// `"min_line_coverage: base 0.8 -> current 0.5 ..."` (B2b `gate_loosened` format).
fn config_key_prefix(v: &ThresholdViolation) -> Option<&str> {
    let (head, tail) = v.detail.split_once(':')?;
    let key = head.trim();
    let valid_key = !key.is_empty()
        && key.len() <= 80
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    (valid_key && (v.threshold == "gate_loosened" || tail.contains("->"))).then_some(key)
}

/// Non-empty fallback identity when no `FunctionMetric` matches `(file, line)`:
/// 1. config-key prefix (`gate_loosened` / `<key>: base -> current`) — line-shift stable;
/// 2. `line-{line}` for other located findings (distinct lines never collide, at the
///    cost of line-shift stability for non-function anchors);
/// 3. deterministic hash of normalized whitespace detail for file-wide findings.
fn fallback_violation_symbol(v: &ThresholdViolation) -> String {
    if let Some(key) = config_key_prefix(v) {
        return key.to_string();
    }
    if let Some(line) = v.line.filter(|l| *l >= 1) {
        return format!("line-{line}");
    }
    let normalized = v.detail.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("detail-{}", fnv1a_64_hex(&normalized))
}

fn violation_symbol(report: &Report, v: &ThresholdViolation) -> String {
    if let (Some(file), Some(line)) = (v.file.as_deref(), v.line) {
        let rel = relative_posix_path(file, &report.crate_root);
        if let Some(f) = report.function_sizes.iter().find(|f| {
            f.line_start == line && relative_posix_path(&f.file, &report.crate_root) == rel
        }) {
            return f.name.clone();
        }
    }
    fallback_violation_symbol(v)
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
            let fp_input = v.member.as_deref().map_or_else(
                || format!("{}\n{}\n{symbol}", v.threshold, uri),
                |m| format!("{}\n{}\n{m}\n{symbol}", v.threshold, uri),
            );
            let text = v
                .member
                .as_deref()
                .map_or_else(|| v.detail.clone(), |m| format!("[{m}] {}", v.detail));
            json!({
                "ruleId": v.threshold,
                "level": "error",
                "message": { "text": text },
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn gate_loosened_violation(line: usize, detail: &str) -> ThresholdViolation {
        ThresholdViolation {
            threshold: "gate_loosened".into(),
            actual: 0.5,
            limit: 0.8,
            detail: detail.to_string(),
            file: Some(PathBuf::from("rustmetrics.toml")),
            line: Some(line),
            member: None,
        }
    }

    #[test]
    fn gate_loosened_fingerprints_distinct_per_key_and_line_shift_stable() {
        let mut r1 = Report::new(PathBuf::from("/repo"));
        r1.threshold_violations.push(gate_loosened_violation(
            5,
            "min_line_coverage: base 0.8 -> current 0.5",
        ));
        r1.threshold_violations.push(gate_loosened_violation(
            12,
            "max_function_lines: base 100 -> current 200",
        ));
        let text1 = SarifReporter.render(&r1);
        let v1: Value = serde_json::from_str(&text1).unwrap();
        let res1 = v1["runs"][0]["results"].as_array().unwrap();
        assert_ne!(
            res1[0]["partialFingerprints"], res1[1]["partialFingerprints"],
            "two loosened gates in rustmetrics.toml must not collide"
        );

        let mut r2 = r1.clone();
        r2.threshold_violations[0].line = Some(50);
        r2.threshold_violations[1].line = Some(75);
        let v2: Value = serde_json::from_str(&SarifReporter.render(&r2)).unwrap();
        assert_eq!(
            res1[0]["partialFingerprints"], v2["runs"][0]["results"][0]["partialFingerprints"],
            "key-based fingerprint must survive line shifts"
        );
        assert_eq!(
            res1[1]["partialFingerprints"], v2["runs"][0]["results"][1]["partialFingerprints"],
            "second key fingerprint must survive line shifts"
        );
    }

    #[test]
    fn non_key_fallback_uses_line_or_detail_hash_without_collisions() {
        let mut r = Report::new(PathBuf::from("/repo"));
        for (line, detail) in [
            (Some(30), "first oversized fn"),
            (Some(80), "second oversized fn"),
            (None, "project finding alpha"),
            (None, "project finding beta"),
        ] {
            r.threshold_violations.push(ThresholdViolation {
                threshold: "max_function_lines".into(),
                actual: 150.0,
                limit: 100.0,
                detail: detail.into(),
                file: Some(PathBuf::from("src/missing.rs")),
                line,
                member: None,
            });
        }
        let v: Value = serde_json::from_str(&SarifReporter.render(&r)).unwrap();
        let res = v["runs"][0]["results"].as_array().unwrap();
        let fps: BTreeSet<&str> = res
            .iter()
            .map(|x| x["partialFingerprints"][FINGERPRINT_KEY].as_str().unwrap())
            .collect();
        assert_eq!(fps.len(), 4, "all 4 fallback violations must be distinct");
        for rule in v["runs"][0]["tool"]["driver"]["rules"].as_array().unwrap() {
            assert!(rule["name"].is_string() && !rule["name"].as_str().unwrap().is_empty());
        }
    }
}
