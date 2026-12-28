use crate::model::Report;
use crate::reporter::Reporter;

pub struct HumanReporter;

fn errors_block(report: &Report) -> Vec<String> {
    if report.errors.is_empty() {
        return Vec::new();
    }
    let mut out = vec![
        String::new(),
        "Errors (incomplete results — provider failures; affected gates unevaluated)".to_string(),
    ];
    for e in &report.errors {
        out.push(format!(
            "  {} [{}] (tool {}): {}",
            e.provider, e.kind, e.tool, e.message
        ));
        out.push(format!("    Remediation: {}", e.remediation));
        let gates = if e.affected_thresholds.is_empty() {
            "none configured".to_string()
        } else {
            e.affected_thresholds.join(", ")
        };
        out.push(format!("    Unevaluated thresholds: {gates}"));
    }
    out
}

impl Reporter for HumanReporter {
    fn render(&self, report: &Report) -> String {
        let mut lines = Vec::new();
        lines.push(format!("Crate: {}", report.crate_root.display()));
        if !report.errors.is_empty() {
            lines.push(format!(
                "PARTIAL RESULTS — {} provider error(s); affected gates unevaluated",
                report.errors.len()
            ));
        }
        lines.push(String::new());

        lines.push("Coverage".to_string());
        match &report.coverage {
            Some(c) => lines.push(format!(
                "  Line coverage: {:.1}% ({} / {} lines)",
                c.line_rate * 100.0,
                c.lines_covered,
                c.lines_total
            )),
            None if crate::partial::provider_failed(report, "coverage") => {
                lines.push("  (unevaluated — coverage provider failed)".to_string());
            }
            None => lines.push("  (skipped)".to_string()),
        }
        lines.push(String::new());

        if let Some(dc) = &report.diff_coverage {
            lines.push(format!(
                "  Diff coverage vs {}: {:.1}% ({} / {} changed lines)",
                dc.base_ref,
                dc.line_rate * 100.0,
                dc.lines_covered,
                dc.lines_changed
            ));
        }
        lines.push(String::new());

        lines.push("Dead code".to_string());
        if report.dead_code.is_empty() {
            lines.push("  None".to_string());
        } else {
            for item in &report.dead_code {
                lines.push(format!(
                    "  {}:{}:{} unused {} `{}`",
                    item.file.display(),
                    item.line,
                    item.column,
                    item.item_kind,
                    item.name
                ));
            }
        }
        lines.push(String::new());

        lines.push("Function size".to_string());
        if report.function_sizes.is_empty() {
            lines.push("  None".to_string());
        } else {
            for func in &report.function_sizes {
                lines.push(format!(
                    "  {}:{}  {}  {} lines  {} statements",
                    func.file.display(),
                    func.line_start,
                    func.name,
                    func.line_count,
                    func.statement_count
                ));
            }
        }

        if !report.unused_deps.is_empty() {
            lines.push(String::new());
            lines.push("Unused dependencies".to_string());
            for dep in &report.unused_deps {
                lines.push(format!(
                    "  {}: {} (package {})",
                    dep.manifest_path.display(),
                    dep.name,
                    dep.package_name
                ));
            }
        }

        if !report.threshold_violations.is_empty() {
            lines.push(String::new());
            lines.push("Threshold violations".to_string());
            for v in &report.threshold_violations {
                lines.push(format!("  {}: {}", v.threshold, v.detail));
            }
        }

        lines.extend(errors_block(report));
        lines.join("\n")
    }
}
