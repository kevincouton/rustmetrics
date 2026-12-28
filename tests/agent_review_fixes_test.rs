use rustmetrics::model::{
    CoverageSummary, DeadCodeItem, DiffCoverage, FileCoverage, FunctionMetric, ProviderErrorInfo,
    Report, ThresholdViolation,
};
use rustmetrics::reporter::agent::{AgentOptions, AgentReporter};
use rustmetrics::reporter::Reporter;
use std::path::PathBuf;

fn violation(
    threshold: &str,
    actual: f64,
    limit: f64,
    file: Option<&str>,
    line: Option<usize>,
) -> ThresholdViolation {
    ThresholdViolation {
        threshold: threshold.to_string(),
        actual,
        limit,
        detail: format!("{threshold} detail {actual}/{limit}"),
        file: file.map(PathBuf::from),
        line,
        member: None,
    }
}

fn functions_report(n: usize) -> Report {
    let mut report = Report::new(PathBuf::from("."));
    for i in 0..n {
        let lines = 200 - i;
        let path = format!("src/mod{i:02}.rs");
        report.function_sizes.push(FunctionMetric {
            file: PathBuf::from(&path),
            name: format!("long_fn_{i:02}"),
            line_start: 10 + i,
            line_end: 10 + i + lines,
            line_count: lines,
            statement_count: 50,
        });
        report.threshold_violations.push(violation(
            "max_function_lines",
            lines as f64,
            100.0,
            Some(&path),
            Some(10 + i),
        ));
    }
    report
}

/// Extracts the lines of group `tag` from the Violations section only (between its
/// `N. [tag]` numbered header and the next top-level numbered entry or next section).
fn group_block<'a>(lines: &'a [&'a str], tag: &str) -> Vec<&'a str> {
    let start = lines
        .iter()
        .position(|l| l.contains(&format!(". [{tag}]")))
        .unwrap_or_else(|| panic!("group {tag} header missing in {lines:?}"));
    let mut out = vec![lines[start]];
    for l in &lines[start + 1..] {
        let is_next_group = l.starts_with(|c: char| c.is_ascii_digit())
            && l.split_once(". ")
                .is_some_and(|(n, _)| n.parse::<usize>().is_ok())
            && l.contains("] ");
        let is_section = l.starts_with("## ");
        if is_next_group || is_section {
            break;
        }
        out.push(l);
    }
    out
}

fn violations_section(out: &str) -> Vec<&str> {
    let all: Vec<&str> = out.lines().collect();
    let start = all
        .iter()
        .position(|l| l.starts_with("## Violations to fix"))
        .unwrap();
    let end = all[start + 1..]
        .iter()
        .position(|l| l.starts_with("## "))
        .map_or(all.len(), |off| start + 1 + off);
    all[start + 1..end].to_vec()
}

fn numbered_lines(lines: &[&str]) -> Vec<String> {
    lines
        .iter()
        .filter(|l| {
            l.split_once(". ")
                .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        })
        .map(|s| (*s).to_string())
        .collect()
}

#[test]
fn important2_twelve_functions_max_findings_five_single_numbered_group_no_duplicates() {
    let report = functions_report(12);
    let opts = AgentOptions {
        max_findings: 5,
        max_findings_explicit: true,
        max_function_lines: Some(100),
        ..AgentOptions::default()
    };
    let out = AgentReporter::new(opts).render(&report);
    assert!(
        out.contains("## Violations to fix (1 group;"),
        "singular group header: {out}"
    );
    assert!(!out.contains("1 groups"));

    let sec = violations_section(&out);
    let numbered = numbered_lines(&sec);
    assert_eq!(numbered.len(), 1, "only ONE numbered group entry: {out}");
    assert!(numbered[0].starts_with("1. [function_size]"));
    assert!(numbered[0].contains("12 functions exceed configured size limits"));
    assert!(numbered[0].contains("max_lines=100"));

    let bullets: Vec<&&str> = sec
        .iter()
        .filter(|l| l.starts_with("   - ") && l.contains(" -> "))
        .collect();
    assert_eq!(bullets.len(), 5, "max_findings=5 caps sub-bullets: {out}");
    assert!(out.contains(
        "... and 7 more functions omitted (increase --max-findings or set --top-functions)"
    ));

    // Shown functions appear exactly once; omitted functions appear zero times.
    for i in 0..12 {
        let name = format!("long_fn_{i:02}");
        let expected = if i < 5 { 1 } else { 0 };
        assert_eq!(
            out.matches(&name).count(),
            expected,
            "{name} unexpected count in:\n{out}"
        );
    }
    assert_eq!(out.matches("   Fix:").count(), 1);
}

#[test]
fn important2_group_numbers_match_header_for_multiple_groups() {
    let mut report = functions_report(3);
    report.dead_code.push(DeadCodeItem {
        file: PathBuf::from("src/util.rs"),
        name: "stale".to_string(),
        item_kind: "fn".to_string(),
        line: 4,
        column: 1,
    });
    report
        .threshold_violations
        .push(violation("max_dead_code_items", 1.0, 0.0, None, None));
    let opts = AgentOptions {
        max_dead_code_items: Some(0),
        max_function_lines: Some(100),
        ..AgentOptions::default()
    };
    let out = AgentReporter::new(opts).render(&report);
    assert!(out.contains("## Violations to fix (2 groups;"), "{out}");
    let sec = violations_section(&out);
    let numbered = numbered_lines(&sec);
    assert_eq!(numbered.len(), 2);
    assert!(numbered[0].starts_with("1. [dead_code]"), "{numbered:?}");
    assert!(
        numbered[1].starts_with("2. [function_size]"),
        "{numbered:?}"
    );
}

#[test]
fn minor4_top_functions_governs_function_cap_and_hints_name_binding_cap() {
    let report = functions_report(40);
    let top30 = AgentOptions {
        top_functions: Some(30),
        max_findings: 25,
        max_function_lines: Some(100),
        ..AgentOptions::default()
    };
    let out = AgentReporter::new(top30).render(&report);
    let count = out
        .lines()
        .filter(|l| l.starts_with("   - ") && l.contains(" -> "))
        .count();
    assert_eq!(count, 30, "explicit top_functions=30 not clamped to 25");
    assert!(out.contains("... and 10 more functions omitted (increase --top-functions)"));
    assert!(!out.contains("more functions omitted (increase --max-findings"));

    let top_zero = AgentOptions {
        top_functions: Some(0),
        max_findings: 5,
        max_function_lines: Some(100),
        ..AgentOptions::default()
    };
    let out_zero = AgentReporter::new(top_zero).render(&report);
    assert!(!out_zero.contains(" -> "));
    assert!(
        out_zero.contains("   Fix: extract 2-3 cohesive helpers"),
        "cap=0 must still emit group Fix line: {out_zero}"
    );
}

#[test]
fn minor4_file_cap_default_15_unless_max_findings_explicitly_set() {
    let mut report = Report::new(PathBuf::from("."));
    for i in 0..20 {
        report.file_coverage.push(FileCoverage {
            file: PathBuf::from(format!("src/f{i:02}.rs")),
            lines_covered: 10,
            lines_total: 20,
            line_rate: 0.5,
            uncovered_lines: vec![11],
        });
    }
    report
        .threshold_violations
        .push(violation("min_line_coverage", 0.5, 0.8, None, None));

    // Not explicitly passed: top_offending_files (15) caps even if max_findings is 30.
    let default_cap = AgentOptions {
        max_findings: 30,
        max_findings_explicit: false,
        ..AgentOptions::default()
    };
    let out = AgentReporter::new(default_cap).render(&report);
    assert!(out.contains("src/f14.rs"), "{out}");
    assert!(!out.contains("src/f15.rs"), "{out}");
    assert!(out.contains(
        "... and 5 more files omitted (capped at 15 files; pass --max-findings N to show more)"
    ));
    assert!(!out.contains("more files omitted (increase --max-findings)"));

    let explicit = AgentOptions {
        max_findings: 30,
        max_findings_explicit: true,
        ..AgentOptions::default()
    };
    let out_explicit = AgentReporter::new(explicit).render(&report);
    assert!(out_explicit.contains("src/f19.rs"));
    assert!(!out_explicit.contains("more files omitted"));
}

#[test]
fn minor5_diff_coverage_always_has_fix_and_never_whole_crate_ranges_as_diff() {
    let mut report = Report::new(PathBuf::from("."));
    report.file_coverage = vec![FileCoverage {
        file: PathBuf::from("src/lib.rs"),
        lines_covered: 90,
        lines_total: 100,
        line_rate: 0.90,
        uncovered_lines: vec![84, 91],
    }];
    report.diff_coverage = Some(DiffCoverage {
        base_ref: "origin/main".to_string(),
        lines_changed: 10,
        lines_covered: 4,
        line_rate: 0.4,
    });
    let diff_fix = "   Fix: cover the uncovered changed lines in the diff with tests; NEVER lower min_diff_coverage.";

    // 1. Both coverage and diff fail.
    report.threshold_violations = vec![
        violation("min_line_coverage", 0.5, 0.8, None, None),
        violation("min_diff_coverage", 0.4, 0.8, None, None),
    ];
    let both = AgentReporter::new(AgentOptions::default()).render(&report);
    let all: Vec<&str> = both.lines().collect();
    let diff_block = group_block(&all, "diff_coverage");
    assert_eq!(
        diff_block.iter().filter(|l| **l == diff_fix).count(),
        1,
        "diff Fix once when both fail: {both}"
    );
    assert!(
        !diff_block.iter().any(|l| l.contains("84, 91")),
        "no whole-crate ranges under diff_coverage group: {diff_block:?}"
    );
    assert!(
        !both.contains("## Top uncovered files"),
        "no duplicate files block"
    );
    assert_eq!(
        both.matches("84, 91").count(),
        1,
        "whole-crate ranges once in coverage group"
    );

    // 2. Diff-only failing (coverage passes or not violated) with file_coverage present.
    report.threshold_violations = vec![violation("min_diff_coverage", 0.4, 0.8, None, None)];
    let diff_only = AgentReporter::new(AgentOptions::default()).render(&report);
    let all2: Vec<&str> = diff_only.lines().collect();
    let diff_block2 = group_block(&all2, "diff_coverage");
    assert_eq!(
        diff_block2.iter().filter(|l| **l == diff_fix).count(),
        1,
        "diff Fix present when diff-only failing: {diff_only}"
    );
    assert!(!diff_block2.iter().any(|l| l.contains("84, 91")));
    // Standalone whole-crate section may appear once under its own clear heading.
    assert!(diff_only.contains("## Top uncovered files"));
    assert_eq!(diff_only.matches("84, 91").count(), 1);

    // 3. Diff-only failing with empty file_coverage (used to drop Fix entirely).
    report.file_coverage.clear();
    let diff_empty_files = AgentReporter::new(AgentOptions::default()).render(&report);
    assert!(diff_empty_files.contains(diff_fix), "{diff_empty_files}");
}

#[test]
fn minor9_title_handles_tool_errors_with_and_without_violations() {
    let mut report = functions_report(1);
    let errs = vec![ProviderErrorInfo {
        provider: "coverage".to_string(),
        kind: "tool_not_found".to_string(),
        tool: "cargo-llvm-cov".to_string(),
        message: "missing llvm-cov".to_string(),
        remediation: "install cargo-llvm-cov".to_string(),
        affected_thresholds: vec!["min_line_coverage".to_string()],
    }];
    report.errors = errs.clone();
    let both = AgentReporter::new(AgentOptions::default()).render(&report);
    assert!(
        both.contains("tool/provider errors AND threshold violations"),
        "{both}"
    );
    assert!(!both.contains("exit 1 = threshold violations only"));

    report.threshold_violations.clear();
    report.errors = errs;
    let errors_only = AgentReporter::new(AgentOptions::default()).render(&report);
    assert!(
        errors_only.starts_with("# RUSTMETRICS RESULT: FAIL (tool/provider errors"),
        "{errors_only}"
    );
    assert!(!errors_only.contains("exit 1 = threshold violations only"));
    assert!(errors_only.contains("## ENVIRONMENT / TOOL ERRORS"));

    // Clean PASS unchanged when no errors and no violations.
    let clean = Report::new(PathBuf::from("."));
    assert!(AgentReporter::new(AgentOptions::default())
        .render(&clean)
        .starts_with("# RUSTMETRICS RESULT: PASS"));
}

#[test]
fn minor3_reverify_does_not_duplicate_diff_base_and_shell_quotes_base_ref() {
    let mut report = Report::new(PathBuf::from("."));
    report.diff_coverage = Some(DiffCoverage {
        base_ref: "origin/other".to_string(),
        lines_changed: 1,
        lines_covered: 0,
        line_rate: 0.0,
    });
    let opts = AgentOptions {
        auto_rerun_command: "rustmetrics subcrate --format agent --diff-base origin/main"
            .to_string(),
        ..AgentOptions::default()
    };
    let out = AgentReporter::new(opts).render(&report);
    assert!(out.contains("2. Run: rustmetrics subcrate --format agent --diff-base origin/main\n"));
    assert_eq!(
        out.matches("--diff-base").count(),
        1,
        "no duplicate diff-base: {out}"
    );

    // Without --diff-base in auto command, fallback appends shell-quoted dc.base_ref.
    let opts2 = AgentOptions {
        auto_rerun_command: "rustmetrics 'my crate' --format agent".to_string(),
        ..AgentOptions::default()
    };
    report.diff_coverage = Some(DiffCoverage {
        base_ref: "feature/a b'c".to_string(),
        lines_changed: 1,
        lines_covered: 0,
        line_rate: 0.0,
    });
    let out2 = AgentReporter::new(opts2).render(&report);
    assert!(
        out2.contains(
            "2. Run: rustmetrics 'my crate' --format agent --diff-base 'feature/a b'\\''c'"
        ),
        "{out2}"
    );
}

#[test]
fn minor1_snippets_seed_from_coverage_and_reject_outside_crate_raw_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("crate");
    std::fs::create_dir_all(root.join("src")).unwrap();
    let body = (1..=30)
        .map(|i| {
            format!(
                "// line {i} {}",
                if i == 12 {
                    "UNCOVERED_MARKER_LINE_12"
                } else {
                    "ok"
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(root.join("src/lib.rs"), format!("{body}\n")).unwrap();
    // A decoy file that display_path() would wrongly map /outside/src/lib.rs onto!
    std::fs::write(
        root.join("src/decoy.rs"),
        "DECOY_CARGO_LINE_1\nDECOY_LINE_2\nDECOY_LINE_3\nDECOY_LINE_4\n",
    )
    .unwrap();
    // Also write an outside file named src/decoy.rs outside root to test confinement.
    let outside_dir = dir.path().join("outside");
    std::fs::create_dir_all(outside_dir.join("src")).unwrap();
    std::fs::write(
        outside_dir.join("src/decoy.rs"),
        "OUTSIDE_DECOY_SECRET_1\nOUTSIDE_DECOY_SECRET_2\nOUTSIDE_DECOY_SECRET_3\nOUTSIDE_DECOY_SECRET_4\n",
    )
    .unwrap();

    let mut report = Report::new(root.clone());
    report.coverage = Some(CoverageSummary {
        line_rate: 0.5,
        branch_rate: None,
        function_rate: None,
        lines_covered: 1,
        lines_total: 2,
    });
    report
        .threshold_violations
        .push(violation("min_line_coverage", 0.5, 0.99, None, None));
    // Pure coverage finding: no dead_code, no function violations.
    report.file_coverage = vec![
        FileCoverage {
            file: PathBuf::from("src/lib.rs"),
            lines_covered: 29,
            lines_total: 30,
            line_rate: 29.0 / 30.0,
            uncovered_lines: vec![12],
        },
        FileCoverage {
            // Outside-crate path containing "/src/" — display_path would map it to src/decoy.rs,
            // and crate_root.join(absolute) in std::path replaces with absolute -> rejected.
            file: outside_dir.join("src/decoy.rs"),
            lines_covered: 0,
            lines_total: 10,
            line_rate: 0.0,
            uncovered_lines: vec![2],
        },
    ];
    let opts = AgentOptions {
        include_snippets: true,
        ..AgentOptions::default()
    };
    let out = AgentReporter::new(opts).render(&report);
    assert!(out.contains("## Snippets"), "{out}");
    assert!(
        out.contains("UNCOVERED_MARKER_LINE_12"),
        "coverage snippet rendered: {out}"
    );
    assert!(out.contains("### src/lib.rs:12"), "{out}");
    assert!(
        !out.contains("OUTSIDE_DECOY_SECRET"),
        "outside-crate absolute path never read: {out}"
    );
}

fn provider_err(provider: &str, affected: &[&str]) -> ProviderErrorInfo {
    ProviderErrorInfo {
        provider: provider.to_string(),
        kind: "execution_failed".to_string(),
        tool: provider.to_string(),
        message: format!("{provider} stub failed"),
        remediation: "install or fix tool".to_string(),
        affected_thresholds: affected.iter().map(|s| s.to_string()).collect(),
    }
}

fn summary_line<'a>(out: &'a str, prefix: &str) -> &'a str {
    out.lines()
        .find(|l| l.starts_with(prefix))
        .unwrap_or_else(|| panic!("missing summary line {prefix} in:\n{out}"))
}

#[test]
fn i1_failed_dead_and_unused_gates_never_claim_pass_in_agent_summary() {
    let mut report = Report::new(PathBuf::from("."));
    report.coverage = Some(CoverageSummary {
        line_rate: 0.70,
        branch_rate: None,
        function_rate: Some(0.9),
        lines_covered: 70,
        lines_total: 100,
    });
    report.errors = vec![
        provider_err("dead_code", &["max_dead_code_items"]),
        provider_err("unused_deps", &["max_unused_deps"]),
    ];
    let opts = AgentOptions {
        min_line_coverage: Some(0.5),
        max_dead_code_items: Some(0),
        max_unused_deps: Some(0),
        ..AgentOptions::default()
    };
    let out = AgentReporter::new(opts.clone())
        .with_decided_exit_code(3)
        .render(&report);
    assert!(
        out.starts_with("# RUSTMETRICS RESULT: FAIL (exit 3"),
        "{out}"
    );
    let dead = summary_line(&out, "Dead code:");
    let deps = summary_line(&out, "Unused Cargo deps:");
    assert_eq!(
        dead,
        "Dead code: unevaluated (provider failed; threshold max_dead_code_items not evaluated)"
    );
    assert_eq!(
        deps,
        "Unused Cargo deps: unevaluated (provider failed; threshold max_unused_deps not evaluated)"
    );
    for line in [dead, deps] {
        assert!(!line.contains("PASS") && !line.contains("FAIL"));
    }
    assert!(summary_line(&out, "Line coverage:").contains("70.0%"));
    assert!(!out.contains("All configured thresholds passed."));
    assert!(out.contains("No measured threshold violations (some gates unevaluated"));

    // Fail-open exit 0 may change the header only; gates remain unevaluated in body.
    let fail_open = AgentReporter::new(opts)
        .with_decided_exit_code(0)
        .render(&report);
    assert!(fail_open.contains("Unevaluated") || fail_open.contains("unevaluated"));
    assert_eq!(summary_line(&fail_open, "Dead code:"), dead);
    assert!(!fail_open.contains("All configured thresholds passed."));
}

#[test]
fn i1_failed_coverage_function_size_and_diff_lines_report_unevaluated() {
    let mut report = Report::new(PathBuf::from("."));
    report.errors = vec![provider_err(
        "coverage",
        &["min_line_coverage", "min_branch_coverage"],
    )];
    let opts = AgentOptions {
        min_line_coverage: Some(0.8),
        max_function_lines: Some(100),
        ..AgentOptions::default()
    };
    let cov_failed = AgentReporter::new(opts.clone()).render(&report);
    let line_cov = summary_line(&cov_failed, "Line coverage:");
    assert_eq!(
        line_cov,
        "Line coverage: unevaluated (coverage provider failed)"
    );
    assert!(!line_cov.contains("coverage skipped or unmeasured"));
    assert!(!cov_failed.contains("All configured thresholds passed."));

    // Explicit opt-out (no provider errors) keeps the original skip label.
    let skipped = AgentReporter::new(opts.clone()).render(&Report::new(PathBuf::from(".")));
    assert!(summary_line(&skipped, "Line coverage:").contains("coverage skipped or unmeasured"));

    // Function-size failure must not print `0 functions over limits`.
    let mut fs_report = Report::new(PathBuf::from("."));
    fs_report.errors = vec![provider_err("function_size", &["max_function_lines"])];
    let fs_out = AgentReporter::new(opts).render(&fs_report);
    assert_eq!(
        summary_line(&fs_out, "Function size:"),
        "Function size: unevaluated (provider failed)"
    );

    // Diff-only failure while whole-crate coverage succeeded keeps measured line coverage.
    let mut diff_report = Report::new(PathBuf::from("."));
    diff_report.coverage = Some(CoverageSummary {
        line_rate: 0.95,
        branch_rate: None,
        function_rate: None,
        lines_covered: 95,
        lines_total: 100,
    });
    diff_report.errors = vec![provider_err("coverage", &["min_diff_coverage"])];
    let diff_opts = AgentOptions {
        min_diff_coverage: Some(0.8),
        ..AgentOptions::default()
    };
    let diff_out = AgentReporter::new(diff_opts).render(&diff_report);
    assert!(summary_line(&diff_out, "Line coverage:").contains("95.0%"));
    let diff_line = summary_line(&diff_out, "Diff line coverage:");
    assert!(diff_line.contains("unevaluated"), "{diff_line}");
    assert!(!diff_line.contains("PASS") && !diff_line.contains("FAIL"));

    // Unconfigured threshold missing from affected_thresholds still must not PASS on failed provider.
    let mut unconfigured = Report::new(PathBuf::from("."));
    unconfigured.errors = vec![provider_err("dead_code", &[])];
    let dc_opts = AgentOptions {
        max_dead_code_items: Some(0),
        ..AgentOptions::default()
    };
    let unconfigured_out = AgentReporter::new(dc_opts).render(&unconfigured);
    assert!(summary_line(&unconfigured_out, "Dead code:").contains("unevaluated"));
}
