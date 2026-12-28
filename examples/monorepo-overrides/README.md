# monorepo-overrides

A two-member Cargo workspace (`crates/core-calc` and `crates/legacy-adapter`) plus root package `monorepo-demo` demonstrating monorepo quality gates.

## How `run-all.sh` verifies it today

1. Runs real `cargo check --manifest-path examples/monorepo-overrides/Cargo.toml --all-targets` (proves the workspace layout is valid inside the outer repo checkout).
2. Runs the standard gate (`--no-coverage` for fast deterministic checks without per-member coverage tooling) with `rustmetrics.toml` and verifies exit `0` and no `threshold_violations` in JSON output.

## Per-crate overrides (`[[overrides]]`, issue #55)

`rustmetrics-overrides.toml` uses the #55 spec (`[[overrides]]` with `match` path glob, first match wins, unlisted thresholds inherit root):

- `crates/legacy-adapter` gets relaxed `min_line_coverage = 0.50` and `max_function_lines = 150`.
- `crates/core-calc` gets stricter `min_line_coverage = 0.80` (inheriting `max_function_lines = 100` and `max_dead_code_items = 0`).

When the built `rustmetrics` binary advertises `--workspace` in `--help` (issue #55), `run-all.sh` automatically also runs:

```bash
rustmetrics examples/monorepo-overrides --workspace --no-coverage --config examples/monorepo-overrides/rustmetrics-overrides.toml --format json
```

(`--no-coverage` keeps `run-all.sh` fast and free of coverage instrumentation overhead while exercising per-member threshold selection and config parsing; drop `--no-coverage` with `cargo-llvm-cov` installed to gate per-member line rates as well.)

Until #55 lands on the built binary, `run-all.sh` reports that per-member override mode is inactive and still runs the verified workspace checks above (never silently skips the whole scenario).
