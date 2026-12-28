use crate::model::{Report, ThresholdViolation};
use crate::reporter::Reporter;
use serde_json::{json, Value};
use std::path::Path;

pub struct SarifReporter;

const RULE_IDS: [&str; 10] = [
    "dead_code",
    "max_dead_code_items",
    "max_function_lines",
    "max_function_statements",
    "max_unused_deps",
    "min_branch_coverage",
    "min_diff_coverage",
    "min_function_coverage",
    "min_line_coverage",
    "unused_deps",
];

fn rules() -> Vec<Value> {
    let mut rules: Vec<Value> = RULE_IDS
        .iter()
        .map(|id| {
            json!({
                "id": id,
                "shortDescription": { "text": format!("rustmetrics {id} check") }
            })
        })
        .collect();
    // #42 minimal provider_error rule so `ruleId` references are self-contained.
    // #44 B2a-2 extends rules/locations below (helpUri, fingerprints, etc.).
    rules.push(json!({
        "id": "provider_error",
        "shortDescription": { "text": "rustmetrics provider error (partial run — unevaluated gates)" }
    }));
    rules
}

fn uri(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn file_location(file: &Path, line: usize, column: usize) -> Value {
    json!({
        "physicalLocation": {
            "artifactLocation": { "uri": uri(file) },
            "region": {
                "startLine": line.max(1),
                "startColumn": column.max(1)
            }
        }
    })
}

fn dead_results(report: &Report) -> Vec<Value> {
    report
        .dead_code
        .iter()
        .map(|item| {
            json!({
                "ruleId": "dead_code",
                "level": "warning",
                "message": {
                    "text": format!("unused {} `{}`", item.item_kind, item.name)
                },
                "locations": [file_location(&item.file, item.line, item.column)]
            })
        })
        .collect()
}

fn find_function_location(report: &Report, violation: &ThresholdViolation) -> Option<Value> {
    let matched = report
        .function_sizes
        .iter()
        .find(|f| match violation.threshold.as_str() {
            "max_function_lines" => {
                violation.detail == format!("{} has {} lines", f.name, f.line_count)
            }
            "max_function_statements" => {
                violation.detail == format!("{} has {} statements", f.name, f.statement_count)
            }
            _ => false,
        });
    matched.map(|f| file_location(&f.file, f.line_start, 1))
}

fn violation_results(report: &Report) -> Vec<Value> {
    report
        .threshold_violations
        .iter()
        .map(|v| {
            let mut result = json!({
                "ruleId": v.threshold,
                "level": "error",
                "message": { "text": v.detail }
            });
            if let Some(loc) = find_function_location(report, v) {
                result["locations"] = json!([loc]);
            }
            result
        })
        .collect()
}

fn unused_dep_results(report: &Report) -> Vec<Value> {
    report
        .unused_deps
        .iter()
        .map(|d| {
            json!({
                "ruleId": "unused_deps",
                "level": "warning",
                "message": {
                    "text": format!("unused dependency `{}` in package `{}`", d.name, d.package_name)
                },
                "locations": [file_location(&d.manifest_path, 1, 1)]
            })
        })
        .collect()
}

// #44 B2a-2 extends rules/locations below (partialFingerprints, helpUri, file/line).
fn render_error_results(report: &Report) -> Vec<Value> {
    report
        .errors
        .iter()
        .map(|e| {
            let gates = if e.affected_thresholds.is_empty() {
                "none configured".to_string()
            } else {
                e.affected_thresholds.join(", ")
            };
            json!({
                "ruleId": "provider_error",
                "level": "error",
                "message": {
                    "text": format!(
                        "provider `{}` failed (kind {}, tool {}): {}. Remediation: {}. Unevaluated thresholds: {}",
                        e.provider, e.kind, e.tool, e.message, e.remediation, gates
                    )
                }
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

        let sarif = json!({
            "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
            "version": "2.1.0",
            "runs": [{
                "tool": {
                    "driver": {
                        "name": "rustmetrics",
                        "version": env!("CARGO_PKG_VERSION"),
                        "informationUri": "https://github.com/kevincouton/rustmetrics",
                        "rules": rules()
                    }
                },
                "results": results
            }]
        });
        serde_json::to_string_pretty(&sarif).unwrap_or_else(|_| "{}".to_string())
    }
}
