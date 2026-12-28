# monorepo-overrides

A two-member Cargo workspace (`crates/core-calc` and `crates/legacy-adapter`) plus root package `monorepo-demo` demonstrating monorepo quality gates.

## How `run-all.sh` verifies it today

1. Runs real `cargo check --manifest-path examples/monorepo-overrides/Cargo.toml --all-targets` (proves the workspace layout is valid inside the outer repo checkout).
2. Runs the standard base gate (`--no-coverage` with `rustmetrics.toml`, whose `min_line_coverage = 0.50` is only a fast base check) and verifies exit `0` and no `threshold_violations` in JSON output.

## Per-crate overrides (`[[overrides]]`, issue #55)

`rustmetrics-overrides.toml` uses the #55 spec (`[[overrides]]` with `match` path glob, first match wins, unlisted thresholds inherit root):

- Root `[thresholds]` sets `min_line_coverage = 0.80`, `max_function_lines = 100`, `max_dead_code_items = 0`. The root package `monorepo-demo` has 100% line coverage (unit test calls `main()`), and `core-calc` has full line coverage.
- `legacy-adapter` deliberately includes an untested `legacy_bulk_discount` function alongside its tested `legacy_tax`, so its measured line coverage lands **between `0.10` and `0.80`**.
- `crates/legacy-*` override gives `min_line_coverage = 0.10` and `max_function_lines = 150`.
- `crates/core-calc` override sets `min_line_coverage = 0.80` (inheriting the other root thresholds).

When the built binary advertises `--workspace` in `--help` (issue #55), `run-all.sh` runs a **non-vacuous, coverage-enabled positive + negative control pair**:

1. **Positive run (with overrides, coverage enabled — NO `--no-coverage`):**

   ```bash
   rustmetrics examples/monorepo-overrides --workspace --config examples/monorepo-overrides/rustmetrics-overrides.toml --format json
   ```

   Must exit `0` with `threshold_violations == []` — only possible when `legacy-adapter`'s floor really drops from `0.80` to `0.10`.

2. **Negative control (identical root thresholds, NO `[[overrides]]`):** written to a temp config and run with `--workspace` and coverage enabled. It **must exit `1`** with non-empty `threshold_violations` (`legacy-adapter` fails root `0.80`). If overrides were silently ignored, run 1 would also exit `1` (caught); if the workspace runner never gated coverage, run 2 would exit `0` (caught).

#55 is merged on `main` (including `overrides` / `match` / `package` allowlists in `src/config/strict.rs`), so on binaries built from `main` both the positive run and the negative control run for real with `skips=0`. Only on an older binary without `--workspace`, `run-all.sh` prints `SKIP: requires --workspace per-member overrides...` on stderr (still running the base monorepo gate for real); with `RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1` (set in CI's `test` job), any such skip is a hard failure.

Note for config strictness (`strict_config = true` by default): `--config rustmetrics-overrides.toml` explicitly loads `[[overrides]]`, which passes strict mode and `--check-config`.
