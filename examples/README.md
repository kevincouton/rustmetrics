# Runnable `rustmetrics` examples

Standalone tiny Rust crates analyzed **by the built `rustmetrics` binary from outside** (no path dependency on the `rustmetrics` library). Each example root has its own `Cargo.toml` with an empty `[workspace]` table so Cargo never treats it as a member of the outer repository workspace.

## Scenario index

| Scenario | Directory | Demonstrates | Expected result |
| --- | --- | --- | --- |
| Greenfield | [`greenfield/`](greenfield/) | Strict thresholds on a new crate (`min_line_coverage = 0.90`, `max_function_lines = 60`, `max_dead_code_items = 0`) with `tests/` coverage | Exit `0`, `0` violations, line coverage `100%` (`1.0`) |
| Brownfield ratchet | [`brownfield-ratchet/`](brownfield-ratchet/) | Starting at today's measured floor (`min_line_coverage = 0.55`), pinning and raising it with `--update-baseline` after adding tests, refusing to lower without `--allow-lower` | Walkthrough raises floor `0.55` → `0.56` → `0.86` (measured coverage `56.76%` → `86.49%`), comment/formatting preservation verified |
| Monorepo overrides | [`monorepo-overrides/`](monorepo-overrides/) | Root package plus member crates (`crates/core-calc`, `crates/legacy-adapter`) in a workspace, base thresholds + per-crate `[[overrides]]` config | Base gate exits `0`; per-crate override gate runs when `--workspace` is supported (`--help` probe) |
| LLM loop | [`llm-loop/`](llm-loop/) | Intentional oversized function (138 lines > 100), unused private fn `unused_cache_key`, and unused dependency `itoa` under `--format agent --no-coverage` | Exit `1` with exactly 3 finding groups; matches golden [`expected-first-run.agent.md`](llm-loop/expected-first-run.agent.md) and contract checks |

Supporting files:

- [`run-all.sh`](run-all.sh) — runs all scenarios against the built binary and fails on any unexpected exit code, JSON metric, or golden mismatch.
- [`../scripts/test_examples_stub.sh`](../scripts/test_examples_stub.sh) — verifies `run-all.sh` control flow with a spec-conformant stub binary (for branches before Wave B lands), including a fail-closed negative test.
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

Pre-Wave-B check (works even when `--format agent` / `--update-baseline` are not in the binary yet):

```bash
bash scripts/test_examples_stub.sh
```

Individual scenario commands (`run-all.sh` runs all of these):

```bash
./target/debug/rustmetrics examples/greenfield --format json
./target/debug/rustmetrics examples/brownfield-ratchet
./target/debug/rustmetrics examples/monorepo-overrides --no-coverage --config examples/monorepo-overrides/rustmetrics.toml --format json
./target/debug/rustmetrics examples/llm-loop --format agent --no-coverage
```

### Which flags depend on Wave B (not in base `v0.2.1`)

- `--format agent` — issue #40 (`llm-loop` golden). The golden in this branch is written to the #40 spec layout and structurally verified; after rebasing onto the merged #40 implementation, run real `bash examples/run-all.sh` and, only if the real formatter differs cosmetically from the spec golden, regenerate with `UPDATE_GOLDEN=1 bash examples/run-all.sh` and review the diff.
- `--update-baseline` (with `--baseline-keys`, `--precision`, `--allow-lower`) — issue #47 (`brownfield-ratchet` walkthrough). Base `v0.2.1` does not support it; `verify-ratchet-walkthrough.sh` exercises it once #47 is in the binary, and `scripts/test_examples_stub.sh` verifies the walkthrough script logic with a spec stub before then.
- `--workspace` per-crate `[[overrides]]` — issue #55 (`monorepo-overrides`). `run-all.sh` probes `--help` for `--workspace`: when absent it reports that per-member overrides are inactive and still verifies workspace `cargo check` and the base monorepo gate. The override TOML lives in `rustmetrics-overrides.toml` (not auto-loaded) so base binaries never reject `[[overrides]]` as an unknown key.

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
- **Root `.ignore` excludes `examples/` from `cargo-machete`:** the root `unused_deps` provider runs `cargo machete --json .`, which recursively finds every `Cargo.toml` on disk. `llm-loop` intentionally declares an unused `itoa` dependency, so without the root `.ignore` file (honored by cargo-machete's filesystem walker without affecting git tracking) root `max_unused_deps = 0` self-check fails. Each example still gates its own unused deps when its own `rustmetrics.toml` enables `unused_deps` (as `llm-loop` does).

## Agent loop and local hooks

See [`../docs/agents/README.md`](../docs/agents/README.md) for `agent-loop.sh` usage and exit-code handling, [`../docs/ci/local-hooks.md`](../docs/ci/local-hooks.md) for hook tiers and server-side enforcement, and [`../CONTRIBUTING.md`](../CONTRIBUTING.md) for contribution invariants.
