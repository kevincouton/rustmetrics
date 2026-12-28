mod bad;

pub use bad::oversized_report;

pub fn run_pipeline(rows: &[u32]) -> Vec<String> {
    oversized_report(rows)
}
