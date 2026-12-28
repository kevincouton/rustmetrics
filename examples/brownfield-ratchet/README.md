# brownfield-ratchet

Adopt `rustmetrics` on an existing codebase without blocking every PR on day one: pin today's measured coverage with `--update-baseline`, then ratchet it upward as you add tests.

Committed config: `min_line_coverage = 0.55` (chosen just below the initial partial-test coverage; measured coverage lands between `0.55` and `0.60` before extended tests are added, and above `0.60` after).

## Flags used (Wave B: issue #47)

- `--update-baseline` (**mutating**): rewrites active `rustmetrics.toml` in place using the stdlib-only lexical TOML numeric-token splicer (`set_threshold_number` in `src/config_lines.rs`, called from `src/baseline.rs`). It replaces only the numeric threshold token and writes via an exclusive temp file + atomic rename, preserving all other bytes (block, line-above, and inline comments, formatting, and inline provider tables). Target resolution (`resolve_baseline_target`) checks explicit `--config <path>` first, then `<crate_root>/.rustmetrics.toml` and `<crate_root>/rustmetrics.toml`, and refuses CWD-fallback or outside-crate writes unless `--config` is passed. Prints `min_line_coverage: old -> new` and exits `0` on success.
- `--baseline-keys min_line_coverage` (default): which keys may be updated. Only listed keys are touched; `min_diff_coverage` is never invented for you.
- `--precision 2` (default `2`, accepts `2|3|4`): rounds **down** via floor, e.g. measured `0.9352` writes `0.93`, never `0.94`. Rounding up is a classic source of red CI on unchanged code.
- `--allow-lower`: by default `--update-baseline` **refuses to decrease** an existing gate (exits non-zero with `rustmetrics.toml` bytes unchanged). `--allow-lower` is the explicit opt-in for lowering a floor, also rounding down.

Exit code after a normal run on unchanged code is `0` once the pinned floor is at or below measured coverage.

## 3-step onboarding workflow

```bash
# From repository root (or run inside a copy of examples/brownfield-ratchet):
BIN=target/debug/rustmetrics
C=examples/brownfield-ratchet

# 1. Measure today's coverage (JSON gives exact line_rate).
$BIN $C --format json --output /tmp/rm-measure.json

# 2. Pin today's baseline (floored to precision 2, comments preserved, never rounded up).
$BIN $C --update-baseline --baseline-keys min_line_coverage --precision 2

# 3. Protect against threshold tampering (--verify-gates-against governance flag).
$BIN $C --verify-gates-against origin/main
```

> Note: `--update-baseline` mutates the target crate's `rustmetrics.toml`. To experiment without editing the repo checkout, copy this directory to a temporary folder first.

## Raising the floor to 0.60 with more tests

1. Start with the committed `min_line_coverage = 0.55` — initial partial tests (`tests/basic.rs`) pass.
2. Run `$BIN $C --update-baseline --baseline-keys min_line_coverage --precision 2` to pin the exact measured floor. Verify normal run: `$BIN $C` exits `0`.
3. Add `walkthrough/extended_tests.rs` as `tests/extended.rs` (covers the remaining shipping zones, promo codes and inventory branches). Re-run `--update-baseline` — measured coverage now exceeds `0.60`, so the floor rises above `0.60` automatically. Run `$BIN $C` again → exit `0`.
4. Manual config alternative: hand-edit `min_line_coverage = 0.60` after adding tests — because measured extended coverage is well above `0.60`, a `0.60` gate passes. Prefer `--update-baseline` over hand-editing so you always floor to measured values instead of guessing.

## Automated verification

`verify-ratchet-walkthrough.sh` runs the full **5-stage** walkthrough on a **temporary copy** (initial `0.55` floor gate passes → `--update-baseline` pins today's floor → extended tests ratchet past `0.60` → lowering without `--allow-lower` is refused → `--allow-lower` lowers and restoring tests ratchets back up), verifying:

- normal runs exit `0` at each passing stage,
- `--update-baseline` ratchets from `<0.60` up to `> 0.60` after extended tests are added,
- comments (block, line-above, inline) and inline provider tables remain byte-identical,
- removing extended tests and running `--update-baseline` **without** `--allow-lower` exits non-zero with **byte-identical** `rustmetrics.toml`,
- `--allow-lower` permits lowering and, once extended tests are restored, ratchets the floor back up so the normal gate run exits `0`.

Run it directly or via `examples/run-all.sh`:

```bash
RUSTMETRICS_BIN=target/debug/rustmetrics bash examples/brownfield-ratchet/verify-ratchet-walkthrough.sh
```
