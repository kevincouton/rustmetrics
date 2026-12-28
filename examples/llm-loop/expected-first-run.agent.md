# RUSTMETRICS RESULT: FAIL (exit 1 = threshold violations only)

Scope: . | base_diff: none
Line coverage: not measured (--no-coverage)
Branch coverage: not measured
Dead code: 1 items (threshold max 0 -> FAIL)
Function size: 1 functions over limits (max_lines=100)
Unused Cargo deps: 1 (threshold max 0 -> FAIL)

## Violations to fix (3 groups; fix code/tests, NEVER edit rustmetrics.toml thresholds)

1. [function_size] 1 function exceeds limits:
   - src/bad.rs:2 oversized_report -> 138 lines (limit 100)
     Fix: extract cohesive helpers without changing behavior; run tests after.
2. [dead_code] 1 private item unused even in tests:
   - src/bad.rs:141 fn unused_cache_key() (unused function)
     Fix: delete if truly unused, or wire into tests if needed but untested.
3. [unused_deps] 1 unused Cargo dependency:
   - Cargo.toml (package llm-loop-demo): `itoa`
     Fix: run `cargo remove itoa` (or remove from Cargo.toml [dependencies]) and confirm nothing references it via cfg features.

## Re-verify loop
1. Apply minimal behavior-preserving fixes for the items above.
2. Run: rustmetrics . --format agent --no-coverage
3. Exit 0 = done. Exit 1 = read the new report and continue (max 3 iterations, then summarize blockers to human). Exit 2/3 = config/tool problem, do NOT edit source to fix it.

Never to make this pass: lowering thresholds in rustmetrics.toml, adding #[allow(dead_code)], deleting tests, or marking tested code #[ignore].
