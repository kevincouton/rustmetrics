# llm-loop: closed-loop failure → fix → PASS scenario

A tiny crate (`llm-loop-demo`) deliberately failing three non-coverage gates so an LLM gets a compact, actionable report without leaking source code.

What `src/bad.rs` contains on purpose (intentional — do not "clean" it up in the fixture):

1. `oversized_report` — **138 lines** (`src/bad.rs:2`, limit `max_function_lines = 100`).
2. `unused_cache_key` — private function never called (`src/bad.rs:141`, `max_dead_code_items = 0`).
3. Unused Cargo dependency `itoa` in `Cargo.toml` (`max_unused_deps = 0`, provider `unused_deps` enabled → requires `cargo-machete` on `PATH`).

Whole-crate coverage is skipped in the golden run (`--format agent --no-coverage`), so the output is deterministic across rustc/LLVM versions — no brittle coverage percentages. Line numbers above are exact and verified against the real `function_size` and `dead_code` providers.

## Transcript: prompt → findings → fixes → PASS

### 1. User prompt to coding agent (with `docs/agents/snippets/CLAUDE.md.snippet` or `AGENTS.md.snippet` in context)

> Fix the rustmetrics quality-gate violations in `examples/llm-loop` without lowering thresholds or adding `#[allow]`. Verify with `rustmetrics . --format agent --no-coverage --unused-deps` and stop after 3 iterations if still failing.

(When running from inside `examples/llm-loop/`, the config `rustmetrics.toml` enables `unused_deps` automatically, so `rustmetrics . --format agent --no-coverage` is sufficient.)

### 2. First run → exit `1` and `agent` report (`expected-first-run.agent.md`)

```bash
cargo build # in repo root, builds target/debug/rustmetrics
RUSTMETRICS_BIN=target/debug/rustmetrics bash examples/run-all.sh
```

Key findings in the report:

- `function_size`: `src/bad.rs:2 oversized_report -> 138 lines (limit 100)`
- `dead_code`: `src/bad.rs:141 fn unused_cache_key() (unused function)`
- `unused_deps`: `Cargo.toml (package llm-loop-demo): \`itoa\``

It also includes remediation commands, the exact re-run command, and the anti-gaming footer ("Never to make this pass: lowering thresholds...").

### 3. Agent fixes applied (behavior-preserving)

1. **Function size:** extract cohesive helpers out of `oversized_report` (for example `row_labels(idx, value)` returning the per-row formatted strings and `accumulate_steps(value)` for the arithmetic block) and keep the public `oversized_report` orchestrating them so every resulting function is well under 100 lines. Confirm existing test `tests/smoke.rs` still passes unchanged.
2. **Dead code:** delete the unused private `unused_cache_key` function (or wire it into real behavior + test if it is meant to exist — here it is dead weight, so delete it).
3. **Unused dependency:** remove `itoa` from `[dependencies]` in `Cargo.toml` (equivalent to `cargo remove itoa`). Do not edit `rustmetrics.toml` thresholds.

### 4. Re-run → exit `0` PASS

```bash
# From inside the fixed crate directory:
rustmetrics . --format agent --no-coverage
# -> # RUSTMETRICS RESULT: PASS ...
# -> exit code 0
```

To try this interactively without modifying the committed failing fixture, copy the directory first:

```bash
cp -R examples/llm-loop /tmp/llm-loop-playground
# apply the 3 fixes inside /tmp/llm-loop-playground, then run:
target/debug/rustmetrics /tmp/llm-loop-playground --format agent --no-coverage
echo "exit=$?"   # 0 after all three fixes
```

## Automated checks in `run-all.sh`

1. Runs `rustmetrics <abs-path-to-llm-loop> --format agent --no-coverage --output <tmp>` and asserts **exit code exactly `1`** (not `0` and not a tool/config code `2/3/4`).
2. Runs `check_golden.py` which verifies contract invariants on every run (expected findings present, only violating functions listed, anti-gaming rules and re-run command present, zero source-code body leakage) and compares normalized output byte-for-byte against `expected-first-run.agent.md`.
3. Normalization only touches non-deterministic presentation fields: crate-root `Scope:` path, `base_diff` label, `./Cargo.toml` → `Cargo.toml`, any embedded `rustmetrics X.Y.Z` version string, and the absolute crate-root path token in the auto-derived `2. Run: rustmetrics ...` line (normalized to `.` so goldens are checkout-directory independent). `check_contract` runs on the raw report and is never relaxed.

The committed golden was generated from merged `main` (`#40` agent reporter). If upstream later changes cosmetic layout intentionally, review the printed diff (confirming `check_contract` still passes) and regenerate once with:

```bash
UPDATE_GOLDEN=1 bash examples/run-all.sh
```
