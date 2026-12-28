# Runnable `rustmetrics` examples

Standalone tiny Rust crates analyzed **by the built `rustmetrics` binary from outside** (no path dependency on the `rustmetrics` library). Each example root has its own `Cargo.toml` with an empty `[workspace]` table so Cargo never treats it as a member of the outer repository workspace.

## Scenario index

| Scenario | Directory | Demonstrates | Expected result |
| --- | --- | --- | --- |
| Greenfield | [`greenfield/`](greenfield/) | Strict thresholds on a new crate (`min_line_coverage = 0.90`, `max_function_lines = 60`, `max_dead_code_items = 0`) with `tests/` coverage | Exit `0`, `0` violations, line coverage `100%` (`1.0`) |
| Brownfield ratchet | [`brownfield-ratchet/`](brownfield-ratchet/) | Starting at today's measured floor (`min_line_coverage = 0.55`), pinning and raising it with `--update-baseline` after adding tests, refusing to lower without `--allow-lower` | Initial `0.55` gate always verified; walkthrough (`--update-baseline`) raises floor `0.55` → `0.56` → `0.86` with full-file masked byte equality on everything except the numeric token |
| Monorepo overrides | [`monorepo-overrides/`](monorepo-overrides/) | Root package plus member crates (`crates/core-calc`, `crates/legacy-adapter`) in a workspace, base thresholds + per-crate `[[overrides]]` config | Base gate always verified; with `--workspace`, coverage-enabled positive run (override floor `0.10` on legacy) + negative control without `[[overrides]]` (must exit `1` at root `0.80`) |
| LLM loop | [`llm-loop/`](llm-loop/) | Intentional oversized function (138 lines > 100), unused private fn `unused_cache_key`, and unused dependency `itoa` under `--format agent --no-coverage` | Exit `1` with exactly 3 finding groups; matches golden [`expected-first-run.agent.md`](llm-loop/expected-first-run.agent.md) and contract checks |

Supporting files:

- [`run-all.sh`](run-all.sh) — runs scenarios against the built binary and fails on any unexpected exit code, JSON metric, or golden mismatch. Capability flags (all merged on `main`) are probed via `--help` (see below).
- [`../scripts/test_examples_stub.sh`](../scripts/test_examples_stub.sh) — verifies `run-all.sh` control flow with a spec-conformant stub binary: full stub strict pass with 0 skips, partial stub strict FAIL on skips, partial stub non-strict pass with explicit SKIP notices, and fail-closed negative tests (greenfield failure, walkthrough failure).
- [`brownfield-ratchet/verify-ratchet-walkthrough.sh`](brownfield-ratchet/verify-ratchet-walkthrough.sh) — executes the brownfield README steps on a **temporary copy** (never mutates the checked-in example).
- [`llm-loop/check_golden.py`](llm-loop/check_golden.py) — normalizes volatile fields, asserts anti-gaming / scope invariants (only over-limit functions listed, no source code bodies leaked, never edit thresholds), and compares against the golden.
- [`hooks/`](hooks/) — thin wrappers pointing at the canonical `../pre-commit.sh` and `../pre-push.sh` scripts, plus `lefthook.yml`.
- `configs/` and `output/` — pre-existing sample TOML configs and sample report outputs from the repository.

## Running

Build the binary from the repository root and run all scenarios:

```bash
cargo build --workspace --locked
bash examples/run-all.sh
```

`run-all.sh` defaults to:

```bash
RUSTMETRICS_BIN="${RUSTMETRICS_BIN:-target/debug/rustmetrics}"
```

Override `RUSTMETRICS_BIN` to point at a release binary or an installed `rustmetrics` on `PATH`. Pass **absolute crate paths** (or run from repo root with `run-all.sh`, which resolves absolute paths itself): the `dead_code` provider spawns `cargo check` with a crate-relative target dir, and passing a relative crate path from another working directory can produce nested `examples/foo/examples/foo/target` paths.

Strict check that forbids any capability skip (what CI runs):

```bash
RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1 bash examples/run-all.sh
# equivalent flag: bash examples/run-all.sh --require-all
```

Stub logic check (independent of which flags are in your built binary):

```bash
bash scripts/test_examples_stub.sh
```

### Behavior of `run-all.sh` on merged `main` vs older binaries

`run-all.sh` never silently passes a broken or failed scenario. It probes `"$BIN" --help` **only** for three capabilities and skips a scenario **only when its required flag is absent from `--help`** — once a flag exists, any non-zero exit or golden/assertion mismatch fails the script immediately. Missing capabilities print `SKIP: requires ...` to **stderr** plus a closing `NOTE: skipped scenarios...` list, and `run-all.sh` exits `0` when every non-skipped check passes:

- **Older binary without #40/#47/#55 flags (e.g. published tag `v0.2.1`):**
  - Always run for real: `cargo check` on all 4 manifests, `greenfield` coverage gate (`>= 0.90`, measured `1.0`), brownfield initial `0.55` coverage gate, monorepo base gate (`--no-coverage`), and `llm-loop --no-coverage --format json` asserting **exactly 3** `threshold_violations` with exit `1`.
  - Skips reported explicitly on stderr (up to 3 skips): `brownfield-ratchet` full `--update-baseline` walkthrough (#47), `monorepo-overrides` `--workspace` per-crate override checks (#55), and `llm-loop --format agent` golden (#40).
  - Result: `bash examples/run-all.sh` exits **`0`** with `skips=3` and explicit stderr notes. `RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1 bash examples/run-all.sh` exits **non-zero** on the first skip (fail-closed).
- **Merged binary from `main` (with #40, #47, and #55 — the current repo state):**
  - Full brownfield walkthrough, full `--workspace` monorepo override positive+negative-control checks (coverage enabled), and real `--format agent` `llm-loop` golden comparison all run.
  - Both plain `bash examples/run-all.sh` and `RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1 bash examples/run-all.sh` exit **`0`** with `skips=0` and zero `SKIP:` lines. **CI's `test` job (`.github/workflows/rustmetrics.yml`) sets `RUSTMETRICS_EXAMPLES_REQUIRE_ALL: "1"`**, which is green now that #40, #47, and #55 are all merged into `main`.

Individual scenario commands (`run-all.sh` runs all of these):

```bash
./target/debug/rustmetrics examples/greenfield --format json
./target/debug/rustmetrics examples/brownfield-ratchet
./target/debug/rustmetrics examples/monorepo-overrides --no-coverage --config examples/monorepo-overrides/rustmetrics.toml --format json
./target/debug/rustmetrics examples/llm-loop --format agent --no-coverage
```

### Capability flags probed (all merged on `main`, not in published `v0.2.1` tag)

- `--format agent` — issue #40, merged on `main` (`llm-loop` golden). `run-all.sh` probes the `--format` help block (`grep -A 5 -- '--format <'`, because clap wraps the format list onto following lines) for `agent`. The committed golden matches merged `main` output and passes `check_golden.py` contract invariants. If a future formatter changes cosmetic layout intentionally, verify the diff against real output passes `check_golden.py` invariants, run `UPDATE_GOLDEN=1 bash examples/run-all.sh`, review the golden diff, commit it, and re-run without `UPDATE_GOLDEN`.
- `--update-baseline` (probes `--update-baseline`, `--baseline-keys`, `--allow-lower`) — issue #47, merged on `main` (`brownfield-ratchet` walkthrough). `verify-ratchet-walkthrough.sh` runs when those flags are in `--help` (on `main` always); it asserts **full-file byte equality of everything except the numeric `min_line_coverage` token** (masking only `min_line_coverage = <NUM>`, preserving inline `# ratchet baseline` comment and inline tables) and checks refused-lowering SHA-256 byte identity via Python `hashlib` (portable across Linux/macOS), and runs on a temporary copy so the checked-in `rustmetrics.toml` is byte-untouched.
- `--workspace` per-crate `[[overrides]]` — issue #55, merged on `main` (`monorepo-overrides`). When `--workspace` is present, `run-all.sh` runs **with coverage enabled** (no `--no-coverage`): positive config `rustmetrics-overrides.toml` (legacy floor `0.10` vs root `0.80`) must exit `0`, and a generated negative-control config with identical root `0.80` floor and **no `[[overrides]]`** must exit `1` with non-empty `threshold_violations`. The override TOML lives in `rustmetrics-overrides.toml` (not auto-loaded) and passes `strict_config = true` plus `--check-config` because `overrides`/`match`/`package` are allowlisted in `src/config/strict.rs`.

## Repository integration gotchas (why the manifests look like this)

### 1. Every standalone example root needs `[workspace]`

Without an empty `[workspace]` table (or explicit `members`), Cargo walks up from `examples/<name>/Cargo.toml`, finds the root package workspace, and errors with `current package believes it's in a workspace when it's not` (or complains about multiple workspace roots).

Exception for members **inside** a scenario workspace: `examples/monorepo-overrides/` has `[workspace] members = [".", "crates/core-calc", "crates/legacy-adapter"]` and is itself the scenario root, so `crates/core-calc/Cargo.toml` and `crates/legacy-adapter/Cargo.toml` deliberately **do not** carry their own `[workspace]` — doing so would break their parent workspace. Standalone scenarios (`greenfield`, `brownfield-ratchet`, `llm-loop`, and `monorepo-overrides` itself) each have `[workspace]`.

### 2. Binaries and library sources live in `src/main.rs` / `src/lib.rs`, never `examples/<name>/main.rs`

Cargo auto-discovers `examples/*.rs` in the **outer root package** as Cargo example targets (`cargo check --all-targets`, clippy `--all-targets`, and packaging would then compile them or fail because standalone example deps are not root dependencies). Putting sources under `examples/<name>/src/main.rs` avoids Cargo root-target auto-discovery entirely.

### 3. `target/` and `Cargo.lock` are ignored, not committed

Root `.gitignore` ignores `examples/*/target/`, `examples/**/target/` (also covers nested member targets and rustmetrics' `target/rustmetrics-dead-code` inside examples), and `examples/*/Cargo.lock`. These are throwaway test crates: committing locks or build artifacts would bloat repo size and churn on rustc upgrades. `run-all.sh` runs `cargo check --manifest-path ... --all-targets` without `--locked` for examples for that reason.

### 4. Why examples don't pollute root self-report metrics

- **Function-size audit (`src/providers/function_size.rs`):** `should_skip_file` strips `crate_root` and skips any file with a path component in `["target", "tests", "examples", "benches", "fixtures"]`. Therefore root self-check never counts `examples/<name>/src/*.rs` or `examples/*/target/` functions as duplicate or oversized root functions. Scenario `function_size` runs inside each scenario pass its own `crate_root` (`.../examples/greenfield`), where relative paths are `src/...` and are measured normally.
- **Dead-code provider:** runs `cargo check --workspace --all-targets` for the target `crate_root`; root Cargo ignores `examples/` packages because of their `[workspace]` tables, so example code is not compiled into root self-check.
- **`run-all.sh` unsets `RUSTC_WRAPPER`, `CARGO_LLVM_COV`, `LLVM_PROFILE_FILE`, etc.** before invoking `cargo check` or `rustmetrics` so outer coverage wrappers never leak into scenario builds.
- **Root `.ignore` excludes ONLY `/examples/llm-loop/` from root `cargo-machete`:** the root `unused_deps` provider runs `cargo machete --json .` from repo root, and cargo-machete's `ignore` walker honors `.ignore`. `llm-loop` intentionally declares unused `itoa`, so the anchored directory line `/examples/llm-loop/` keeps root `max_unused_deps = 0` green **while greenfield, brownfield-ratchet, and monorepo-overrides remain checked by root machete** (and root `cargo machete` still scans them). Do **not** use `/examples/llm-loop/Cargo.toml` (file-level ignore breaks running machete inside `llm-loop` with `found no Cargo.toml in .`) and do not ignore `itoa` via machete metadata (which would blind `llm-loop`'s own check). `llm-loop` still gates its own `unused_deps` (`max_unused_deps = 0`) when `run-all.sh` runs its scenario. **ripgrep caveat:** `rg` also honors `.ignore`, so from repo root `rg` skips `examples/llm-loop/` by default (`rg` still searches all other examples normally) — pass `rg --no-ignore` or an explicit `examples/llm-loop` path to search `llm-loop` from root.

## Agent loop and local hooks

See [`../docs/agents/README.md`](../docs/agents/README.md) for `agent-loop.sh` usage and exit-code handling, [`../docs/ci/local-hooks.md`](../docs/ci/local-hooks.md) for hook tiers and server-side enforcement, and [`../CONTRIBUTING.md`](../CONTRIBUTING.md) for contribution invariants.
