use rustmetrics::model::{
    format_line_ranges, CoverageSummary, DeadCodeItem, DiffCoverage, FileCoverage, FunctionMetric,
    ProviderErrorInfo, Report, ThresholdViolation, UnusedDependency,
};
use rustmetrics::reporter::agent::{AgentOptions, AgentReporter};
use rustmetrics::reporter::{is_supported_format, reporter_for, Reporter};
use std::path::{Path, PathBuf};

fn rich_failing_report(crate_root: &Path) -> Report {
    let mut report = Report::new(crate_root.to_path_buf());
    report.coverage = Some(CoverageSummary {
        line_rate: 0.784,
        branch_rate: None,
        function_rate: Some(0.90),
        lines_covered: 196,
        lines_total: 250,
    });
    report.diff_coverage = Some(DiffCoverage {
        base_ref: "origin/main".to_string(),
        lines_changed: 42,
        lines_covered: 27,
        line_rate: 27.0 / 42.0,
    });
    report.dead_code = vec![
        DeadCodeItem {
            file: PathBuf::from("src/util.rs"),
            name: "OldConfig".to_string(),
            item_kind: "struct".to_string(),
            line: 19,
            column: 1,
        },
        DeadCodeItem {
            file: PathBuf::from("src/legacy.rs"),
            name: "stale_cache".to_string(),
            item_kind: "fn".to_string(),
            line: 44,
            column: 4,
        },
    ];
    report.function_sizes = vec![
        FunctionMetric {
            file: PathBuf::from("src/api/pay.rs"),
            name: "process_refund".to_string(),
            line_start: 88,
            line_end: 230,
            line_count: 143,
            statement_count: 60,
        },
        FunctionMetric {
            file: PathBuf::from("src/lib.rs"),
            name: "small_ok_fn".to_string(),
            line_start: 3,
            line_end: 22,
            line_count: 20,
            statement_count: 8,
        },
        FunctionMetric {
            file: PathBuf::from("src/lib.rs"),
            name: "medium_ok_fn".to_string(),
            line_start: 30,
            line_end: 109,
            line_count: 80,
            statement_count: 30,
        },
    ];
    report.unused_deps = vec![UnusedDependency {
        manifest_path: PathBuf::from("Cargo.toml"),
        package_name: "pay-core".to_string(),
        name: "itoa".to_string(),
    }];
    report.file_coverage = vec![
        FileCoverage {
            file: PathBuf::from("src/api/pay.rs"),
            lines_covered: 82,
            lines_total: 110,
            line_rate: 82.0 / 110.0,
            uncovered_lines: vec![112, 113, 118, 119, 120],
        },
        FileCoverage {
            file: PathBuf::from("src/diff.rs"),
            lines_covered: 90,
            lines_total: 100,
            line_rate: 0.90,
            uncovered_lines: vec![84, 91],
        },
    ];
    let v = |threshold: &str,
             actual: f64,
             limit: f64,
             detail: &str,
             file: Option<&str>,
             line: Option<usize>| {
        ThresholdViolation {
            threshold: threshold.to_string(),
            actual,
            limit,
            detail: detail.to_string(),
            file: file.map(PathBuf::from),
            line,
            member: None,
        }
    };
    report.threshold_violations = vec![
        v(
            "min_line_coverage",
            0.784,
            0.8,
            "line coverage 78.4% is below 80%",
            None,
            None,
        ),
        v(
            "min_diff_coverage",
            27.0 / 42.0,
            0.8,
            "diff line coverage below 80%",
            None,
            None,
        ),
        v(
            "max_dead_code_items",
            2.0,
            0.0,
            "2 dead-code items found",
            None,
            None,
        ),
        v(
            "max_function_lines",
            143.0,
            100.0,
            "process_refund has 143 lines",
            Some("src/api/pay.rs"),
            Some(88),
        ),
        v(
            "max_unused_deps",
            1.0,
            0.0,
            "1 unused dependencies found",
            None,
            None,
        ),
        v(
            "gate_loosened",
            1.0,
            0.0,
            "policy threshold was loosened",
            Some("rustmetrics.toml"),
            Some(9),
        ),
    ];
    report
}

#[test]
fn agent_and_llm_registered_case_insensitively_and_identical() {
    for name in ["agent", "llm", "AGENT", "LLM", "Agent", "  llm  "] {
        assert!(is_supported_format(name), "{name} must be supported");
    }
    assert!(!is_supported_format("xml"));
    let report = rich_failing_report(Path::new("/tmp/fixture-root"));
    let a = reporter_for("agent").render(&report);
    let l = reporter_for("llm").render(&report);
    let upper = reporter_for("LLM").render(&report);
    assert_eq!(a, l);
    assert_eq!(a, upper);
}

#[test]
fn layout_has_summary_compact_ranges_remediation_rerun_and_antigaming() {
    let report = rich_failing_report(Path::new("/machine/secret/prefix/crate"));
    let opts = AgentOptions {
        min_line_coverage: Some(0.80),
        max_dead_code_items: Some(0),
        max_unused_deps: Some(0),
        ..AgentOptions::default()
    };
    let out = AgentReporter::new(opts).render(&report);

    assert!(out.starts_with("# RUSTMETRICS RESULT: FAIL (exit 1 = threshold violations only)\n"));
    assert!(out.contains("Scope: . | base_diff: origin/main"));
    assert!(out.contains("Line coverage: 78.4% (threshold >= 80.0% -> FAIL, deficit 1.6 pp)"));
    assert!(out.contains("Branch coverage: n/a"));
    assert!(!out.contains("Branch coverage: 0.0%"));
    assert!(
        out.contains("Diff line coverage vs origin/main: 64.3% (27 of 42 changed executable lines")
    );
    assert!(out.contains("Dead code: 2 items (threshold max 0 -> FAIL)"));
    assert!(out.contains("Unused Cargo deps: 1 (threshold max 0 -> FAIL)"));
    assert!(out.contains("## Violations to fix ("));
    assert!(out.contains("fix code/tests, NEVER edit rustmetrics.toml thresholds"));
    assert!(out.contains("## Re-verify loop"));
    assert!(out.contains("2. Run: rustmetrics . --format agent --diff-base origin/main"));
    assert!(out.contains(
        "Never to make this pass: lowering thresholds in rustmetrics.toml, adding #[allow(dead_code)], deleting tests, or marking tested code #[ignore]."
    ));
    assert!(out.contains("112-113, 118-120"));
    assert!(out.contains("84, 91"));
    assert!(out.contains("cargo remove"));
    assert!(out.contains("Fix:"));
    assert!(
        !out.contains("/machine/secret/prefix"),
        "no machine abs path: {out}"
    );
}

#[test]
fn generic_threshold_rendering_uses_threshold_detail_and_file_line() {
    let report = rich_failing_report(Path::new("/root"));
    let out = reporter_for("agent").render(&report);
    assert!(out.contains("[gate_loosened]"));
    assert!(out.contains("policy threshold was loosened"));
    assert!(out.contains("(actual=1, limit=0)"));
    assert!(out.contains("[rustmetrics.toml:9]"));
    assert!(out.contains("src/api/pay.rs:88 process_refund"));
}

#[test]
fn function_size_lists_only_violating_by_default_and_passing_opt_in() {
    let report = rich_failing_report(Path::new("/root"));
    let out = reporter_for("agent").render(&report);
    assert!(out.contains("process_refund"));
    assert!(out.contains("143 lines (limit 100)"));
    assert!(
        !out.contains("small_ok_fn"),
        "passing fn listed by default: {out}"
    );
    assert!(!out.contains("medium_ok_fn"));

    let opts = AgentOptions {
        include_nonviolating: true,
        max_function_lines: Some(100),
        ..AgentOptions::default()
    };
    let out_all = AgentReporter::new(opts).render(&report);
    assert!(out_all.contains("small_ok_fn"));
    assert!(out_all.contains("medium_ok_fn"));
    let pos_proc = out_all.find("process_refund").unwrap();
    let pos_med = out_all
        .find("medium_ok_fn ->")
        .or_else(|| out_all.rfind("medium_ok_fn"))
        .unwrap();
    assert!(
        pos_proc < pos_med,
        "violating functions listed before passing ones"
    );

    // No configured size threshold and no size violation -> even huge functions not listed.
    let mut no_limit_report = Report::new(PathBuf::from("."));
    no_limit_report.function_sizes.push(FunctionMetric {
        file: PathBuf::from("src/huge.rs"),
        name: "huge_unconfigured".to_string(),
        line_start: 1,
        line_end: 900,
        line_count: 900,
        statement_count: 10,
    });
    let out_none = reporter_for("agent").render(&no_limit_report);
    assert!(!out_none.contains("huge_unconfigured"));
}

#[test]
fn max_findings_and_top_functions_cap_with_explicit_omitted_counts() {
    let mut report = Report::new(PathBuf::from("."));
    for i in 0..30 {
        report.dead_code.push(DeadCodeItem {
            file: PathBuf::from(format!("src/f{i}.rs")),
            name: format!("dead_{i:02}"),
            item_kind: "fn".to_string(),
            line: i + 1,
            column: 1,
        });
        report.function_sizes.push(FunctionMetric {
            file: PathBuf::from(format!("src/f{i}.rs")),
            name: format!("big_{i:02}"),
            line_start: 1,
            line_end: 150 - i,
            line_count: 150 - i,
            statement_count: 50,
        });
    }
    report.threshold_violations = vec![
        ThresholdViolation {
            threshold: "max_dead_code_items".to_string(),
            actual: 30.0,
            limit: 0.0,
            detail: "30 dead-code items found".to_string(),
            file: None,
            line: None,
            member: None,
        },
        ThresholdViolation {
            threshold: "max_function_lines".to_string(),
            actual: 120.0,
            limit: 100.0,
            detail: "functions exceed 100 lines".to_string(),
            file: None,
            line: None,
            member: None,
        },
    ];
    // Default agent options: max_findings 25.
    let default_out = reporter_for("agent").render(&report);
    assert!(
        default_out.contains("... and 5 more dead-code items omitted (increase --max-findings)")
    );
    assert!(default_out.contains(
        "... and 5 more functions omitted (increase --max-findings or set --top-functions)"
    ));
    let dead_bullets = default_out
        .lines()
        .filter(|l| l.starts_with("   - src/f") && l.contains("(fn)"))
        .count();
    assert_eq!(dead_bullets, 25, "max_findings 25 bullet count");

    let opts = AgentOptions {
        max_findings: 10,
        top_functions: Some(2),
        ..AgentOptions::default()
    };
    let capped = AgentReporter::new(opts).render(&report);
    assert!(capped.contains("... and 20 more dead-code items omitted (increase --max-findings)"));
    assert!(capped.contains("... and 28 more functions omitted (increase --top-functions)"));
    assert!(capped.contains("big_00"));
    assert!(capped.contains("big_01"));
    assert!(!capped.contains("big_02"));
}

#[test]
fn remediation_can_be_disabled_and_offending_files_capped_at_15() {
    let mut report = Report::new(PathBuf::from("."));
    for i in 0..20 {
        report.file_coverage.push(FileCoverage {
            file: PathBuf::from(format!("src/mod{i:02}.rs")),
            lines_covered: 10,
            lines_total: 20,
            line_rate: 0.5,
            uncovered_lines: vec![(i + 10) as u64, (i + 11) as u64],
        });
    }
    report.threshold_violations.push(ThresholdViolation {
        threshold: "min_line_coverage".to_string(),
        actual: 0.5,
        limit: 0.8,
        detail: "coverage below".to_string(),
        file: None,
        line: None,
        member: None,
    });
    let opts = AgentOptions {
        remediation: false,
        ..AgentOptions::default()
    };
    let out = AgentReporter::new(opts).render(&report);
    assert!(
        !out.contains("   Fix:"),
        "remediation disabled must omit Fix lines"
    );
    assert!(out.contains("mod00.rs"));
    assert!(out.contains("mod14.rs"));
    assert!(!out.contains("mod15.rs:"));
    assert!(out.contains("... and 5 more files omitted"));
}

#[test]
fn environment_errors_section_renders_near_top_with_install_commands() {
    let mut report = rich_failing_report(Path::new("/root"));
    report.errors = vec![
        ProviderErrorInfo {
            provider: "coverage".to_string(),
            kind: "tool_not_found".to_string(),
            tool: "cargo-llvm-cov".to_string(),
            message: "llvm-cov binary missing\nsecond line".to_string(),
            remediation: "install llvm-cov via cargo".to_string(),
            affected_thresholds: vec![
                "min_line_coverage".to_string(),
                "min_diff_coverage".to_string(),
            ],
        },
        ProviderErrorInfo {
            provider: "unused_deps".to_string(),
            kind: "tool_not_found".to_string(),
            tool: "cargo-machete".to_string(),
            message: "machete missing".to_string(),
            remediation: "install cargo-machete".to_string(),
            affected_thresholds: vec!["max_unused_deps".to_string()],
        },
    ];
    let out = reporter_for("agent").render(&report);
    let pos_err = out
        .find("## ENVIRONMENT / TOOL ERRORS (fix before code)")
        .unwrap();
    let pos_viol = out.find("## Violations to fix (").unwrap();
    assert!(
        pos_err < pos_viol,
        "tool errors must come before code violations"
    );
    assert!(out.contains("provider=coverage kind=tool_not_found tool=cargo-llvm-cov"));
    assert!(out.contains("Message: llvm-cov binary missing second line"));
    assert!(out.contains("Affected thresholds: min_line_coverage, min_diff_coverage"));
    assert!(out.contains("cargo install --locked cargo-llvm-cov"));
    assert!(out.contains("cargo install --locked cargo-machete"));
}

#[test]
fn source_snippets_off_by_default_and_confined_to_crate_root_when_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("crate");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/secret.rs"),
        "line1\nline2\nconst SECRET_MARKER_INNER: &str = \"inner-secret\";\nline4\nline5\nline6\nline7\nline8\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("outside.rs"),
        "const OUTSIDE_SECRET = \"outer-leak\";\n",
    )
    .unwrap();

    let mut report = Report::new(root.clone());
    report.dead_code.push(DeadCodeItem {
        file: PathBuf::from("src/secret.rs"),
        name: "SECRET_MARKER_NAME".to_string(),
        item_kind: "const".to_string(),
        line: 3,
        column: 1,
    });
    report.dead_code.push(DeadCodeItem {
        file: PathBuf::from("../outside.rs"),
        name: "outside_item".to_string(),
        item_kind: "const".to_string(),
        line: 1,
        column: 1,
    });
    report.threshold_violations.push(ThresholdViolation {
        threshold: "max_dead_code_items".to_string(),
        actual: 2.0,
        limit: 0.0,
        detail: "2 dead-code items".to_string(),
        file: None,
        line: None,
        member: None,
    });

    let default_out = reporter_for("agent").render(&report);
    assert!(!default_out.contains("inner-secret"));
    assert!(!default_out.contains("line1:"));
    assert!(!default_out.contains("## Snippets"));
    assert!(!default_out.contains("outer-leak"));

    let opts = AgentOptions {
        include_snippets: true,
        ..AgentOptions::default()
    };
    let opted = AgentReporter::new(opts).render(&report);
    assert!(opted.contains("## Snippets"));
    assert!(
        opted.contains("const SECRET_MARKER_INNER: &str = \"inner-secret\";"),
        "{opted}"
    );
    assert!(opted.contains("line1"), "±3 context line1 included");
    assert!(
        !opted.contains("outer-leak"),
        "outside crate_root never read"
    );
}

#[test]
fn determinism_identical_across_runs_formats_and_parent_dirs_no_timestamps() {
    let r1 = rich_failing_report(Path::new("/tmp/parent-one/crate"));
    let r2 = rich_failing_report(Path::new("/var/tmp/completely/different/parent-two/crate"));
    let a1 = reporter_for("agent").render(&r1);
    let a2 = reporter_for("agent").render(&r1);
    let b = reporter_for("llm").render(&r2);
    assert_eq!(a1, a2);
    assert_eq!(a1, b, "crate_root parent dir must not affect agent output");
    assert!(!a1.contains("timestamp") && !a1.to_lowercase().contains("generated at"));
}

#[test]
fn golden_snapshot_fixed_fixture_exact_bytes() {
    let mut report = Report::new(PathBuf::from("."));
    report.coverage = Some(CoverageSummary {
        line_rate: 0.5,
        branch_rate: None,
        function_rate: None,
        lines_covered: 1,
        lines_total: 2,
    });
    report.threshold_violations.push(ThresholdViolation {
        threshold: "min_line_coverage".to_string(),
        actual: 0.5,
        limit: 0.8,
        detail: "line coverage 50% is below 80%".to_string(),
        file: None,
        line: None,
        member: None,
    });
    let opts = AgentOptions {
        min_line_coverage: Some(0.8),
        max_dead_code_items: Some(0),
        ..AgentOptions::default()
    };
    let expected = [
        "# RUSTMETRICS RESULT: FAIL (exit 1 = threshold violations only)",
        "",
        "Scope: .",
        "Line coverage: 50.0% (threshold >= 80.0% -> FAIL, deficit 30.0 pp)",
        "Branch coverage: n/a (unmeasured, no 0% assumed)",
        "Function size: 0 functions over limits",
        "Dead code: 0 items (threshold max 0 -> PASS)",
        "Unused Cargo deps: 0 (no threshold)",
        "",
        "## Violations to fix (1 group; fix code/tests, NEVER edit rustmetrics.toml thresholds)",
        "",
        "1. [coverage] min_line_coverage: line coverage 50% is below 80% (actual=0.5, limit=0.8)",
        "   Fix: add or extend tests for uncovered lines; NEVER lower min_line_coverage.",
        "",
        "## Re-verify loop",
        "1. Apply minimal behavior-preserving fixes for the items above.",
        "2. Run: rustmetrics . --format agent",
        "3. Exit 0 = done. Exit 1 = read the new report and continue (max 3 iterations, then summarize blockers to human). Exit 2/3 = config/tool problem, do NOT edit source to fix it.",
        "",
        "Never to make this pass: lowering thresholds in rustmetrics.toml, adding #[allow(dead_code)], deleting tests, or marking tested code #[ignore].",
    ]
    .join("\n");
    let out = AgentReporter::new(opts).render(&report);
    assert_eq!(out, expected);
}

#[test]
fn format_line_ranges_public_reexport_and_edge_cases() {
    assert_eq!(format_line_ranges(&[]), "");
    assert_eq!(format_line_ranges(&[9]), "9");
    assert_eq!(format_line_ranges(&[1, 2, 3, 10, 11]), "1-3, 10-11");
    assert_eq!(rustmetrics::format_line_ranges(&[5, 3, 4]), "3-5");
}
