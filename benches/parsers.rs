//! Pure in-memory parser and serializer benchmarks (zero cargo/git subprocesses).
//!
//! Run locally:
//!   cargo bench --locked --bench parsers -- --quick

use std::path::PathBuf;
use std::time::Duration;

use criterion::{black_box, criterion_group, criterion_main, Criterion};
use rustmetrics::diff;
use rustmetrics::model::{
    CoverageSummary, DeadCodeItem, FunctionMetric, Report, ThresholdViolation,
};
use rustmetrics::reporter::{sarif::SarifReporter, Reporter};

const FILES: usize = 50;
const LINES_PER_FILE: usize = 200;

fn synthetic_unified_diff() -> String {
    let mut out = String::with_capacity(700_000);
    for i in 0..FILES {
        out.push_str(&format!("diff --git a/src/mod_{i}.rs b/src/mod_{i}.rs\n"));
        out.push_str(&format!("--- a/src/mod_{i}.rs\n"));
        match i % 5 {
            0 => out.push_str(&format!("+++ \"b/src/caf\\303\\251_mod_{i}.rs\"\n")),
            1 => out.push_str(&format!("+++ \"b/src/space dir/mod_{i}.rs\"\n")),
            _ => out.push_str(&format!("+++ b/src/mod_{i}.rs\n")),
        }
        out.push_str(&format!("@@ -1,{LINES_PER_FILE} +1,{LINES_PER_FILE} @@\n"));
        for line in 1..=LINES_PER_FILE {
            out.push_str(&format!("+    let value_{line}_{i} = {line}usize + {i};\n"));
        }
    }
    out
}

fn synthetic_lcov() -> String {
    let mut out = String::with_capacity(400_000);
    for i in 0..FILES {
        out.push_str(&format!(
            "TN:bench{}\nSF:src/mod_{i}.rs\nFN:1,fn_{i}\nFNDA:{i},fn_{i}\n",
            i % 4
        ));
        for line in 1..=LINES_PER_FILE {
            out.push_str(&format!("DA:{line},{}\n", (line + i) % 5));
        }
        out.push_str("LF:200\nLH:120\nend_of_record\n");
    }
    out
}

fn large_report() -> Report {
    let mut report = Report::new(PathBuf::from("."));
    report.coverage = Some(CoverageSummary {
        line_rate: 0.85,
        branch_rate: Some(0.78),
        function_rate: Some(0.91),
        lines_covered: 8500,
        lines_total: 10_000,
    });
    report.dead_code = (0..500)
        .map(|i| DeadCodeItem {
            file: PathBuf::from(format!("src/mod_{}.rs", i % FILES)),
            name: format!("unused_helper_{i}"),
            item_kind: "function".to_string(),
            line: (i * 7) % 1000 + 1,
            column: 4,
        })
        .collect();
    report.function_sizes = (0..10_000)
        .map(|i| {
            let line_count = 15 + (i % 160);
            let line_start = (i % 2000) * 12 + 1;
            FunctionMetric {
                file: PathBuf::from(format!("src/mod_{}.rs", i % FILES)),
                name: format!("process_batch_{i}"),
                line_start,
                line_end: line_start + line_count - 1,
                line_count,
                statement_count: line_count / 2,
            }
        })
        .collect();
    report.threshold_violations = (0..200)
        .map(|i| ThresholdViolation {
            threshold: "max_function_lines".to_string(),
            actual: 140.0,
            limit: 100.0,
            detail: format!("process_batch_{i} has 140 lines"),
            file: Some(PathBuf::from(format!("src/mod_{}.rs", i % FILES))),
            line: Some(i * 30 + 1),
            member: None,
        })
        .collect();
    report
}

fn bench_parsers(c: &mut Criterion) {
    let diff_text = synthetic_unified_diff();
    let lcov_text = synthetic_lcov();

    c.bench_function("diff_parse_added_lines_10k_added_50_files", |b| {
        b.iter(|| diff::parse_added_lines(black_box(&diff_text)))
    });

    c.bench_function("diff_parse_lcov_10k_da_50_sf", |b| {
        b.iter(|| diff::parse_lcov(black_box(&lcov_text)))
    });
}

fn bench_serializers(c: &mut Criterion) {
    let report = large_report();
    let mut group = c.benchmark_group("large_report_serialization");
    group.measurement_time(Duration::from_secs(3));
    group.bench_function("sarif_500_dc_10k_fn_200_violations", |b| {
        b.iter(|| black_box(SarifReporter.render(black_box(&report))))
    });
    group.bench_function("json_500_dc_10k_fn_200_violations", |b| {
        b.iter(|| serde_json::to_string(black_box(&report)).expect("synthetic report serializes"))
    });
    group.finish();
}

criterion_group!(benches, bench_parsers, bench_serializers);
criterion_main!(benches);
