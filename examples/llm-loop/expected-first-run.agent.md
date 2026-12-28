# RUSTMETRICS RESULT: FAIL (exit 1 = threshold violations only)

Scope: .
Line coverage: n/a (coverage skipped or unmeasured)
Branch coverage: n/a (unmeasured, no 0% assumed)
Function size: 1 functions over limits (max_lines=100)
Dead code: 1 items (threshold max 0 -> FAIL)
Unused Cargo deps: 1 (threshold max 0 -> FAIL)

## Violations to fix (3 groups; fix code/tests, NEVER edit rustmetrics.toml thresholds)

1. [dead_code] max_dead_code_items: 1 dead-code items found (actual=1, limit=0)
   - src/bad.rs:141 unused_cache_key (function)
   Fix: delete if truly unused, or wire into tested callers. Never add #[allow(dead_code)] to hide dead code.

2. [function_size] 1 function exceeds configured size limits (max_lines=100)
   - src/bad.rs:2 oversized_report -> 138 lines (limit 100)
   Fix: extract 2-3 cohesive helpers (validation, ledger write, receipt) without changing behavior; run tests after.

3. [unused_deps] max_unused_deps: 1 unused dependencies found (actual=1, limit=0)
   - Cargo.toml (package llm-loop-demo): itoa
   Fix: run `cargo remove <dep>` for each listed dep (or remove from Cargo.toml [dependencies]) and confirm nothing references it via cfg features.

## Re-verify loop
1. Apply minimal behavior-preserving fixes for the items above.
2. Run: rustmetrics . --format agent
3. Exit 0 = done. Exit 1 = read the new report and continue (max 3 iterations, then summarize blockers to human). Exit 2/3 = config/tool problem, do NOT edit source to fix it.

Never to make this pass: lowering thresholds in rustmetrics.toml, adding #[allow(dead_code)], deleting tests, or marking tested code #[ignore].
