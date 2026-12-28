use crate::model::{
    format_line_ranges, lowest_coverage_files, Report, DEFAULT_MIN_LINES_FOR_LOWEST,
};
use crate::reporter::{cap_notice, Reporter};

pub struct HtmlReporter;

impl HtmlReporter {
    pub fn render_with_min_lines(&self, report: &Report, min_lines: usize) -> String {
        render_html(report, min_lines, None)
    }

    pub fn render_with_options(
        &self,
        report: &Report,
        min_lines: usize,
        max_rows: Option<usize>,
    ) -> String {
        render_html(report, min_lines, max_rows)
    }
}

fn cap_note_html(shown: usize, total: usize) -> String {
    format!("<p class=\"muted\">{}</p>", esc(&cap_notice(shown, total)))
}

fn lowest_files_html(report: &Report, min_lines: usize, max_rows: Option<usize>) -> String {
    if report.file_coverage.is_empty() {
        return String::new();
    }
    let limit = max_rows.unwrap_or(crate::reporter::markdown::LOWEST_FILES_LIMIT);
    let heading = format!(
        "<h2>Lowest coverage files (bottom {limit} by line coverage, min {min_lines} executable lines)</h2>"
    );
    let total_eligible = report
        .file_coverage
        .iter()
        .filter(|f| f.lines_total >= min_lines as u64)
        .count();
    let lowest = lowest_coverage_files(&report.file_coverage, min_lines as u64, limit);
    if lowest.is_empty() && total_eligible == 0 {
        return format!(
            "{heading}<p class=\"muted\">No files with at least {min_lines} executable lines.</p>"
        );
    }
    let rows: String = lowest
        .iter()
        .map(|fc| {
            let file = esc(&fc.file.display().to_string());
            let rate = format!("{:.1}%", fc.line_rate * 100.0);
            let ranges = if fc.uncovered_lines.is_empty() {
                if fc.lines_covered < fc.lines_total {
                    "ranges unavailable".to_string()
                } else {
                    "—".to_string()
                }
            } else {
                esc(&format_line_ranges(&fc.uncovered_lines))
            };
            format!(
                "<tr><td><code>{file}</code></td><td>{rate}</td><td>{} / {}</td><td>{ranges}</td></tr>",
                fc.lines_covered, fc.lines_total
            )
        })
        .collect();
    let note = if max_rows.is_some() && lowest.len() < total_eligible {
        cap_note_html(lowest.len(), total_eligible)
    } else {
        String::new()
    };
    format!(
        "{heading}<table><thead><tr><th>File</th><th>Line coverage</th><th>Covered lines</th><th>Uncovered lines</th></tr></thead><tbody>{rows}</tbody></table>{note}"
    )
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn card(label: &str, value: &str) -> String {
    format!(
        "<div class=\"card\"><div class=\"label\">{}</div><div class=\"value\">{}</div></div>",
        esc(label),
        esc(value)
    )
}

fn coverage_cards(report: &Report) -> String {
    let mut cards = Vec::new();
    match &report.coverage {
        Some(c) => {
            cards.push(card(
                "Line coverage",
                &format!("{:.1}%", c.line_rate * 100.0),
            ));
            cards.push(card(
                "Lines covered",
                &format!("{} / {}", c.lines_covered, c.lines_total),
            ));
            let branch = c
                .branch_rate
                .map_or_else(|| "n/a".to_string(), |r| format!("{:.1}%", r * 100.0));
            let func = c
                .function_rate
                .map_or_else(|| "n/a".to_string(), |r| format!("{:.1}%", r * 100.0));
            cards.push(card("Branch coverage", &branch));
            cards.push(card("Function coverage", &func));
        }
        None if crate::partial::provider_failed(report, "coverage") => {
            cards.push(card("Coverage", "unevaluated"));
        }
        None => cards.push(card("Coverage", "skipped")),
    }
    if let Some(dc) = &report.diff_coverage {
        cards.push(card(
            &format!("Diff coverage ({})", dc.base_ref),
            &format!("{:.1}%", dc.line_rate * 100.0),
        ));
        cards.push(card(
            "Diff lines covered",
            &format!("{} / {}", dc.lines_covered, dc.lines_changed),
        ));
    }
    let dead_val = if crate::partial::provider_failed(report, "dead_code") {
        "n/a (provider failed)".to_string()
    } else {
        report.dead_code.len().to_string()
    };
    cards.push(card("Dead-code items", &dead_val));
    let deps_val = if crate::partial::provider_failed(report, "unused_deps") {
        "n/a (provider failed)".to_string()
    } else {
        report.unused_deps.len().to_string()
    };
    cards.push(card("Unused dependencies", &deps_val));
    let fn_val = if crate::partial::provider_failed(report, "function_size") {
        "n/a (provider failed)".to_string()
    } else {
        report.function_sizes.len().to_string()
    };
    cards.push(card("Functions", &fn_val));
    cards.join("")
}

fn members_section_html(report: &Report) -> String {
    if report.members.is_empty() {
        return String::new();
    }
    let rows: String = crate::reporter::member_summary_rows(report)
        .into_iter()
        .map(|row| {
            format!(
                "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&row.name),
                esc(&row.line_cov),
                esc(&row.dead_code),
                row.size_fails,
                esc(&row.unused_deps),
                row.status
            )
        })
        .collect();
    format!(
        "<h2>Per-crate gate summary</h2><table><thead><tr><th>Crate</th><th>Line cov (gate)</th><th>Dead code</th><th>Size fails</th><th>Unused deps</th><th>Status</th></tr></thead><tbody>{rows}</tbody></table>"
    )
}

fn violations_block(report: &Report) -> String {
    if report.threshold_violations.is_empty() {
        if !report.errors.is_empty() {
            return "<p class=\"muted\">No measured violations — affected gates were left unevaluated due to provider errors above.</p>"
                .to_string();
        }
        return "<p class=\"muted\">None — all configured thresholds passed.</p>".to_string();
    }
    let rows: Vec<String> = report
        .threshold_violations
        .iter()
        .map(|v| {
            format!(
                "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&v.threshold),
                esc(&v.detail),
                v.actual,
                v.limit
            )
        })
        .collect();
    format!(
        "<table><thead><tr><th>Threshold</th><th>Detail</th><th>Actual</th><th>Limit</th></tr></thead><tbody>{}</tbody></table>",
        rows.join("")
    )
}

fn dead_rows(report: &Report, max_rows: Option<usize>) -> String {
    if report.dead_code.is_empty() {
        if crate::partial::provider_failed(report, "dead_code") {
            return "<tr><td colspan=\"3\">provider failed — unevaluated</td></tr>".to_string();
        }
        return "<tr><td colspan=\"3\">None</td></tr>".to_string();
    }
    let limit = max_rows.unwrap_or(usize::MAX);
    report
        .dead_code
        .iter()
        .take(limit)
        .map(|item| {
            let loc = format!("{}:{}", item.file.display(), item.line);
            format!(
                "<tr><td><code>{}</code></td><td>{}</td><td><code>{}</code></td></tr>",
                esc(&loc),
                esc(&item.item_kind),
                esc(&item.name)
            )
        })
        .collect::<Vec<_>>()
        .join("")
}

fn unused_deps_section(report: &Report, max_rows: Option<usize>) -> String {
    if report.unused_deps.is_empty() {
        return String::new();
    }
    let limit = max_rows.unwrap_or(usize::MAX);
    let total = report.unused_deps.len();
    let shown = total.min(limit);
    let rows: String = report
        .unused_deps
        .iter()
        .take(shown)
        .map(|d| {
            format!(
                "<tr><td><code>{}</code></td><td>{}</td><td><code>{}</code></td></tr>",
                esc(&d.manifest_path.display().to_string()),
                esc(&d.package_name),
                esc(&d.name)
            )
        })
        .collect();
    let note = if max_rows.is_some() && shown < total {
        cap_note_html(shown, total)
    } else {
        String::new()
    };
    format!(
        "<h2>Unused dependencies ({total})</h2><table><thead><tr><th>Manifest</th><th>Package</th><th>Dependency</th></tr></thead><tbody>{rows}</tbody></table>{note}"
    )
}

fn function_rows(report: &Report, max_rows: Option<usize>) -> String {
    if report.function_sizes.is_empty() {
        if crate::partial::provider_failed(report, "function_size") {
            return "<tr><td colspan=\"4\">provider failed — unevaluated</td></tr>".to_string();
        }
        return "<tr><td colspan=\"4\">No functions measured</td></tr>".to_string();
    }
    let limit = max_rows.unwrap_or(usize::MAX);
    let mut funcs: Vec<_> = report.function_sizes.iter().collect();
    funcs.sort_by(|a, b| b.line_count.cmp(&a.line_count).then(a.name.cmp(&b.name)));
    funcs
        .iter()
        .take(limit)
        .map(|f| {
            let loc = format!("{}:{}", f.file.display(), f.line_start);
            format!(
                "<tr><td><code>{}</code></td><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
                esc(&f.name),
                esc(&loc),
                f.line_count,
                f.statement_count
            )
        })
        .collect::<Vec<_>>()
        .join("")
}

fn errors_section(report: &Report) -> String {
    if report.errors.is_empty() {
        return String::new();
    }
    let rows: String = report
        .errors
        .iter()
        .map(|e| {
            let gates = if e.affected_thresholds.is_empty() {
                "none configured".to_string()
            } else {
                e.affected_thresholds.join(", ")
            };
            format!(
                "<tr><td><code>{}</code></td><td><code>{}</code></td><td><code>{}</code></td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>",
                esc(&e.provider),
                esc(&e.kind),
                esc(&e.tool),
                esc(&e.message),
                esc(&e.remediation),
                esc(&gates)
            )
        })
        .collect();
    format!(
        "<h2>Errors — partial results ({n})</h2><p><strong>PARTIAL RESULTS:</strong> provider failures left the listed thresholds unevaluated (never treated as passing).</p><table><thead><tr><th>Provider</th><th>Kind</th><th>Tool</th><th>Message</th><th>Remediation</th><th>Unevaluated thresholds</th></tr></thead><tbody>{rows}</tbody></table>",
        n = report.errors.len()
    )
}

fn status_banner(report: &Report) -> (&'static str, String) {
    let errors = report.errors.len();
    let violations = report.threshold_violations.len();
    if errors > 0 && violations > 0 {
        return (
            "fail",
            format!("FAIL — {violations} threshold violation(s), {errors} provider error(s) (partial results)"),
        );
    }
    if errors > 0 {
        return (
            "fail",
            format!(
                "ERROR — partial results: {errors} provider error(s); affected gates unevaluated"
            ),
        );
    }
    if violations == 0 {
        (
            "pass",
            "PASS — all configured thresholds satisfied".to_string(),
        )
    } else {
        (
            "fail",
            format!("FAIL — {violations} threshold violation(s)"),
        )
    }
}

fn table_cap_note(total: usize, max_rows: Option<usize>) -> String {
    match max_rows {
        Some(n) if total > n => cap_note_html(n, total),
        _ => String::new(),
    }
}

fn render_html(report: &Report, min_lines: usize, max_rows: Option<usize>) -> String {
    let template = include_str!("report_template.html");
    let (status_class, status_text) = status_banner(report);
    let dead_count = if crate::partial::provider_failed(report, "dead_code") {
        "n/a".to_string()
    } else {
        report.dead_code.len().to_string()
    };
    let func_count = if crate::partial::provider_failed(report, "function_size") {
        "n/a".to_string()
    } else {
        report.function_sizes.len().to_string()
    };
    template
        .replace(
            "__CRATE_ROOT__",
            &esc(&report.crate_root.display().to_string()),
        )
        .replace("__STATUS_CLASS__", status_class)
        .replace("__STATUS_TEXT__", &esc(&status_text))
        .replace("__COVERAGE_CARDS__", &coverage_cards(report))
        .replace("__ERRORS_SECTION__", &errors_section(report))
        .replace("__MEMBERS_SECTION__", &members_section_html(report))
        .replace("__VIOLATIONS_BLOCK__", &violations_block(report))
        .replace(
            "__LOWEST_COVERAGE_SECTION__",
            &lowest_files_html(report, min_lines, max_rows),
        )
        .replace("__DEAD_COUNT__", &dead_count)
        .replace("__DEAD_ROWS__", &dead_rows(report, max_rows))
        .replace(
            "__DEAD_CAP_NOTE__",
            &table_cap_note(report.dead_code.len(), max_rows),
        )
        .replace("__FUNC_COUNT__", &func_count)
        .replace("__FUNC_ROWS__", &function_rows(report, max_rows))
        .replace(
            "__FUNC_CAP_NOTE__",
            &table_cap_note(report.function_sizes.len(), max_rows),
        )
        .replace(
            "__UNUSED_DEPS_SECTION__",
            &unused_deps_section(report, max_rows),
        )
}

impl Reporter for HtmlReporter {
    fn render(&self, report: &Report) -> String {
        self.render_with_min_lines(report, DEFAULT_MIN_LINES_FOR_LOWEST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Thresholds;
    use crate::model::MemberReport;
    use std::path::PathBuf;

    #[test]
    fn members_section_escapes_and_single_crate_has_no_placeholder_or_table() {
        let mut report = Report::new(PathBuf::from("."));
        let single = HtmlReporter.render(&report);
        assert!(!single.contains("__MEMBERS_SECTION__"));
        assert!(!single.contains("__ERRORS_SECTION__"));
        assert!(!single.contains("Per-crate gate summary"));

        report.members.push(MemberReport {
            name: "a<b&c".to_string(),
            manifest_dir: "crates/a".to_string(),
            thresholds: Thresholds::default(),
            coverage: None,
            dead_code: Vec::new(),
            function_sizes: Vec::new(),
            unused_deps: Vec::new(),
            diff_coverage: None,
            violations: Vec::new(),
            passed: true,
        });
        let html = HtmlReporter.render(&report);
        assert!(html.contains("<h2>Per-crate gate summary</h2>"), "{html}");
        assert!(html.contains("a&lt;b&amp;c"), "{html}");
        assert!(!html.contains("a<b&c"), "{html}");
        assert!(!html.contains("__MEMBERS_SECTION__"));
        assert!(!html.contains("__ERRORS_SECTION__"));
    }
}
