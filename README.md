# rustmetrics

[![rustmetrics self-check](https://img.shields.io/endpoint?url=https://kevincouton.github.io/rustmetrics/badge.json)](https://kevincouton.github.io/rustmetrics/report.html)
[![Release](https://img.shields.io/badge/release-v0.2.1-f4662b)](https://github.com/kevincouton/rustmetrics/releases/tag/v0.2.1)
[![CI](https://github.com/kevincouton/rustmetrics/actions/workflows/rustmetrics.yml/badge.svg)](https://github.com/kevincouton/rustmetrics/actions/workflows/rustmetrics.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](https://github.com/kevincouton/rustmetrics)

**One CI quality gate for Rust** — line and changed-line (diff) coverage, dead code, function size, and unused Cargo dependencies behind a single pass/fail command, with human, JSON, Markdown, self-contained HTML, SARIF 2.1.0, and compact `agent`/`llm` reports.

It combines `cargo llvm-cov`, `rustc` dead-code checks, tree-sitter function metrics, and (optionally) `cargo-machete` into one threshold policy so a PR fails once with a consolidated Job Summary instead of across four separate CI scripts.

🌐 **Interactive site & live report:** https://kevincouton.github.io/rustmetrics/ · [HTML report](https://kevincouton.github.io/rustmetrics/report.html)

Self-check on `main` currently measures **93.5% line coverage** and **0 dead-code items**, **0 functions over 100 lines**, and **0 unused Cargo dependencies** — see the live report for the exact current numbers.

## Quick install

**Prebuilt binaries (from GitHub Releases, with published `.sha256` checksums):**

| Platform | Target triple | Archive |
| --- | --- | --- |
| Linux x86_64 (glibc or musl, static musl binary) | `x86_64-unknown-linux-musl` | `rustmetrics-0.2.1-x86_64-unknown-linux-musl.tar.gz` |
| Linux arm64 (static musl binary) | `aarch64-unknown-linux-musl` | `rustmetrics-0.2.1-aarch64-unknown-linux-musl.tar.gz` |
| macOS Intel | `x86_64-apple-darwin` | `rustmetrics-0.2.1-x86_64-apple-darwin.tar.gz` |
| macOS Apple Silicon | `aarch64-apple-darwin` | `rustmetrics-0.2.1-aarch64-apple-darwin.tar.gz` |

Example on Linux x86_64:

```bash
TARGET=x86_64-unknown-linux-musl
curl -fsSLO https://github.com/kevincouton/rustmetrics/releases/download/v0.2.1/rustmetrics-0.2.1-${TARGET}.tar.gz
curl -fsSLO https://github.com/kevincouton/rustmetrics/releases/download/v0.2.1/rustmetrics-0.2.1-${TARGET}.tar.gz.sha256
sha256sum -c rustmetrics-0.2.1-${TARGET}.tar.gz.sha256   # macOS: shasum -a 256 -c ...
tar -xzf rustmetrics-0.2.1-${TARGET}.tar.gz rustmetrics
./rustmetrics --help
```

**From source (any platform with a Rust toolchain, Linux or macOS):**

```bash
cargo install --locked --git https://github.com/kevincouton/rustmetrics --tag v0.2.1
```

> **crates.io status:** publication is planned for a later step and is not live yet, so `cargo install rustmetrics` from crates.io will not resolve until the crate page is published.

### External tools required by providers

| Provider | Tool needed | Skip flag |
| --- | --- | --- |
| Coverage (whole-crate & diff) | `cargo-llvm-cov` + LLVM tools (`llvm-tools-preview`) | `--no-coverage` (skips whole-crate coverage; if `--diff-base` is still set, diff coverage runs its own standalone LCOV pass unless `--coverage-report` supplies line hits) |
| Dead code | `cargo` (built-in) | `--no-dead-code` |
| Function size | Built-in (tree-sitter, no external binary) | `--no-function-size` |
| Unused dependencies (opt-in) | `cargo-machete` on `PATH` (or `cargo machete` subcommand fallback) | Disabled by default; enable with `--unused-deps` |

## Usage

```bash
rustmetrics [CRATE_ROOT] [OPTIONS]
```

**Pure stdout contract:** without `-o`, the serialized report payload goes to **stdout** and progress lines, non-fatal warnings, annotations, and errors go to **stderr** — piping `rustmetrics --format json | jq .` or `$(rustmetrics --format agent)` always yields clean report bytes. With `-o FILE`, the report payload is written to `FILE`, confirmation/progress/errors go to **stderr**, and **stdout is completely empty**. Pass `-q` / `--quiet` to silence informational stderr progress and non-fatal warnings on a clean passing run (real `error:` and `remediation:` messages for config or tool failures still print). Use `--max-rows <N>` to cap repeated sections in `human`, `markdown`, and `html` with an explicit `showing X of Y` omission notice (`--max-findings` is the equivalent budget knob for `agent`/`llm`; `json`, `sarif`, and `junit` are never row-capped).

Common flags:

| Flag | Description |
| --- | --- |
| `CRATE_ROOT` | Path to analyze (default: `.`). |
| `-f, --format <FORMAT>` | `human` (default), `json`, `junit`, `markdown` (`md`), `html`, `sarif`, or `agent` (alias `llm`, case-insensitive). Unknown values fail with an error (exit `2` in `standard` mode). |
| `-o, --output <FILE>` | Write report to a file instead of stdout. |
| `-c, --config <FILE>` | Explicit TOML config path. |
| `--diff-base <REF>` | Also compute line coverage on changed executable lines vs `<REF>` (shares the single coverage pass; see below). |
| `--diff-merge-base` | Compare against `git merge-base <base> HEAD` instead of the two-dot `<base>` commit (diffs working tree, so uncommitted edits still count). Conflicts with `--diff-mode`. |
| `--diff-mode <MODE>` | `working-tree` (default: two-dot `git diff <base>` vs working tree) or `merge-base` (`git merge-base <base> HEAD` then diff vs working tree). Overrides TOML `diff_mode`. |
| `--include-untracked` | Also include untracked, non-ignored `.rs` files in the diff set (still intersected with executable line hits). Turns TOML `include_untracked` on from CLI. |
| `--coverage-report <PATH>` | Read a precomputed `cargo llvm-cov --json` artifact instead of spawning the live coverage command (see below). |
| `--keep-coverage-artifacts` | Write raw live llvm-cov JSON to `target/rustmetrics-coverage/llvm-cov.json` inside the crate root for later `--coverage-report` reuse. |
| `--unused-deps` | Enable unused Cargo dependency detection via `cargo-machete`. |
| `--no-unused-deps` | Skip unused dependency detection even if enabled in config. |
| `--no-coverage` | Skip whole-crate coverage (diff coverage, if requested via `--diff-base` / `min_diff_coverage`, runs a standalone LCOV pass or uses line hits from `--coverage-report`). |
| `--no-dead-code` | Skip the dead-code provider. |
| `--no-function-size` | Skip the function-size provider. |
| `--workspace` | Run in Cargo workspace mode: enumerate workspace members via `cargo metadata --no-deps`, run one shared `cargo llvm-cov --workspace --json` pass plus per-member checks and per-crate gates (see [Per-crate threshold overrides and workspace mode](#per-crate-threshold-overrides-and-workspace-mode)). |
| `-p, --package <NAME>` | Restrict workspace mode to specific package names (repeatable or comma-separated; implies `--workspace`). Unknown package names fail with exit `2` (`standard`) / `1` (`legacy`). |
| `--exclude <NAME>` | Exclude package names from workspace mode (repeatable or comma-separated; implies `--workspace`). Applied after `--package` inclusion. |
| `--strict-config[=<BOOL>]` | Reject unknown TOML keys (default: `true`; `--strict-config=false` temporarily ignores them with a deprecation warning). |
| `--partial-on-error` | Keep running other providers when one fails and emit partial results plus `errors[]` (default: off / fail-fast exit `3`). Enables `[runner].partial_on_error` (CLI flag wins over `partial_on_error = false` in file). |
| `--parallel-providers` | Run metric providers concurrently on scoped threads and fold results in fixed registration order after all workers join. Enables `[runner].parallel_providers` (default: off; CLI flag wins over `parallel_providers = false` in file). Report `errors`, `threshold_violations`, and JSON bytes are identical to sequential runs without `--timings`. |
| `-j, --jobs <N>` | Parallel cargo build budget for child processes, applied uniformly as `CARGO_BUILD_JOBS=N` (`N >= 1`; `--jobs 0` exits `2` via clap). Explicit `-j`/`--jobs` in provider `command_argv`/`extra_args` is never overridden. CLI-only (no TOML `jobs` key); when omitted, ambient `CARGO_BUILD_JOBS` is respected. |
| `--annotate` | Also emit GitHub Actions workflow commands (`::error`, `::warning`, `::notice`) to **stderr only** after the report is written (stdout and `-o FILE` stay pure). Off by default. |
| `--color <WHEN>` | Colorize `human` output: `auto` (default: TTY stdout and `NO_COLOR` unset or empty), `always`, or `never`. Machine formats (`json`, `sarif`, `junit`, `markdown`, `html`, `agent`/`llm`) and `-o FILE` never receive ANSI codes. |
| `--check-config` | Load and validate config only (zero subprocesses), print the resolved source path, and exit. |
| `--print-effective-config` | Print the fully resolved `Config` as canonical TOML (sorted keys) to stdout and exit. |
| `--config-schema` | Print the JSON Schema for `rustmetrics.toml` to stdout and exit (for editor autocomplete). |
| `--print-schema [TARGET]` | Print the JSON Schema for the report JSON output (bare `--print-schema` or `--print-schema report`) or for `rustmetrics.toml` (`--print-schema config`, identical to `--config-schema`) to stdout and exit `0`. Runs before config load and spawns zero subprocesses (no config read, `cargo`, or `git`). Invalid targets and conflicting flags exit `2` via clap. |
| `--compact-json` | Minify `--format json` to a single compact JSON line instead of pretty JSON (default stays pretty for backward compatibility). Works to stdout and with `-o FILE`; does not change `agent` or other formats. |
| `--strip-root` | Explicitly request crate-relative POSIX paths. Default `json` report path fields are already crate-relative and `crate_root` is always serialized as `"."`; the flag is accepted for explicitness and is idempotent with defaults. |
| `--meta` | Add optional `meta` to `Report` (`rustmetrics_version`, compile-time `git_commit` if set at build time, `coverage_invocations`, and `truncated` — no wall-clock timestamps), deterministic and byte-identical across identical runs. |
| `--timings` | Implies `--meta` and additionally records `meta.timings_ms` per stage plus one compact `timing: ...` summary line on **stderr** (suppressed by `-q`/`--quiet`). Stdout JSON stays pure JSON; timings are informational/environment-dependent and never used in gate decisions. |
| `-q, --quiet` | Suppress informational stderr progress lines and non-fatal warnings. Real errors and remediation hints still go to stderr. |
| `--max-rows <N>` | Cap repeated sections (dead code, functions, unused deps, lowest-coverage files) in `human`, `markdown`, and `html` only, appending an explicit `showing X of Y` omission notice. Default (flag omitted) keeps existing per-format defaults (e.g. Markdown 100 dead items / top 25 functions, full HTML lists). Never caps `json`, `sarif`, or `junit`. |
| `--exit-code-mode <MODE>` | Exit-code taxonomy override: `standard` (default) or `legacy` (all non-zero run failures = `1`). Overrides `[exit_codes].mode`. |
| `--verify-gates-against <REF>` | Compare effective gates against `<REF>`'s config via `git show` and fail (exit `1`) on gate loosening (`gate_loosened` violations). Overrides `governance.verify_against`. |
| `--update-baseline` | **Mutating:** measure coverage, pin coverage baselines into the active config file, print a before → after summary to stdout, and exit `0`. |
| `--baseline-keys <LIST>` | Comma-separated coverage keys for `--update-baseline` (default `min_line_coverage`; allowed: `min_line_coverage`, `min_branch_coverage`, `min_function_coverage`, `min_diff_coverage`). |
| `--allow-lower` | Permit `--update-baseline` to lower an existing coverage gate (default refuses and leaves the file unchanged). |
| `--precision <N>` | Decimal places of the stored fraction (`2`, `3`, or `4`; default `2`) floored downward by `--update-baseline` (`2` → whole percentage points such as `0.93`). |
| `--timeout <SECONDS>` | Global per-provider timeout override in seconds (overrides `timeout_secs` for coverage, dead-code, and unused-deps providers; `0` = no timeout). Timeout exits `4` (`standard`) or `1` (`legacy`). |
| `--offline` | Pass `--offline` to `cargo llvm-cov` / `cargo check` and set `CARGO_NET_OFFLINE=true` on all cargo/machete children. Mutually exclusive with `--frozen` on CLI. |
| `--frozen` | Pass `--frozen` (implies `--locked --offline`) to `cargo llvm-cov` / `cargo check` and set `CARGO_NET_OFFLINE=true` on all cargo/machete children. Mutually exclusive with `--offline` on CLI. |
| `--version-json` | Print single-line JSON build metadata (`name`, `version`, `report_schema_version`, `rust_edition`, `target`, `features`) to stdout and exit `0`. |
| `-V, --version` | Print `rustmetrics <version>` and exit `0` (also printed on clap `DisplayVersion`). |

### Versioned JSON schema and deterministic output

`--format json` always includes `"schema_version": 1` as its first key (matching `report_schema_version` in `--version-json`). Schema semver policy:

- Additive optional fields (or fields with a serde default, omitted from JSON Schema `required`) keep `schema_version: 1` — consumers written for `1` must ignore unknown keys or tolerate additive fields.
- Removing, renaming, or changing the type/meaning of an existing field bumps `schema_version`.

`--print-schema` emits a Draft 2020-12 JSON Schema generated from `Report` via the existing `schemars` regular dependency (no new dependencies were added). Only `crate_root` is listed in `required`: every other field has a serde default so minimal JSON and older reports round-trip cleanly, and `diff_coverage`, `unused_deps`, `errors`, `file_coverage`, and `meta` are omitted from JSON when empty/`None`. `crate_root` is serialized as `"."` on the wire while the in-memory struct keeps the real `PathBuf` for crate-confined snippets.

`meta.rustmetrics_version` comes from `env!("CARGO_PKG_VERSION")`. `meta.git_commit` is read only from the compile-time `RUSTMETRICS_GIT_COMMIT` environment variable (`option_env!`) — rustmetrics never spawns `git` to fill `meta`, so non-git directories and cross-checkouts never see host git state and `git_commit` is omitted when unset at build time. Without `--timings`, `meta` contains no timings or timestamps and repeated runs from different parent directories (and `-o` files) are byte-identical. `meta.truncated` reports whether the rendered format omitted items: `--max-rows` / section caps for `human`/`markdown`/`html`, `--max-findings` / `--top-functions` budgets for `agent`/`llm`, and always `false` for `json`/`sarif`/`junit` (which are never row-capped). `meta.timings_ms` is populated in fixed field order (`coverage`, `dead_code`, `function_size`, `unused_deps`, `diff_coverage`) only with `--timings` and is strictly informational — thresholds, violations, and exit codes never read timings. `meta.coverage_invocations` (emitted whenever `--meta` or `--timings` is set) reports the number of logical live coverage passes rustmetrics spawned plus standalone diff LCOV passes: `1` for a normal live run (the stable-Rust `--branch` flag-rejection retry also counts as `1` because rustc rejects the flag before any test executes), `0` for `--coverage-report` replay or when coverage is disabled without a standalone diff pass, and `2` only in the rare fallback where whole-coverage ran but produced no per-line segments (e.g. a custom non-segment JSON stub) so diff coverage runs its own LCOV pass.

## Exit codes

In the default `standard` mode (`v0.3.0` and later), rustmetrics uses distinct exit codes so humans and LLM agents can tell code failures apart from config or environment failures. Config/CLI/tool-fatal errors and their remediation hints go to **stderr** (with nothing on stdout); reports for exit `0` and `1` go to **stdout** (or `--output <FILE>`).

| Exit code | Meaning | Agent next action |
| --- | --- | --- |
| `0` | All enabled thresholds passed | Stop; report success. |
| `1` | Threshold violation(s) only — report was produced (stdout or `-o` is non-empty and structured) | Read report, edit source/tests, re-run. Never edit thresholds. |
| `2` | CLI argument, unsupported `--format`, or TOML config error | Inspect error on stderr, fix invocation/config only after asking human if policy changes. |
| `3` | Provider / external tool failure or missing tool (e.g. `cargo-machete` absent, `cargo llvm-cov` missing, `git diff` bad ref) | Follow the structured remediation hint (install tool or enable explicit skip flag) — do not edit project source. |
| `4` | Provider or diff-coverage timeout exceeded (`timeout_secs` / `--timeout`) | Re-run with higher `timeout_secs` / `--timeout` or fewer jobs, or investigate a hung test/command (or report infra bottleneck). |

Clap's own argument parser rejects unknown flags and invalid `--exit-code-mode` values with exit code `2` before config loads. Unsupported `--format` values (for example `--format xml`) are validated in code and also exit `2` in standard mode. Config errors include TOML syntax errors, unknown or misplaced keys, invalid threshold ranges (`*_coverage` outside `0.0..=1.0`), `min_branch_coverage` with `branch = false`, and `diff_base` set while `providers.coverage.enabled = false`. Tool failures (`3`) include missing or non-zero provider binaries, failing `cargo check` / `cargo llvm-cov`, `git diff` against a nonexistent ref (in both `working-tree` and `merge-base` modes, bad refs are verified with `git rev-parse --verify <base>^{commit}` first and fail with exit `3` standard / `1` legacy naming the ref), unreadable or invalid `--coverage-report` files, and combining `--diff-base` with a summary-only `--coverage-report` artifact that lacks per-line `segments`. Fail-closed gates from #27 (for example `min_branch_coverage` set when `branch_rate` is `None`/`n/a`) are threshold violations and exit `1`, because the report was produced.

Precedence rule for provider failures: if any configured threshold failed (including fail-closed gates on metrics that **were** measured, such as `branch_rate: None`) → exit `1`; otherwise if any provider failed (leaving a configured gate unevaluated) → exit `3` (or `4` for timeout). Rustmetrics never returns `0` when a configured gate could not be evaluated, unless the loud opt-in `partial_on_error_fail_open = true` is explicitly configured (see below).

### Partial results on provider failure (`--partial-on-error`)

By default (`partial_on_error = false`), rustmetrics is **fail-fast**: the first failing provider (or failing diff-coverage `git` / `cargo llvm-cov` command) aborts the run with exit `3` (`4` on timeout) and actionable `remediation:` text on stderr, with no report emitted.

With `--partial-on-error` (or `[runner] partial_on_error = true` in TOML), a failing provider does not block the remaining providers. Rustmetrics:

- records a structured `ProviderErrorInfo` object in `Report.errors` (JSON key `errors`, omitted entirely from JSON when empty), with fields `provider` (`coverage`, `dead_code`, `function_size`, `unused_deps`), `kind`, `tool`, `message`, `remediation`, and `affected_thresholds`;
- `kind` vocabulary: `"tool_not_found"` (binary missing on PATH / nonexistent command), `"execution_failed"` (non-zero exit / spawn error / diff git failure), `"parse_failed"` (unparseable tool output), and `"timeout"` (provider or diff-coverage timeout; exits `4` standard / `1` legacy, never fail-open `0`). `CommandExit` messages include the **last 20 lines of stderr** bounded to **≤ 2000 characters** so huge compiler logs never flood LLM context;
- `affected_thresholds` lists **only the thresholds configured in `[thresholds]`** that depend on the failed provider (for example `max_unused_deps` for a failed `unused_deps` run, or `min_line_coverage` / `min_branch_coverage` / `min_function_coverage` for a failed `coverage` run). Diff-coverage collection failures list `min_diff_coverage`. When live coverage itself fails and diff coverage was also requested, rustmetrics **does not spawn a second diff coverage pass**: it records the single coverage error, adds `min_diff_coverage` (if configured) to that error's `affected_thresholds`, and leaves `diff_coverage` omitted (`null` in JSON). Similarly, a summary-only `--coverage-report` artifact with diff requested records one `kind: "parse_failed"` error (`tool: "coverage artifact"`) with `min_diff_coverage` in `affected_thresholds` rather than spawning a hidden pass;
- **never evaluates affected gates on missing/empty data**: an affected gate is left *unevaluated* (listed under `errors[].affected_thresholds`), not counted as passing and not emitted as a fake measured violation. Unaffected providers' thresholds — including `None` fail-closed checks like `min_branch_coverage` when branch data was not reported by a succeeded coverage run — still evaluate normally;
- surfaces the errors section prominently in `human`, `markdown`, `html`, and as `ruleId: "provider_error"` (`level: "error"`) results in `sarif` (declared in `driver.rules`); Markdown/HTML also show `n/a` / `unevaluated` instead of `0` or `skipped` for failed provider metrics, and `branch_rate: None` still renders as `n/a`;
- prints plain `provider error (<name>): ...` lines plus remediation and unevaluated thresholds to **stderr only** — **stdout stays pure and parses cleanly** as JSON / SARIF / Markdown / HTML (`-o FILE` writes the partial report to `FILE` with stdout empty), then exits according to the exact precedence table below.

Exact exit-code precedence in partial mode (standard mode; `--exit-code-mode legacy` then maps any non-zero result to `1`):

| Priority | Condition | Exit code |
| --- | --- | --- |
| 1 | Config / CLI error (bad TOML, unknown `[runner]` key, invalid `--format`) — checked **before** providers run; `--partial-on-error` never swallows config errors | `2` |
| 2 | No config error; partial run produced ≥1 measured threshold violation (including fail-closed `None` metric gates on succeeded providers), even if a provider also failed | `1` |
| 3 | No threshold violation; at least one provider/diff failure is a timeout (`kind == "timeout"`) | `4` (never swallowed by fail-open) |
| 4 | No threshold violation and no timeout; ≥1 provider failed — **default** (`partial_on_error_fail_open = false`) | `3` (never silently `0`) |
| 5 | Same as 4, but explicit `[runner] partial_on_error_fail_open = true` opt-in | `0` **with a loud `WARNING` on stderr** naming the unevaluated gates (never default) |
| — | Partial run with `errors` empty and no violations | `0` |

`[runner]` is a TOML **table**, so place it alongside `[thresholds]` / `[providers]` — never put bare `partial_on_error = true` at top level *after* a `[table]` header (TOML would attach it to that preceding table, where strict validation rejects it). Precedence is CLI > file > default `false`: passing `--partial-on-error` forces partial mode on even when the config file leaves `partial_on_error = false`, and `[runner] partial_on_error = true` enables partial mode without a CLI flag.

```toml
# Example partial-on-error configuration (note: [runner] is a table header):
[runner]
partial_on_error = true
# Loud opt-in ONLY — exits 0 on non-timeout tool failure with no violations even
# though listed gates were left unevaluated. Defaults to false; keep it false in CI.
partial_on_error_fail_open = false
```

**Composition with `action.yml`:** with `--partial-on-error` configured (via TOML or args), a partial run with unevaluated gates and no measured violation exits `3` (or `4` on timeout). In the composite action this **fails the job by default** (`continue-on-tool-error: "false"`), which is the safe fail-closed behavior. `fail-on-violation: "false"` swallows **only** exit `1` (measured violations); `continue-on-tool-error: "true"` explicitly tolerates `2`/`3`/`4` and must only be set deliberately. Setting `partial_on_error_fail_open = true` is the only way a failed-gate partial run exits `0`.

### Parallel provider execution, cargo `--jobs`, and timing output

By default providers run sequentially so two cargo builds never oversubscribe CPU on shared CI runners. Opt in to concurrent provider execution with `--parallel-providers` or TOML:

```toml
[runner]
parallel_providers = true
```

- **Concurrency mechanism:** providers implement `MetricProvider: Send + Sync` and run on `std::thread::scope` scoped threads (no async runtime). Workers never touch `Report`, `Runner`, or shared mutable state — each returns its own `(name, elapsed_ms, result)` (or a panic caught and converted into `MetricError::CommandFailed`).
- **Deterministic aggregation:** all scoped workers are joined before folding any result on the main thread in fixed provider registration order. Fail-fast mode returns the first error in **registration order** (not thread completion order); partial mode appends `report.errors` and computes unevaluated gates / `threshold_violations` in the exact same order as sequential runs. `preflight_diff_base` runs before providers and `attach_diff_coverage` runs after all providers on the main thread, so single-pass `line_hits` reuse and `meta.coverage_invocations` counting are unchanged. `Runner::run` is unchanged for callers that leave `parallel_providers` off.
- **Cargo jobs budget (`-j` / `--jobs <N>`):** setting `--jobs 4` sets `CARGO_BUILD_JOBS=4` uniformly on all cargo-spawning child commands (`coverage` `llvm-cov` live runs, `dead_code` `cargo check` / custom `command_argv`, `unused_deps` `cargo machete` fallback, and standalone diff LCOV `llvm-cov`; also applied uniformly to machete builders harmlessly). If `command_argv`, `cargo.extra_args`, or provider `extra_args` already contain an explicit `-j`, `-jN`, `--jobs`, or `--jobs=N`, rustmetrics does **not** set `CARGO_BUILD_JOBS` so explicit user flags win. When `--jobs` is omitted the environment is left untouched (ambient `CARGO_BUILD_JOBS` is inherited). `--jobs` is intentionally CLI-only in this iteration; use ambient `CARGO_BUILD_JOBS` in wrappers where config-driven budgets are needed. Pair `--parallel-providers --jobs 2` on small shared runners to cap concurrent build pressure.

**Timing summary (`--timings`):** with `--timings` (and without `-q`), rustmetrics prints ONE compact line to **stderr** after the run completes and before exit, alongside populating `meta.timings_ms` in the report:

```text
timing: coverage=42.100s dead_code=18.300s function_size=0.080s (parallel wall=43.000s)
```

Measured `diff_coverage` duration is appended when diff coverage ran. The line includes per-provider durations (fixed field order) plus total provider wall time and the execution mode label (`sequential` or `parallel`). Without `--timings`, `meta.timings_ms` is absent and repeated runs produce byte-identical JSON stdout — including between sequential and `--parallel-providers` runs (also with `--meta` alone, which never emits `timings_ms` or timestamps). Timings are environment-dependent and **never gate thresholds or exit codes** (do not fail CI on timing deltas).

```bash
rustmetrics . --format agent --output report.llm.md
rc=$?
case "$rc" in
  0) echo "PASS" ;;
  1) echo "Fix code/tests from report.llm.md, then re-run" ;;
  2) echo "Config/CLI error — stop and report to human" ;;
  3) echo "Environment/tool error — read remediation in stderr" ;;
  4) echo "Timeout — adjust timeout_secs" ;;
esac
```

### LLM / AI agent loop (`--format agent`, alias `llm`)

`--format agent` (alias `llm`, case-insensitive, identical output) renders a deterministic, token-budgeted plain-text/Markdown report designed to be pasted straight into an LLM context window:

```bash
# Print compact agent report to stdout (exit 0 on pass, exit 1 on threshold violations)
rustmetrics . --format agent

# Alias — byte-for-byte identical output
rustmetrics . --format llm

# Save to a file instead of stdout
rustmetrics . --format agent --output report.llm.md

# Include bounded source snippets around findings (OFF by default)
rustmetrics . --format agent --include-snippets
```

Report layout:

1. **Title line**: `# RUSTMETRICS RESULT: PASS (exit 0 = all gates passed)` or `# RUSTMETRICS RESULT: FAIL (exit 1 = threshold violations only)` (or a tool/provider error title when `report.errors` is non-empty).
2. **`## ENVIRONMENT / TOOL ERRORS (fix before code)`**: emitted whenever `report.errors` is non-empty, before any code findings — lists `provider` / `kind` / `tool`, message, remediation hint, install commands (`cargo install --locked cargo-llvm-cov ...`, `cargo-machete`), and affected thresholds, telling the agent to fix the toolchain instead of editing source. (Populating `report.errors` from non-fatal provider failures with `--partial-on-error` is tracked separately in Wave B #42; today fatal tool errors exit `3`/`4` with remediation on stderr.)
3. **Summary**: scope (`Scope: .`, never absolute machine paths), line / branch (`n/a` when unmeasured) / diff coverage with covered/total counts, function-size, dead-code, and unused-dependency totals.
4. **`## Violations to fix (N group(s); fix code/tests, NEVER edit rustmetrics.toml thresholds)`**: ONE numbered entry per violation group (`1. [tag] ...`, `2. [tag] ...`, numbered `1..=N` so the header group count and numbering always agree; `group` singular vs `groups` plural). The numbered line carries the group summary (`actual`/`limit`/count or function size limit summary), followed by ONE capped sub-bullet list per group (never duplicating items as both numbered lines and bullets): offending files with compact uncovered line ranges (`112-113, 118-120`), dead-code items, violating functions (`file:line_start name -> N lines`), unused dependencies, or extra policy violations. `diff_coverage` groups never show whole-crate ranges as diff lines and always carry their own dedicated `Fix:` remediation. Every truncated list prints an explicit `... and N more ...` notice naming the flag or cap that actually bound that list (e.g. `--top-functions` vs `--max-findings` vs default 15-file cap). A `Fix:` remediation line is emitted for every group (even when a list cap is 0) unless `--no-remediation` is set. When uncovered files exist and were not already listed inside the `coverage` group, a separate `## Top uncovered files (compact line ranges)` section is emitted once (even on PASS). Title line never says `exit 1 = threshold violations only` when `report.errors` is non-empty: it mentions tool/provider errors alone or alongside threshold violations.
5. **Optional `## Snippets (opt-in, ±3 lines, crate-local only)`**: only with `--include-snippets`; at most 5 rendered items, ±3 context lines, ≤160 chars per line, restricted to files inside `CRATE_ROOT` (raw relative paths used for lookup; absolute outside-crate and `..` paths rejected). Locations are seeded from top `file_coverage` uncovered lines (first 2 per top file) as well as dead-code, selected functions, and file/line violations, so pure coverage failures also produce snippets.
6. **`## Re-verify loop`**: exact command to run next (`2. Run: <cmd>`) and the anti-gaming rule. Custom `--rerun-command="<cmd>"` is printed verbatim; bare `--rerun-command` (or default) auto-derives `rustmetrics <CRATE_ROOT> --format agent` (uses the actual positional `CRATE_ROOT` argument — `.` only when it is `.` — and shell-quotes paths/refs with spaces or quotes) plus `--config`, `--diff-base` (CLI `--diff-base` takes precedence over TOML `diff_base`, matching `Runner`; appended from `report.diff_coverage.base_ref` only when not already present in the command), `--unused-deps`, and `--exit-code-mode` when set. The footer always includes the verbatim anti-gaming line:
   `Never to make this pass: lowering thresholds in rustmetrics.toml, adding #[allow(dead_code)], deleting tests, or marking tested code #[ignore].`

**Determinism:** the agent output contains no timestamps, random IDs, or absolute crate machine paths — running the same command twice on an unchanged tree produces byte-identical output (only coverage/provider results themselves vary if tests are flaky).

Companion flags for `agent` (and formatting budgets):

| Flag | Default | Description |
| --- | --- | --- |
| `--max-findings <N>` | `25` | Caps group sub-lists (`dead_code`, `unused_deps`, policy bullets) and, unless `--top-functions` is set, the function sub-list. When explicitly passed on the CLI it also governs the uncovered-files list cap (otherwise the default `top_offending_files = 15` cap applies, further bounded by `max_findings`). |
| `--top-functions <N>` | `--max-findings` | Maximum functions listed in the `function_size` sub-list; when explicitly set it governs on its own without being clamped to `--max-findings` (even `0` still keeps the group `Fix:` line). |
| `--include-nonviolating` | off | Also append largest passing functions after violating functions, still subject to the same function sub-list cap (`--top-functions` if set, else `--max-findings`). |
| `--with-remediation` / `--no-remediation` | remediation on | Include/omit `Fix:` remediation lines (mutually exclusive; `--no-remediation` saves tokens). |
| `--rerun-command[=<CMD>]` | auto-derived | Requires `=` for a value (`require_equals`): use `--rerun-command="<cmd>"` to override verbatim, or bare `--rerun-command` to auto-derive. A space-separated value (`--rerun-command foo`) is never swallowed as the command — `foo` is treated as the positional crate root. |
| `--include-snippets` | off | Include bounded snippets (±3 lines, ≤5 rendered blocks, inside `CRATE_ROOT` only), seeded from uncovered lines too. |
| `--per-file-coverage` | on for `agent`/`llm`, off otherwise | Populate `report.file_coverage` from the single `llvm-cov` JSON run. |
| `--uncovered-lines` | on for `agent`/`llm`, off otherwise | Include `uncovered_lines` arrays (auto-enables per-file coverage). |
| `--file-filter <GLOB>` | none | Filter `report.file_coverage` display/report entries only (supports `**`); never narrows the coverage gate. |

CI usage (call the CLI directly so you control the format; the composite action writes a Markdown Job Summary). The `run:` block is safe under GitHub Actions' default `bash -eo pipefail` shell — `|| rc=$?` prevents `-e` from aborting before the report is copied to `$GITHUB_STEP_SUMMARY`, and the step still exits with `rustmetrics`'s exit code:

```yaml
- name: Agent quality report
  run: |
    rc=0
    rustmetrics . --format agent --output report.llm.md || rc=$?
    if [ "$rc" -eq 0 ] || [ "$rc" -eq 1 ]; then
      cat report.llm.md >> "$GITHUB_STEP_SUMMARY"
    fi
    exit "$rc"
```

### Per-file coverage and lowest-coverage sections (#50)

- Per-file rows live in `report.file_coverage` as `FileCoverage { file, lines_covered, lines_total, line_rate, uncovered_lines }`. `file` is a sorted, repo-relative POSIX path (files outside `CRATE_ROOT` are skipped); `uncovered_lines` is sorted, deduplicated 0-hit lines (omitted from serialized JSON when empty).
- **How `uncovered_lines` is computed (exact LLVM file-level line table):** `uncovered_lines` comes from a pure-Rust in-process port of LLVM's `LineCoverageIterator` + `LineCoverageStats` (the exact algorithm `llvm-cov export` / `report --lcov` uses for LCOV `DA:` records) over the `segments` arrays from the **single** `cargo llvm-cov --json` pass — no second test execution and no extra subprocess. It expands multi-line regions across interior lines with no segments, carries wrapped region counts forward, respects `has_count` / `is_gap_region` / skipped-region starts, and treats a line as covered when its line count is non-zero even if a sub-expression on that line (e.g. an uncalled `unwrap_or_else` closure) has count 0. Consequently `uncovered_lines` matches LCOV `DA:line,0` ground truth (0 lines with `DA>0` listed, all `DA==0` lines included).
- **Why `uncovered_lines.len()` can differ from `lines_total - lines_covered`:** per-file `lines_total`/`lines_covered`/`line_rate` (and whole-crate gate totals) still come from llvm-cov's `summary.lines` object. LLVM's `summary.lines` sums per-function line counts, which double-counts lines shared by multiple function records and counts zero-count *sub-expressions* on lines whose whole-line count is > 0 — so `summary.lines.count - summary.lines.covered` can exceed the number of 0-hit whole-file lines (and on lines-only files rarely be lower for skipped/non-code accounting). When `lines_covered < lines_total` but no whole-line uncovered ranges exist (`uncovered_lines` empty), `markdown`, `html`, `human`, and `agent` show an explicit `ranges unavailable` label instead of `—`.
- **`json` default is unchanged:** `file_coverage` is omitted unless `--per-file-coverage` or `--uncovered-lines` (or config `per_file`/`uncovered_lines`) is enabled, or `--format agent`/`llm` is used. Per-file mode runs **one** `cargo llvm-cov --json` invocation (drops `--summary-only`) and computes the whole-crate summary from the same `totals` object — verified equal to `--summary-only` `line_rate`/`lines_covered`/`lines_total`.
- `--file-filter <GLOB>` filters only the reported `file_coverage` list — `coverage` totals and `min_line_coverage` gating are untouched. `uncovered_lines` compact ranges render via `format_line_ranges` (e.g. `112-113, 118-120`).
- Markdown (`markdown`/`md`) and HTML (`html`) reports render a `Lowest coverage files (bottom 10 by line coverage, min N executable lines)` table (files with `lines_total < min_lines_for_lowest` are excluded so tiny 1-line modules don't dominate). `human` prints `Branch coverage: n/a` when branch is unmeasured and a `File coverage (lowest 25)` list filtered by the same configured `min_lines_for_lowest` (via `render_with_min_lines` from `lib.rs`).

Configure in `rustmetrics.toml` (note `enabled = true` is required if `[providers.coverage]` is written explicitly as a table):

```toml
[providers.coverage]
enabled = true
branch = true
per_file = true
uncovered_lines = false
min_lines_for_lowest = 10
```

### Legacy exit-code mode (`legacy`)

For scripts that still expect every failure to exit `1`, select `legacy` via TOML or `--exit-code-mode legacy` (CLI overrides TOML):

```toml
[exit_codes]
mode = "legacy"
```

In `legacy` mode every non-zero failure from a normal analysis run — threshold violations (`1`), config/CLI/format errors (`2`), provider/tool/git failures (`3`), and timeouts (`4`) — exits with code `1`, and `--check-config` config errors also exit `1` when legacy mode resolves. Precedence is CLI `--exit-code-mode` > config file `[exit_codes].mode` > default `standard`. For config strict-key, serde-type, and validation errors where TOML syntax parses, rustmetrics reads `[exit_codes].mode` best-effort from the raw TOML before full validation, so a file setting `mode = "legacy"` exits `1` unless `--exit-code-mode standard` overrides it on the CLI. Two narrow exceptions: clap's own parse-time errors (such as an unknown flag or `--exit-code-mode bogus`) still exit `2` because clap handles them before config or legacy settings are read, and `--help`/`--version`/`--version-json` still exit `0`. When TOML syntax itself is unparseable (or `exit_codes.mode` is missing/invalid), the file mode cannot be read and a pre-load config error uses `--exit-code-mode` from the CLI if given, otherwise `standard` (exit `2`).

### Diff coverage (`min_diff_coverage` / `--diff-base`)

Diff coverage intersects the added line numbers from `git -c core.quotePath=false diff --unified=0 <target-commit> -- '*.rs'` with LLVM's per-line execution table computed in-process from the full `cargo llvm-cov --json` `segments` arrays of the **same single coverage pass** (no second `cargo llvm-cov --lcov` pass and no second test run). Git C-style quoted `+++` paths (for example `"b/src/my\"file.rs"` or octal-escaped non-ASCII bytes) are unquoted to raw bytes and decoded safely before stripping `b/`.

- Only **changed lines that are executable in LLVM's whole-line segment table** (the exact set of LCOV `DA` lines, including `DA` count `0` for uncovered and `> 0` for covered) are counted — comments, blank lines, and pure doc lines do not depress the percentage.
- Files not instrumented by coverage (e.g. non-Rust files, or `.rs` files never compiled in the tested targets) contribute 0 lines; an empty executable diff yields a line rate of `1.0` (100%).
- Base ref resolution order: `--diff-base` flag → `diff_base` config key → `GITHUB_BASE_REF` (tries `origin/<ref>` then `<ref>`) → `origin/main` (if it exists) → `main`. Before diffing, `<base>^{commit}` is verified with `git rev-parse --verify --quiet`.
- **Diff mode (`diff_mode` / `--diff-mode` / `--diff-merge-base`):**
  - `working-tree` (default): target commit is `<base>` itself — two-dot `git diff <base>^{commit}` against the working tree. Uncommitted edits count, and changes made on the base branch since branching (for example `main` advancing after a feature branch was cut) also appear in the two-dot diff.
  - `merge-base`: target commit is `git merge-base <base>^{commit} HEAD` — the common ancestor of `<base>` and `HEAD`. rustmetrics then runs `git diff --unified=0 <merge-base-sha> -- '*.rs'` (against the **working tree**, NOT `<base>...HEAD`), so uncommitted edits still count and every hunk `+` line number maps directly to the working-tree file lines measured by coverage. `<base>...HEAD` would diff committed `HEAD` only and misalign line numbers after uncommitted edits.
  - CLI precedence: `--diff-merge-base` (equivalent to `merge-base`; conflicts with `--diff-mode`) > `--diff-mode <MODE>` > TOML `diff_mode`. `--print-effective-config` reflects the resolved value. If `git merge-base` or `git diff` fails (bad ref, unrelated histories with no merge base), exit code is `3` in standard mode (`1` in legacy) with remediation text naming the base ref. Diff base refs (and `merge-base` when `diff_mode = "merge-base"`) are preflighted inside `Runner::run` **before any provider or live `cargo llvm-cov` runs**: bad refs and merge-base failures exit `3` standard / `1` legacy with **0** cargo spawns, also under `--partial-on-error` and `partial_on_error_fail_open = true` (never swallowed by fail-open; `--update-baseline` and `--print-*`/`--check-config` early-exit paths never run diff preflight).
- **Untracked files (`include_untracked` / `--include-untracked`, default `false`):** when enabled, untracked non-ignored `.rs` paths from `git ls-files --others --exclude-standard -z -- '*.rs'` contribute candidate lines `1..=N`, which are **still intersected with executable line hits** (comments/blank lines and files not compiled into tested targets count 0). Useful for local pre-commit loops on newly created files; on clean CI checkouts untracked files generally do not exist (except build-script generated files, which usually are not instrumented), so CI diff numbers normally equal untracked-enabled runs only when compiled untracked sources exist.
- **Summary totals vs segment line table:** whole-crate `coverage.lines_total` / `coverage.lines_covered` come from llvm-cov's `totals.lines` summary (sum of per-function `LineCoverage` records), unchanged from previous releases. `line_counts_from_segments` ports LLVM's `LineCoverageIterator` + `LineCoverageStats` over `segments` (identical to LCOV `DA` records). Because per-function summary records can double-count shared lines and include zero-count sub-expressions on otherwise executed lines (e.g. an uncalled closure inside `unwrap_or_else`), `summary.lines.count - summary.lines.covered` can exceed the number of 0-hit whole lines in the segment line table; per-file `lines_total`/`lines_covered` also read file `summary.lines`, while `uncovered_lines` and diff coverage use the exact whole-line segment table.
- **When a second pass runs (standalone LCOV fallback):** only when coverage is disabled (`--no-coverage` or `[providers.coverage] enabled = false` — without `--coverage-report` full JSON) or a custom live coverage command emits JSON without non-empty `segments` (e.g. summary-only stub). In that fallback rustmetrics runs `cargo llvm-cov --lcov` (`collect_with_options`) using the existing `DiffOptions` timeout/argv rules; those standalone LCOV `DA` sums match the segment table on the same dataset.
- **Threshold & error exits:** when measured diff coverage is below `min_diff_coverage`, rustmetrics emits a `min_diff_coverage` `threshold_violations` entry and exits `1` (both standard and legacy). If `git diff` fails (for example a nonexistent ref), rustmetrics exits `3` in `standard` mode (`1` in `legacy`) with a clear stderr remediation hint naming the ref — it never silently treats a failed diff as 0 changes, nor mislabels a git error as a code threshold violation.

### Reusing precomputed coverage (`--coverage-report` / `--keep-coverage-artifacts`)

`cargo llvm-cov --json` (without `--summary-only`) full JSON is the supported artifact format. LCOV input to `--coverage-report` is **not** supported (passing an LCOV tracefile fails JSON parsing and exits `3` standard / `1` legacy naming the file). Whole-coverage `--keep-coverage-artifacts` is optional; with it rustmetrics saves the raw stdout JSON of its live coverage command to `<crate_root>/target/rustmetrics-coverage/llvm-cov.json` (under gitignored `target/`). Note that a custom coverage wrapper that writes to a file via `-o` instead of stdout is not compatible with `--keep-coverage-artifacts` (rustmetrics saves stdout bytes).

- **Whole-crate equality:** `CoverageSummary` is computed by the exact same `totals.lines`/`branches`/`functions` code path (`summary_from_totals`) for live runs and `--coverage-report` replays, so `coverage` is identical to the live run on the same artifact.
- **Zero coverage subprocesses with full JSON:** `--coverage-report full.json` with `--diff-base` computes both whole-crate coverage and diff coverage from the file and runs `git diff` only — zero `cargo llvm-cov` passes for coverage or diff (`meta.coverage_invocations == 0`). Diff numbers equal the live run's diff numbers on the same checkout; if the checkout changed since the artifact was generated, line numbers no longer match the current diff (generate artifacts and run gates on the same commit).
- **Summary-only artifacts** (JSON produced with `--summary-only`, i.e. `files` missing or `segments` empty) work for whole-crate coverage alone. Combining them with `--diff-base` or a configured `diff_base`/`min_diff_coverage` **never** spawns a hidden second pass: fail-fast mode exits `3` (standard) / `1` (legacy) with a message explaining `summary-only`/`segments` and how to regenerate via `cargo llvm-cov --json` without `--summary-only`; partial mode (`--partial-on-error`) records one `errors[]` entry of `kind: "parse_failed"` (`provider: "coverage"`, `tool: "coverage artifact"`), adds `min_diff_coverage` (when configured) to `affected_thresholds`/`unevaluated` gates, and leaves `diff_coverage` omitted.
- **`--coverage-report` with `--no-coverage`:** allowed. Whole-crate `coverage` stays unmeasured (skipped), but a full JSON artifact still supplies per-line hits so diff coverage runs from the artifact with zero coverage passes.
- **Errors & preflight conflicts:**
  - Missing/unreadable file or invalid JSON: `MetricError` from the coverage provider → exit `3` standard / `1` legacy (timeout class never applies to file reads); stderr names the artifact path. In partial mode (live coverage provider enabled) this becomes a standard coverage `errors[]` entry.
  - Combining `--coverage-report` with a non-default `[providers.coverage] command` override (`command != "cargo-llvm-cov"`) or with `command_argv` is a **config error**: exit `2` standard / `1` legacy before any provider (or `git`) is spawned — including with `--check-config`. Default `command = "cargo-llvm-cov"` with no `command_argv` is fine (custom `extra_args` are ignored when reading from an artifact, so prefer omitting cargo-specific `extra_args` assumptions; artifact parsing never shells out).

### Unused dependencies (`unused_deps` provider)

Enable with `--unused-deps` or in TOML:

```toml
[providers.unused_deps]
enabled = true
command = "cargo-machete"
```

rustmetrics runs `cargo-machete --json .` inside `CRATE_ROOT`. If the standalone `cargo-machete` binary is not found (`ErrorKind::NotFound`) and `command` is the default `"cargo-machete"` (with no `command_argv`), rustmetrics retries via Cargo's subcommand resolution as `cargo machete --json .` (useful when machete lives in a non-standard cargo subcommand directory). Both forms run with the same `timeout_secs`, `CARGO_NET_OFFLINE` environment, and nested-coverage env sanitization. `cargo machete` (`cargo-machete`) exits with code `1` when it finds unused crates and prints pure JSON on stdout (progress/warnings go to stderr) — rustmetrics parses stdout strictly with `serde_json::from_str` and records each entry as `{ manifest_path, package_name, name }` in the report (and exits `1` if `max_unused_deps` is exceeded). When both the direct binary and `cargo machete` fallback fail with NotFound (or fallback fails without JSON), the error and remediation mention **both** installing `cargo-machete` (`cargo install --locked cargo-machete`) and skipping via `--no-unused-deps` / `[providers.unused_deps] enabled = false` — a tool error (exit code `3` in standard mode, `1` in `legacy` mode). A timeout on either invocation is **never** treated as missing-binary fallback; it exits with timeout code `4` (`1` in legacy mode).

## Configuration (`rustmetrics.toml`)

Lookup order:

1. `--config <path>` if given.
2. `<crate_root>/.rustmetrics.toml`, then `<crate_root>/rustmetrics.toml`.
3. `./.rustmetrics.toml` or `./rustmetrics.toml` in the current working directory (compatibility fallback).
4. Built-in defaults.

Partial `[thresholds]` tables are allowed — omitted fields keep defaults. **TOML syntax rule:** top-level keys like `diff_base`, `diff_mode`, and `include_untracked` must appear **before** `[providers]` or `[thresholds]`, otherwise TOML nests them inside the preceding table and strict parsing rejects them with a hint to move them above.

```toml
# strict_config = true  # default: reject unknown TOML keys
diff_base = "origin/main"  # optional: activates diff coverage by default
diff_mode = "working-tree" # "working-tree" (two-dot <base>) or "merge-base" (git merge-base <base> HEAD)
include_untracked = false  # opt in to counting untracked non-ignored .rs files (intersected with executable hits)

[providers]
coverage = { enabled = true, command = "cargo-llvm-cov", branch = true, timeout_secs = 600 }
dead_code = { enabled = true, rustflags = "-W dead_code", timeout_secs = 600 }
function_size = { enabled = true }

[providers.unused_deps]
enabled = false
command = "cargo-machete"
timeout_secs = 600

[cargo]
offline = false
frozen = false
extra_args = []  # e.g. ["--locked"], passed to cargo llvm-cov / cargo check (never cargo machete)

[thresholds]
min_line_coverage = 0.80
max_function_lines = 100
max_dead_code_items = 0
# Optional gates — disabled (None) unless explicitly set:
# Requires branch = true and a nightly Rust toolchain for llvm-cov --branch:
# min_branch_coverage = 0.60
min_function_coverage = 0.85
max_function_statements = 50
min_diff_coverage = 0.80
max_unused_deps = 0

# Opt-in gate-integrity check (default off):
[governance]
verify_against = "origin/main"   # optional base git ref (or pass --verify-gates-against <REF>)
allow_relax = false              # true allows threshold/provider relaxations with a stderr note
protected_keys = []              # unset or empty = protect all policy keys; non-empty entries validated
```

### Structured commands (`command`, `command_argv`, `extra_args`) and per-provider timeouts

Each subprocess-spawning provider (`coverage`, `dead_code`, `unused_deps`) accepts these optional keys (never pass anything through a shell — no `sh -c`, no string splitting):

- **`command` (string shorthand):** binary name or path **without arguments** (e.g. `"cargo-llvm-cov"`, `"cargo-machete"`, or an absolute wrapper path). Setting a multi-word string such as `command = "cargo llvm-cov --all-features"` is rejected by `Config::validate()` with a friendly config error (`exit 2` in standard mode, `1` in legacy mode) **before any provider is spawned** — including under `--check-config`: *"`command` must be a binary name/path without arguments; use `extra_args` or `command_argv` to pass arguments"*. Rule on whitespace: **all** whitespace in `command` is rejected unconditionally (pure, deterministic, no filesystem probing); for a binary path that contains spaces, use `command_argv = ["/opt/my tools/cargo-llvm-cov"]` instead. Empty `command = ""` is also rejected.
- **`command_argv` (`Vec<String>`):** structured prefix `[program, args...]` replacing the default program prefix (`["cargo", "llvm-cov"]` for coverage, `["cargo", "check"]` for dead code, `["cargo-machete"]` for unused deps).
  - Mutually exclusive with **non-default `command` overrides**: `command_argv` set together with `command` equal to a value other than the default (`"cargo-llvm-cov"` for coverage, `"cargo-machete"` for unused deps; `dead_code` has no `command` key) fails config validation (exit `2` standard / `1` legacy). Leaving `command` omitted or explicitly equal to its default string is **not** a conflict, so `command_argv` alone always works.
  - Must be non-empty with a non-blank first element (`command_argv = []` or `command_argv = [""]` is rejected with exit `2`).
  - Special equivalence: `command_argv = ["cargo", "llvm-cov", ...]` is treated identically to the cargo subcommand form (cargo flags `[cargo]` apply and `--branch` nightly fallback applies); `["cargo", "machete"]` for unused deps avoids the fallback loop. Other `command_argv` prefixes (e.g. `["/path/to/wrapper.sh"]`) exec that binary directly.
- **`extra_args` (`Vec<String>`):** appended as **discrete argv elements** (an element `"--features foo"` stays a single argument) and never split on spaces or shell-quoted. By default elements are inserted **before** any existing positional `--` separator; if `extra_args` itself contains a literal `"--"`, elements before that `"--"` follow the normal rule while **all elements after the first literal `"--"` are appended verbatim at the very end of argv after a single `--`** (no singleton deduplication, no reordering — this is how test-runner flags like `--nocapture` reach test binaries; note that on cargo this also means rustmetrics-owned flags placed after a user `command_argv` `--` are not deduplicated by `push_unique_flag`, which checks before `--`).
- **`timeout_secs` (integer, default `600`):** per-provider timeout in seconds. `0` disables the timeout. The global CLI flag `--timeout <SECONDS>` overrides `timeout_secs` for every spawned provider (coverage, dead-code, unused-deps) and standalone diff-coverage `cargo llvm-cov` when given, including `--timeout 0` to disable.

**Exact argv construction order** (rustmetrics flags and pre-`--` `extra_args` items are placed before any `--` separator; post-`--` items from a literal `"--"` in `extra_args` are appended verbatim after `--` as described above):

1. **Coverage, default cargo form** (`command = "cargo-llvm-cov"` or `command_argv` starting with `["cargo", "llvm-cov"]`):
   `cargo llvm-cov --json [--branch] [--offline|--frozen] <[cargo].extra_args...> <providers.coverage.extra_args...>`
   (`[--branch]` only when `branch = true`; `--summary-only` is **never** passed by default because one full JSON pass supplies both whole-crate `totals` and segment line hits — per-file rows and `uncovered_lines` come from that same payload. Rustmetrics singleton flags `--json`/`--summary-only`/`--branch` are deduplicated against flags already present before `--`.)
   For a **non-cargo custom `command` binary or `command_argv` wrapper**: `<program> <command_argv[1..]...> --json [--branch] <providers.coverage.extra_args...>` (cargo-only flags from `[cargo]` are not passed to non-cargo binaries, though `CARGO_NET_OFFLINE` env and timeout/sanitize rules still apply).
2. **Dead code** (`cargo check`):
   `cargo check --workspace --all-targets --message-format=json [--offline|--frozen] <[cargo].extra_args...> <providers.dead_code.extra_args...>` (or `command_argv` prefix in place of `cargo check` when custom).
3. **Unused deps** (machete):
   Direct: `cargo-machete --json <providers.unused_deps.extra_args...> .`
   Fallback (`cargo-machete` spawn NotFound on default `command`): `cargo machete --json <providers.unused_deps.extra_args...> .` (`--offline` is never passed to machete — it has no such flag — only `CARGO_NET_OFFLINE=true` via env.)
4. **Diff coverage** (`diff_base` / `min_diff_coverage`): **no extra subprocess by default** — reuses `files[].segments` from the single `cargo llvm-cov --json` pass in item 1 (or from `--coverage-report` full JSON). Standalone `cargo llvm-cov --lcov [--offline|--frozen] <[cargo].extra_args...> <providers.coverage.extra_args...>` is only used as a fallback (`--no-coverage` / coverage disabled without `--coverage-report`, or custom live coverage JSON lacking non-empty `segments`), using the coverage provider's effective timeout and `command_argv` prefix.

**Timeout implementation & safety:** on Unix every child is spawned with `setsid` (new session/process-group leader via `pre_exec`) with piped stdout/stderr drained concurrently on two background threads (so multi-megabyte JSON/LCOV output never fills a 64 KiB pipe and deadlocks). Rustmetrics polls `try_wait()` every 25 ms against a monotonic `Instant` deadline; on expiry it sends `SIGKILL` to the **entire process group** (`libc::kill(-pgid, SIGKILL)`) so orphaned `rustc`/test/`sleep` grandchildren die too, also calls `child.kill()`, reaps via `child.wait()`, joins the reader threads, and returns `MetricError::Timeout`. That maps to `ExitError::timeout` → exit code **`4`** in `standard` mode (with remediation naming `timeout_secs` and `--timeout`) and **`1`** in `legacy` mode (`--exit-code-mode legacy` or `[exit_codes] mode = "legacy"`). On non-Unix platforms the fallback kills the direct child (`child.kill()`). All spawned provider and diff commands — including `cargo machete` fallback and custom `command_argv` — run through this shared helper, which applies `sanitize_nested_coverage_env` (`RUSTC_WRAPPER`, `CARGO_LLVM_COV`, `LLVM_PROFILE_FILE`, etc. stripped when nested inside coverage) before spawn.

### Strict config and config diagnostics

- Unknown TOML keys are rejected by default, including keys in inline provider tables (`coverage = { ... }`) and sub-tables (`[providers.unused_deps]`). Errors name the bad key and table and suggest the closest valid key via edit distance (for example, `min_line_coverge` → `min_line_coverage`).
- Top-level keys such as `diff_base` or `strict_config` placed *inside* `[thresholds]` or `[providers]` are rejected with an explicit hint to move them above that table.
- `strict_config = false` (top-level in TOML, or `--strict-config=false` on the CLI) ignores unknown fields for one compatibility cycle and prints a deprecation warning to stderr. `--strict-config` overrides a config-level `strict_config = false` and forces strict validation.
- `--check-config [--config <path>]` loads and validates config **without running any subprocesses** (no coverage, git, dead-code, or machete invocations). It prints the resolved config file path (or `<built-in defaults>`) and exits `0`, or exits `2` on error. Use it in CI before running the full gate.
- `--print-effective-config` prints the fully resolved `Config` as canonical TOML with sorted keys to stdout and exits `0`. Its output parses back via `toml::from_str` to an equal `Config`.
- `--config-schema` prints the JSON Schema for `rustmetrics.toml` to stdout and exits `0`; point your editor's TOML plugin at it for key autocomplete and inline validation.

### Coverage `branch` setting and `branch_rate`

`[providers.coverage].branch` defaults to `true` and passes `--branch` to `cargo llvm-cov --json`. Note that `cargo-llvm-cov` (including latest v0.9.4) gates its `--branch` flag behind nightly `-Z coverage-options=branch`: when rustmetrics is running under stable Rust and `cargo llvm-cov` rejects `--branch` for requiring nightly (before tests execute), rustmetrics warns on stderr and re-runs line coverage once without `--branch` so line gates still run and `branch_rate` is reported as unmeasured rather than failing the build or inventing `0.0%` (this counts as one logical coverage pass in `meta.coverage_invocations`). Use a nightly toolchain (`cargo +nightly` or `RUSTUP_TOOLCHAIN=nightly`) to measure real branch rates.

Set `branch = false` to skip branch instrumentation explicitly; when branch counters are absent or `branches.count == 0`, `CoverageSummary.branch_rate` is `null` (`None` in Rust), rendered as `n/a` in Markdown and HTML — never as `0.0%`. `branch_rate: null` means **not measured**, not 0% covered. Setting `min_branch_coverage` while `branch = false` is a config error (exit code `2`): "`min_branch_coverage` is set but `[providers.coverage].branch` is disabled — enable `branch = true`". Setting `min_branch_coverage` with `branch = true` on stable Rust without nightly branch counters also fails closed via a threshold violation (`branch_rate` is `None`), never passes silently.

### Per-crate threshold overrides and workspace mode

Workspace mode is **explicit** in v1: pass `--workspace` (or `-p` / `--exclude`, which imply `--workspace`) so single-crate runs keep their exact existing semantics and output. Pass `CRATE_ROOT` pointing at the workspace root (any directory containing the root `Cargo.toml`).

```toml
[thresholds]
min_line_coverage = 0.80
max_function_lines = 100
max_dead_code_items = 0

[providers.coverage]
enabled = true
branch = true

[[overrides]]
# POSIX manifest-directory glob relative to the workspace root (use "." for a root package):
match = "crates/legacy-*"
min_line_coverage = 0.10   # only listed fields override; unlisted fields inherit root [thresholds]
max_function_lines = 150

[[overrides]]
# Or match one exact Cargo package name (mutually exclusive with match):
package = "payments-core"
min_line_coverage = 0.90
min_diff_coverage = 0.90
```

**`[[overrides]]` rules:**

- **Ordered array of tables, first match wins:** overlapping rules are resolved in TOML document order; the first rule matching a member applies and later matching rules are ignored for that member. There is no implicit specificity sort — put specific rules before broad globs.
- **Matchers:** each entry must set **exactly one** of `match` or `package` (both or neither → config error). `package` compares exact Cargo package names. `match` is a POSIX glob matched against the member's `Cargo.toml` directory relative to the workspace root (`"."` for a root package, e.g. `"crates/core"`, using `/` separators on all platforms): `*` and `?` match within one path segment (never `/`), and a `**` segment crosses directory boundaries. Matching is case-sensitive and uses `runner::glob_match` (the same matcher as `--file-filter`).
- **Only the 8 threshold fields may be overridden:** `min_line_coverage`, `max_function_lines`, `max_dead_code_items`, `min_branch_coverage`, `min_function_coverage`, `max_function_statements`, `max_unused_deps`, and `min_diff_coverage`. Unlisted fields inherit root `[thresholds]` verbatim (a field left unset at root cannot be unset by an override; `None` always means inherit). Provider commands, `branch`, `extra_args`, `timeout_secs`, etc. are **not** per-member overridable — they come from root config. `[[overrides]]` is **not** part of `[thresholds]` and does not alter `PROVIDER_KEYS` or `KNOWN_TABLES`.
- **Validation (before any subprocess):** `match`/`package` must be non-empty strings (after trimming). Rate overrides (`min_line_coverage`, `min_branch_coverage`, `min_function_coverage`, `min_diff_coverage`) must be in `0.0..=1.0`. Setting `min_branch_coverage` in an override while `[providers.coverage].branch = false` is a config error, just like at root. Unknown keys in `[[overrides]]` are rejected in strict mode (default) with a `did you mean` suggestion (e.g. `min_line_covrage` → `min_line_coverage`); non-table array elements or a non-array `overrides` are also clean config errors. All of these fail with exit `2` in `standard` mode (`1` in `legacy` mode) **before spawning `cargo metadata`, coverage, or any other subprocess**, and are also checked by `--check-config`. `--print-effective-config` includes non-empty `[[overrides]]` at the end of canonical TOML so it round-trips back to the identical `Config`. `Config` JSON Schema has `additionalProperties: false` for `OverrideConfig` and does not require `match` or `package` at schema level (the XOR rule is enforced by `Config::validate`).
- **Governance (`[governance]`):** `protected_keys` protects the same root `[thresholds]` gate names against loosening between base and candidate root configs; governance `gate_loosened` violations have `member: null` (omitted from JSON). Per-member overrides themselves are not diffed by `--verify-gates-against` in v1 — review override changes in PR review.

**How workspace execution works:**

1. **Preflight:** if diff coverage is wanted (`--diff-base`, `diff_base` at root or in any `[[overrides]]`, or `min_diff_coverage` set at root or in any `[[overrides]]`), `preflight_diff_base` validates `<base>^{commit}` (and merge-base when applicable) **before** `cargo metadata` or coverage. An invalid ref exits `3` (`standard`) / `1` (`legacy`) — timeout `4`/`1` — with zero `cargo` coverage spawns, even under `--partial-on-error` or `partial_on_error_fail_open = true`.
2. **Enumeration and selection:** `cargo metadata --no-deps --format-version 1` lists packages filtered to `workspace_members` (excludes path dependencies outside the workspace and non-member directory dependencies). Selection applies `-p`/`--package` first (unknown package name → config error exit `2`/`1` naming the package on stderr), then removes `--exclude` names. An empty selection (e.g. excluding every member) is a config error (`2`/`1`).
3. **One shared coverage pass:** rustmetrics runs `cargo llvm-cov --json [--branch] --workspace` **once** for the whole workspace (counted once in `meta.coverage_invocations`, or `0` for `--coverage-report` replay). Top-level `report.coverage` is the aggregate workspace summary. Each member's `members[].coverage` is computed from the segment-derived per-line hit table sliced to files under that member's directory (longest matching member manifest-dir prefix wins, so a root package `"."` never claims files belonging to `crates/foo`). Per-member `line_rate` comes from that line-hit table (`line_rate` = `1.0` when the member has 0 executable lines); in v1 per-member `branch_rate` and `function_rate` are `null` (`None`) — if `min_branch_coverage` or `min_function_coverage` is set (at root or via an override), per-member fail-closed violations fire as documented in [Gate integrity / branch setting](#coverage-branch-setting-and-branch_rate), so leave them unset for members in v1. `--file-filter` narrows top-level `file_coverage` display rows only and never narrows member gates.
4. **Per-member non-coverage providers:** dead code runs `cargo check` **without** `--workspace` (`cargo check --all-targets --message-format=json ...`) in each selected member's directory (isolated target dir `<member>/target/rustmetrics-dead-code`, or `CARGO_TARGET_DIR` if you set it — per-member dirs avoid cross-member build locks when not shared). `function_size` walks each member's directory and `unused_deps` runs `cargo-machete` per member (with the usual direct → `cargo machete` NotFound fallback). All item paths inside `members[]` (and the merged top-level arrays) are lexically normalized (`.`/`..` collapsed, including in absolute paths before stripping the workspace root) and rewritten to workspace-root-relative POSIX paths (e.g. `crates/legacy-adapter/src/lib.rs`). Per-member `dead_code`, `function_sizes`, and `unused_deps` items are kept **only if `belongs_to_member` (longest `manifest_dir` prefix over all workspace members) attributes the normalized path to that member** — so a root `cargo-machete` run scanning the whole workspace never attaches sibling crates' unused deps to the root package, `--exclude`d members never leak unused deps, paths escaping above the workspace root (`../...`) are never claimed by a root package (`manifest_dir = "."`), and `crates/foo` never claims `crates/foo-bar` paths (or `../foo-bar/...` after normalization). Top-level `unused_deps` is deduplicated by `(package_name, manifest_path, name)`. Note this means workspace mode spawns per-member `cargo check` / `cargo machete` processes (plus the single shared coverage pass), not one per metric pass per crate for coverage.
5. **Diff coverage per member:** with segment line hits (live full JSON or `--coverage-report` full JSON) diff coverage for each member is computed from `git diff <base>` inside that member's directory against its sliced line hits — **zero extra coverage passes** (`meta.coverage_invocations == 0` with `--coverage-report`). Standalone LCOV fallback per member is used only when coverage did not produce segments and it is not a summary-only `--coverage-report` (which is a hard `parse_failed`/tool error for diff rather than a hidden re-run). Top-level `report.diff_coverage` is set to the aggregate only when every selected member has `Some(diff_coverage)`.
- **Interaction with `--parallel-providers` and `--jobs`:** workspace mode runs its own orchestration from the top of `Runner::run` and never enters the single-crate `self.providers` loop — so `--parallel-providers` (or `[runner] parallel_providers = true`) **never** triggers an extra global provider pass or a second coverage invocation (`meta.coverage_invocations` stays `1` for live runs). Per-member non-coverage providers intentionally run **sequentially per member** in fixed package order for deterministic `errors`/`violations` ordering. `--jobs N` (`-j N`) is still applied everywhere cargo runs: `CARGO_BUILD_JOBS=N` on `cargo metadata`, the shared `cargo llvm-cov --workspace` pass, per-member `cargo check` dead-code checks, per-member `cargo machete` children, and standalone per-member LCOV diff fallback passes (explicit `-j`/`--jobs` in `command_argv`/`extra_args` still take precedence).

**Report JSON and exit codes in workspace mode:**

- `Report.members` (`[]` omitted via `skip_serializing_if` when empty, so single-crate JSON is unchanged) holds one `MemberReport` per selected member, sorted deterministically by `(name, manifest_dir)`:
  - `name` (package name), `manifest_dir` (`"."` or POSIX relative path like `"crates/legacy-adapter"`), `thresholds` (full effective `Thresholds` snapshot for that member — inheritance plus its first matching override), `coverage` (always present as an object or `null`; `null` only when coverage was disabled/not collected), `dead_code` (array, `[]` when clean), `function_sizes` (omitted when empty), `unused_deps` (omitted when empty), `diff_coverage` (omitted when not computed), `violations` (`ThresholdViolation[]` with that member's violations, `member` set to the package name), and `passed` (`true` iff `violations` is empty and that member had no provider/partial errors and coverage did not fail for it).
  - Every `ThresholdViolation` gains optional `member: Option<String>` (serialized only when `Some`, `null`/absent otherwise and never in schema `required`). In workspace mode top-level `threshold_violations` is the **union** of all `members[].violations` (so each entry carries its `member` field). There is intentionally **no** top-level `passed` boolean — `threshold_violations` + `passed` per member + `errors` are the single source of truth. `Report.required` remains `["crate_root"]` and `MemberReport` has `additionalProperties: false`.
- **Exit codes:** workspace runs reuse the exact same `finish_run` decision logic as single-crate runs: exit `1` in `standard` mode when `threshold_violations` is non-empty (and the full report is still written to stdout or `-o FILE`); `legacy` mode maps every non-zero outcome to `1`. Partial-on-error precedence is unchanged: violations `1` beat timeout `4` (never fail-open) beat tool/parse error `3` (which fails open to `0` with a loud stderr warning only when `partial_on_error_fail_open = true`) beat clean `0`. Partial provider errors carry the member name prefix `[<package>] ...` in their `message`, use `affected_thresholds` derived from that member's **effective** thresholds (so overridden gates are the ones skipped as unevaluated), and mark that member `passed: false`.
- **Reporters:** in workspace mode (`members` non-empty) `markdown`, `html`, and `agent` emit a compact **Per-crate gate summary** table with columns `Crate | Line cov (gate) | Dead code | Size fails | Unused deps | Status` sorted **failing-first** (`Status` is `FAIL` when the member has violations, `PARTIAL` when it has provider errors without violations, otherwise `PASS`; `Size fails` counts `max_function_lines`/`max_function_statements` violations; `Line cov (gate)` shows e.g. `42.9% (>= 10.0%)` or `(no gate)` or `n/a`). Markdown and agent violation lists include the member (`Crate` column / `[member]` tag) only in workspace mode; `agent` prints `Scope: workspace` and its suggested rerun command includes `--workspace` and any `-p`/`--exclude` flags, without dumping source bodies. `sarif` and `junit` emit workspace violations using workspace-relative file paths. When `members` is empty (all single-crate runs), JSON/HTML/Markdown/`agent`/human/`sarif`/`junit` output is **byte-for-byte identical** to builds before this feature.

### Gate integrity (`--verify-gates-against` and `[governance]`, issue #46)

Prevents PRs (human or AI agent) from making red checks green by weakening `rustmetrics.toml` instead of fixing code. When enabled via CLI `--verify-gates-against <REF>` or config `governance.verify_against` (CLI takes precedence), rustmetrics loads the current effective config and reads the base config from git **without checking out or touching the working tree** (`git show <REF>:<repo-relative-path>` after `git rev-parse --show-toplevel`, so monorepo subdirectories resolve relative to the repository root, not CWD).

Before running any coverage/dead-code providers, a pre-flight check validates ref syntax, repo presence, and the base ref commit (bad syntax → exit `2`, missing commit → exit `3` standard / `1` legacy) so failures never waste provider runs. Base config lookup at `<REF>` checks: current config path, `<crate_root>/.rustmetrics.toml`, `<crate_root>/rustmetrics.toml`, repo-root `rustmetrics.toml` / `.rustmetrics.toml`. If none of those exist at base, a fallback looks **only** at old paths with status `D` (deleted) or `R*` (rename source) in `git diff --name-status -M -z <REF> --` (excluding `Cargo.toml`, `.cargo/`, `target/`, `.git/`) that parse at `<REF>` as a valid rustmetrics `Config` with `thresholds`/`providers`/`governance` tables — catching a deleted or moved custom-path base config (e.g. `configs/gate.toml`, `configs/équipe gate.toml`) without false positives when a PR **adds** a new `rustmetrics.toml` (`A` additions and untouched example/fixture TOMLs such as `examples/configs/relaxed.toml` NEVER trigger fallback). Selection is deterministic: a rename pair whose destination matches a candidate config path wins first; otherwise all matching old paths must yield a single distinct config text — if multiple distinct policy configs were deleted/renamed simultaneously (ambiguous), rustmetrics never guesses and uses `Config::default()` (printing a `multiple distinct` note on stderr). Only when no unique deleted/renamed config applies does it fall back to built-in `Config::default()`.

Policy dimensions flagged as loosened (each becomes a `ThresholdViolation` with `threshold = "gate_loosened"`):

- `thresholds.min_*` coverage rates: current `<` base (fractions `0.0..=1.0`).
- `thresholds.max_*` limits: current `>` base. Adding a stricter threshold where base was `None` (`unset`) is **allowed**.
- Deleting an explicit threshold line that base had (including keys with non-`None` serde defaults like `max_function_lines = 100` or `min_line_coverage = 0.80`, which would otherwise silently fall back to defaults). Detail shows `key: base -> unset (effective ...)`.
- `providers.*.enabled`: `true -> false`. Disabling `dead_code.enabled` in either `[providers.dead_code]` or an inline provider table is caught.
- `providers.coverage.branch`: `true -> false` (disables branch measurement).
- `providers.coverage.command` (any change) and `providers.unused_deps.command` (change while `unused_deps` is enabled on either side): prevents silently swapping coverage/tool measurement commands for wrappers that emit fabricated numbers.
- `providers.dead_code.rustflags`: changing flags to include `-A` / `--allow` / `--cap-lints` (or removing the `dead_code` lint flag) is flagged.
- `diff_base` changes are reported on **stderr as informational only**, never as violations.

`protected_keys` semantics (matching the #46 brief):
- **Unset (`None`) OR explicit `protected_keys = []` protects ALL policy keys** (`empty = protect ALL`). A non-empty list restricts protection to ONLY the listed keys (so unlisted keys may be relaxed).
- **Every entry is validated fail-closed** in `Config::validate()`: a typo or unknown entry (e.g. `"min_line_coverge"`, `""`, `"enabled"`) is a config error with a Levenshtein suggestion / valid-key list — exit `2` standard (`1` legacy, via CLI or `[exit_codes].mode`), rejected by `--check-config` and normal runs alike, and **cannot** be masked by `allow_relax = true`.
- Accepted entries: group names `"thresholds"` and `"providers"`; threshold keys in full (`thresholds.min_line_coverage`) or short form (`min_line_coverage`); provider enable keys in full (`providers.dead_code.enabled`) or provider-local form (`dead_code.enabled`); and the specific measurement subkeys `providers.dead_code.rustflags` / `dead_code.rustflags` / `"rustflags"`, `providers.coverage.command` / `coverage.command`, `providers.coverage.branch` / `coverage.branch`, and `providers.unused_deps.command` / `unused_deps.command`.

With `governance.allow_relax = true`, loosenings of valid configs are permitted (logged as a note on stderr, no `gate_loosened` violations emitted). `verify_against` only runs on normal report runs, never for `--check-config` or `--print-effective-config`, and stays completely inert (zero git calls) when unset.

Each `gate_loosened` entry includes `actual` (current numeric value, `0.0` when removed/boolean-off), `limit` (base numeric value, `1.0` for booleans/rustflags/command/branch rules), `file` (repo-relative config path) and `line` (1-based line of the changed key, or section header / `1` fallback) in JSON, plus `detail` with exact `key: base -> current` values and the remediation hint `restore threshold or get explicit maintainer override via governance.allow_relax`. Every report format renders these entries: `json`, `markdown`, `html`, `human`, `agent` (with its own `gate_loosened` fix line naming `governance.allow_relax`), `junit` (`<failure type="gate_loosened">` per loosening), and `sarif`. In SARIF, `gate_loosened` has exactly one explicit `tool.driver.rules` descriptor (`level: "error"`, tag `governance`), each result points to `artifactLocation.uri` = relative POSIX config path (e.g. `rustmetrics.toml`) and `region.startLine` = exact changed-key line, `message.text` carries `detail` with remediation, and `partialFingerprints` (`rustmetrics/v1`) hash the loosened config key rather than its line number — distinct keys get distinct fingerprints that stay stable when lines shift. With `--annotate`, GitHub `::error file=...,line=...::...` annotations are also written to stderr without changing report bytes, and under `--partial-on-error` `gate_loosened` is never marked unevaluated and still drives exit `1` ahead of provider errors, timeouts, or `partial_on_error_fail_open`.

Exit codes for governance:

- `1` — one or more `gate_loosened` threshold violations (also `1` in `legacy` exit-code mode).
- `2` — invalid base ref syntax (empty, leading `-` flag-injection strings such as `--output=...`, or whitespace/control characters; also `1` in `legacy` mode).
- `3` — git/ref failures, e.g. `git` unavailable, not inside a git repo, or base ref commit not found (`--verify-gates-against` never silently skips a missing base ref; maps to `1` in `legacy` mode).

Recommended CI usage — keep the normal summary report and add a PR gate job with full git history so `origin/<base>` exists in checkout:

```bash
# Default PR summary report (all formats; exit 1 on ordinary threshold violations):
rustmetrics . --format markdown --output summary.md

# PR gate-integrity check (use the PR's base branch):
rustmetrics . --verify-gates-against origin/main --format json --output governance.json
# In GitHub Actions with ${{ github.base_ref }}:
# rustmetrics . --verify-gates-against "origin/${{ github.base_ref }}" --format markdown --output summary.md
```

In GitHub Actions, `actions/checkout` **must** set `fetch-depth: 0` (default `fetch-depth: 1` shallow clones omit `origin/main`), or run `git fetch origin` before rustmetrics. Alternatively set `governance.verify_against = "origin/main"` in `rustmetrics.toml`.

### Coverage ratchet (`--update-baseline`, issue #47)

`--update-baseline` is a **mutating flag**: it runs the normal providers to measure coverage, pins requested coverage baseline thresholds in the active config file, prints a concise before → after diff to stdout, and exits `0` (it does not print the normal report or fail on the pre-update coverage threshold violations). Units and rounding math:

- Coverage thresholds in `rustmetrics.toml` are stored as **fractions `0.0..=1.0`** (for example `0.80` = 80%), not `0..100` percentages.
- `--precision N` (default `2`, valid values `2`, `3`, or `4` per #47 brief `<2|3|4>`; anything else — including `0`, `1`, `5`, `6` — exits `2` standard / `1` legacy **before running providers**) is the number of decimal digits **of the stored fraction** to keep. Rounding always **floors** (truncates) downward using exact integer math on decimal digits — never float `(rate * 100.0).floor()` which can mis-floor `0.29` due to binary float representation, and never rounds up.
  - `--precision 2` (default): whole percentage points — measured `0.9352` writes `0.93` (never `0.94`), `0.29` writes `0.29`.
  - `--precision 3` / `--precision 4`: thousandths / ten-thousandths of a fraction — `0.93526` writes `0.935` or `0.9352`.
  - Flooring truncates the exact binary64 (IEEE-754) float's shortest decimal string and **never rounds up**. Converting a percentage via `percent / 100.0` can represent a decimal 1 ULP below its exact value — for example `93.52 / 100.0` is `0.9351999999999999…` in binary64, so `--precision 4` writes `0.9351` (one in the last place lower than `0.9352`). That last-digit effect is intentionally conservative (a pinned gate never exceeds the measured rate); default `--precision 2` (`0.93`) is unaffected for standard 2-decimal percentages.
- `--update-baseline` prints its human before → after diff to stdout and **rejects `--format` values other than `human` (the default) and `-o/--output`** with exit `2` (`1` in `legacy` mode) before spawning providers — stdout is never mixed-format report JSON, and `-o` is never silently ignored.
- Lowering protection: by default it **refuses to lower** an existing gate (effective current value, including the `0.80` default for `min_line_coverage`). On refusal it prints `measured <new> is below current gate <old> ... pass --allow-lower to explicitly lower` to stderr, exits `2` (`1` in `legacy` mode), and leaves the file **byte-for-byte unchanged**. Passing `--allow-lower` permits lowering (still floored downward at `--precision`).
- `--baseline-keys` defaults to `min_line_coverage` only (never silently invents other thresholds). Allowed values: `min_line_coverage`, `min_branch_coverage`, `min_function_coverage`, `min_diff_coverage`. Unknown or empty entries exit `2` **before running providers**. `min_diff_coverage` requires measured diff coverage (configure `diff_base` or pass `--diff-base <REF>`). If a requested metric is unmeasured (e.g. `--no-coverage` passed, branch counters unavailable, or coverage provider fails), the update fails closed (exit `2` for unmeasured metric, exit `3` for provider tool failure; `1` in `legacy` mode) with empty stdout, no leftover temp files, and file bytes 100% unchanged.
- Multi-key updates are **all-or-nothing**: every requested key is validated in memory first (non-numeric existing TOML value, lowering refusal, or unmeasured metric on *any* key aborts the whole update before any write), then verified to parse cleanly as TOML AND as a valid rustmetrics `Config` with each target key set to a float (refusing with exit `2` and untouched bytes otherwise — **never producing invalid duplicate-key TOML**), then written via an exclusive `create_new` temp file + atomic rename in the same directory (preserving file permissions). Key order, leading indentation, inline comments (`min_line_coverage = 0.80 # floor`), CRLF `\r\n` line endings, inline provider tables, string quoting, and all other bytes stay 100% byte-identical — only the numeric value token is replaced (never regex or `toml::to_string` re-serialization). This is implemented in pure Rust stdlib (no new crate dependencies).
- All three valid `thresholds` TOML layouts are supported and never create a duplicate `[thresholds]` table:
  - `[thresholds]` section: replaces the numeric value in place, or inserts into the section body before the next header.
  - Root inline table (`thresholds = { min_line_coverage = 0.80 }` or `thresholds = { ... }` missing the key): replaces inside `{ ... }` or appends `, <key> = <value>` inside the braces (`{}` becomes `{ <key> = <value> }`), leaving comments and surrounding bytes intact.
  - Root dotted keys (`thresholds.max_function_lines = 120` etc.): replaces existing `thresholds.<key>` in place, or inserts a sibling `thresholds.<key> = <value>` line immediately after the last root `thresholds.*` dotted line (never a new `[thresholds]` header).
  - Only when `thresholds` is not present in any form is a new `[thresholds]` section appended at EOF, matching the file's LF/CRLF line-ending style.
- Config file lookup & CWD safety: `--config <path>` (explicit path, may live outside crate root) → `<crate_root>/.rustmetrics.toml` → `<crate_root>/rustmetrics.toml`. **Refuses to write CWD fallback files** (`./rustmetrics.toml` found only via CWD compatibility fallback) or create a guessed new file when no crate-local config exists, without explicit `--config` — exits `2` before spawning providers, so a parent/home/CWD TOML is never clobbered.

**3-step ratchet onboarding workflow** (measure → pin → protect):

```bash
# 1. Measure current coverage (exits 1 on existing gates — expected during onboarding):
rustmetrics . --format markdown --output summary.md

# 2. Pin today's measured line coverage into rustmetrics.toml (floored to 2 decimals):
rustmetrics . --update-baseline

# 3. Protect the ratchet in CI: PRs cannot lower gates below the base branch config:
rustmetrics . --verify-gates-against origin/main --format markdown --output summary.md
# In a GitHub Actions `run:` step use: origin/${{ github.base_ref }}
```

After `--update-baseline` succeeds (exit `0`), re-running `rustmetrics` normally on unchanged code exits `0` because the pinned gate is floored at or below the measured rate.

## CI integration

### GitHub Actions composite action

`action.yml` is a composite action that installs rustmetrics via `scripts/ci/install-action-binary.sh` (prebuilt release tarball for Linux musl x86_64/aarch64, with `require-checksum: "true"` failing closed on a missing or mismatched `.sha256` by default, and a `cargo install` git fallback only when the tarball itself cannot be downloaded; or `version: source` to build the checked-out action source), installs sha256-verified `cargo-llvm-cov` by default on Linux and macOS, optionally installs `cargo-machete`, writes a Markdown `$GITHUB_STEP_SUMMARY`, optionally generates and uploads SARIF to Code Scanning, optionally archives JSON/HTML/SARIF reports as an artifact, and enforces threshold results in a fail-closed `Enforce thresholds` step.

| Action input | Default | Purpose |
| --- | --- | --- |
| `crate-root` | `.` | Path to the Rust crate or workspace root to analyze. |
| `config` | `""` | Optional path to a rustmetrics TOML config file (`--config`). |
| `version` | `v0.2.1` | Release tag to download, or `source` to `cargo build --release --locked` from `github.action_path`. |
| `require-checksum` | `"true"` | Fail installation if the release `.sha256` asset is missing/unreachable or checksum verification fails. `"false"` explicitly installs unverified with a `::warning::` (only for custom forks without checksums). |
| `commit-sha` | `""` | Optional full 40-hex commit SHA used as `--rev <sha>` (instead of mutable `--tag <version>`) when the `cargo install` git fallback runs. Validated before any network call; ignored for `version: source`. |
| `install-llvm-cov` | `"true"` | Install sha256-verified `cargo-llvm-cov` and `llvm-tools-preview` on Linux and macOS (x86_64/aarch64). |
| `install-machete` | `"false"` | Install sha256-verified `cargo-machete` v0.10.1 binary on Linux and macOS (x86_64/aarch64). |
| `diff-base` | `""` | Pass `--diff-base` (e.g. `origin/main`) to compute changed-line coverage. |
| `extra-args` | `""` | Space-separated extra CLI flags, e.g. `--no-coverage` or `--verify-gates-against origin/main`. Split on whitespace only (`read -r -a EXTRA <<< "$RM_EXTRA_ARGS"`): shell quoting inside one flag is **not** supported and `eval` is never used. Inserted before the first `--` separator if present, otherwise appended. |
| `timeout-seconds` | `"600"` | Positive integer seconds budget for the main rustmetrics run via `timeout` (or `gtimeout` on macOS). Non-positive, zero, leading-zero, or non-numeric values fail closed with `exit-code=2` and an `::error::` before running rustmetrics. If neither wrapper exists on PATH, runs unwrapped with a `::warning::`. |
| `annotate` | `"true"` | Emit GitHub inline annotations on stderr without altering stdout/file report bytes. When `"true"`, the action first probes `"$BIN" --help` and auto-skips `--annotate` with a `::notice::` (`installed rustmetrics binary does not support --annotate (older release); skipping inline annotations`) when the installed binary does not advertise it — this applies to both released `v0.2.0` and `v0.2.1` (neither supports `--annotate`). Released `v0.3.0`+ and `version: source` support it. Explicit `annotate: "false"` never passes `--annotate`. |
| `upload-sarif` | `"false"` | Generate SARIF (`Generate SARIF` step always runs when `"true"`) and upload to Code Scanning on non-fork PRs when the SARIF file exists and is non-empty. |
| `sarif-file` | `rustmetrics.sarif` | Path for the generated SARIF file (also listed in the report artifact paths). |
| `upload-report-artifact` | `"false"` | When the main run did not time out, run rustmetrics again for JSON (`$RUNNER_TEMP/rustmetrics-report.json`) and HTML (`$RUNNER_TEMP/rustmetrics-report.html`) outputs and upload them (plus `sarif-file`) with SHA-pinned `actions/upload-artifact` on `success() || failure()` (not cancelled runs), with `if-no-files-found: warn`. Skipped on timeout so a hung command is never re-run. |
| `artifact-name` | `rustmetrics-report` | Artifact name when `upload-report-artifact` is `"true"`. |
| `fail-on-violation` | `"true"` | Fail the job on exit code `1` (threshold/governance violations). When set to `"false"`, **only** exit code `1` is swallowed: exit codes `2` (config/CLI/invalid `timeout-seconds`), `3` (tool/provider/git/governance ref), `4` (timeout), and unexpected codes still fail the job unless `continue-on-tool-error` is `"true"`. |
| `continue-on-tool-error` | `"false"` | Also tolerate non-violation exit codes (`2`, `3`, `4`, and other unexpected non-zero codes). Does not change exit `1` handling (governed by `fail-on-violation`). |

The action always exposes the normalized exit code in the `exit-code` output from `run-metrics`: in standard mode `0` (pass), `1` (threshold or `gate_loosened` violations), `2` (CLI/config error, including invalid `timeout-seconds`), `3` (provider/tool/git failure, including missing governance base ref), and `4` (timeout). The wrapper exit `124` from `timeout`/`gtimeout` is mapped to `4` with an `::error::` message on stderr — note that a child process exiting `124` on its own is indistinguishable from a wrapper timeout and is mapped the same way. When the repo's `rustmetrics.toml` uses `[exit_codes] mode = "legacy"`, rustmetrics itself returns `1` for non-zero failures (action-side timeout `124` mapping and invalid `timeout-seconds` `2` still apply before `Enforce thresholds` runs). `run-metrics` itself always exits `0` (it never trips GitHub's step-level `-e`), and `Enforce thresholds` runs with `if: ${{ always() }}` to fail closed on missing, non-numeric, or out-of-range codes.

`permissions:` and fork-safe SARIF behavior: uploading SARIF to Code Scanning requires `security-events: write` on the calling workflow/job. When `upload-sarif: "true"` on a fork `pull_request`, `Generate SARIF` still produces the SARIF file (and `upload-report-artifact: "true"` can archive it), while the `Upload SARIF to Code Scanning` step is skipped via its `if:` condition and `Notice fork SARIF upload skipped` emits `::notice::Skipping SARIF upload to Code Scanning on fork PR due to token permissions`. If SARIF generation produces no non-empty file, upload is skipped with a `::notice::` notice rather than a `test -s` failure.

> **Action tag note:** the snippet below demonstrates new action inputs/flags landing in `v0.3.0`. Use `@v0.3.0` (or the matching release tag / `@main` containing these changes) once published rather than the already-published `@v0.2.1` tag, whose `action.yml` predates these new inputs.

```yaml
permissions:
  contents: read
  security-events: write

steps:
  - uses: actions/checkout@v7
    with:
      fetch-depth: 0
      persist-credentials: false
  - uses: kevincouton/rustmetrics@v0.2.1
    with:
      diff-base: origin/main
      install-machete: "true"
```

With a `rustmetrics.toml` that sets `min_diff_coverage = 0.80` and `max_unused_deps = 0` (and `[providers.unused_deps] enabled = true`), this gate runs automatically on every PR.

### CI recipes for GitHub, GitLab, Azure, CircleCI, Jenkins, and local hooks

Copy-paste recipes with valid YAML, shallow-clone fetch fixes, merge-queue support, and local hook tiers:

- [GitHub Actions (`docs/ci/github-actions.md`)](docs/ci/github-actions.md) — fork-safe PRs, `merge_group`, concurrency cancellation, and `fail-on-violation` vs tool errors.
- [GitLab CI (`docs/ci/gitlab-ci.md`)](docs/ci/gitlab-ci.md) — MR pipelines, JUnit reports, and explicit target-branch fetch (`GIT_DEPTH`).
- [Azure Pipelines (`docs/ci/azure-pipelines.md`)](docs/ci/azure-pipelines.md) — `PublishTestResults@2` and HTML artifacts.
- [CircleCI (`docs/ci/circleci.md`)](docs/ci/circleci.md) — `store_test_results` and `store_artifacts`.
- [Jenkins (`docs/ci/jenkins.md`)](docs/ci/jenkins.md) — JUnit / `xunit` post-build publishing and credentials-free binary install.
- [Local git hook tiers (`docs/ci/local-hooks.md`)](docs/ci/local-hooks.md) — manual `.git/hooks`, Lefthook, pre-commit framework, and why server-side branch rules are the real enforcement boundary.

JUnit/XML publishing recipes use `--format junit`, which is merged on `main` (use `version: source` or a source build on `main` until `v0.3.0` is tagged; the published `v0.2.1` tag predates `--format junit`, so on that tag use `--format html --output report.html` and exit-code gating as noted in each guide). Runnable scenario crates and an end-to-end runner live in [`examples/README.md`](examples/README.md) (`bash examples/run-all.sh`).

### Minimum Supported Rust Version (MSRV) policy

MSRV is `1.90`, bumped at most in minor releases with a release-note callout; toolchain stable only (no nightly features required).

- Declared via `rust-version = "1.90"` in `Cargo.toml` and verified by the CI `msrv` job (`MSRV (Rust 1.90)` on `ubuntu-latest`), which runs `cargo +1.90 check --workspace --all-targets --locked` so dev-dependency MSRV drift is caught too.
- On stable Rust `clippy::incompatible_msrv` also flags std APIs newer than `rust-version` during `cargo clippy`.
- Branch protection: ruleset `protect-main` currently requires the exact status check contexts `Format, clippy, and tests`, `Self-check via composite action`, and `rustmetrics/self-report`. We recommend adding `MSRV (Rust 1.90)` to the required check contexts so MSRV regressions block merges automatically (owner ruleset change).

### AI coding agents and local git hooks

Official copy-paste instructions and bounded loop scripts keep coding agents fixing Rust quality-gate findings without lowering thresholds or adding `#[allow]` suppressions. Full guide: [`docs/agents/README.md`](docs/agents/README.md).

Verbatim agent config snippets (generated from one source of truth via `python3 scripts/generate_agent_snippets.py`):

- Claude Code: [`docs/agents/snippets/CLAUDE.md.snippet`](docs/agents/snippets/CLAUDE.md.snippet)
- Codex / AGENTS.md-aware agents: [`docs/agents/snippets/AGENTS.md.snippet`](docs/agents/snippets/AGENTS.md.snippet)
- Cursor rule (copy to `.cursor/rules/rustmetrics.mdc`): [`docs/agents/snippets/.cursor/rules/rustmetrics.mdc`](docs/agents/snippets/.cursor/rules/rustmetrics.mdc)

Closed-loop script and two-tier local hooks:

- Bounded agent loop (`0` pass, `1` retry up to `MAX_ITERATIONS` default 3, fail-fast `2`/`3`/`4`, one-line harness status): [`examples/agent-loop.sh`](examples/agent-loop.sh)
- Fast pre-commit gate (`--no-coverage`): [`examples/pre-commit.sh`](examples/pre-commit.sh)
- Full pre-push gate (`--diff-base origin/main`): [`examples/pre-push.sh`](examples/pre-push.sh)
- Lefthook example: [`examples/lefthook.yml`](examples/lefthook.yml) (thin wrappers in `examples/hooks/`)
- pre-commit.com framework hook definitions (`rustmetrics-fast`, `rustmetrics-full` with `language: rust` and `pass_filenames: false`): [`.pre-commit-hooks.yaml`](.pre-commit-hooks.yaml)

See [GitHub Pages `#agents`](https://kevincouton.github.io/rustmetrics/#agents) for copy-button snippets and runnable scenarios in [`examples/README.md`](examples/README.md).

**Version vs. commit provenance:**

- `version: source` builds the local checkout at `github.action_path` (`cargo build --release --locked`), so provenance is the caller's checkout commit (`actions/checkout` SHA/ref).
- A release tag such as `version: v0.2.1` downloads `rustmetrics-<version>-<triple>.tar.gz` and verifies it against `<asset>.sha256` before extracting when `require-checksum: "true"`.
- When no prebuilt asset is available (download fails or target has no triple) and `version` is not `source`, the action runs `cargo install --locked --git https://github.com/kevincouton/rustmetrics` with `--tag <version>` by default. Because git tags can be re-pushed, supply `commit-sha` (a full 40-character hex SHA) to pin the fallback build to an immutable commit via `--rev <commit-sha>`. `commit-sha` applies to the git fallback only — `version: source` always builds the checkout itself.

**Gate-loosening checks (`--verify-gates-against`) in CI:**

Pass the flag via `extra-args` (or set `governance.verify_against` in `rustmetrics.toml`), and check out full history with `fetch-depth: 0` (shallow clones omit `origin/<base>` and fail closed with exit `3`):

> **Action tag note:** the snippet below demonstrates new action inputs/flags landing in `v0.3.0`. Use `@v0.3.0` (or the matching release tag / `@main` containing these changes) once published rather than the already-published `@v0.2.1` tag, whose `action.yml` predates these new inputs.

```yaml
steps:
  - uses: actions/checkout@v7
    with:
      fetch-depth: 0
      persist-credentials: false
  - uses: kevincouton/rustmetrics@v0.2.1
    with:
      install-llvm-cov: "true"
      extra-args: --verify-gates-against origin/${{ github.base_ref }}
```

`governance.allow_relax` is intentionally **config-only** (there is no `--allow-relax` CLI flag and no `allow-relax` action input), so allowing a gate relaxation always requires a tracked, reviewable edit to `rustmetrics.toml` visible in the PR diff. Do **not** run `--update-baseline` in PR CI enforcement: it is a local, mutating developer ratchet command that rewrites `rustmetrics.toml` in place and exits `0` without rendering a gate report.

`.github/workflows/action-smoke.yml` exercises the published action on PRs that touch `action.yml`, `scripts/ci/**`, or the smoke workflow itself via two non-required `ubuntu-latest` jobs: `action-smoke-source` (`version: "source"`) and `action-smoke-release` (pinned `version: "v0.2.1"` release asset with verified `.sha256` and `annotate` omitted so default `"true"` exercises the automatic `--help` capability probe and auto-skip `::notice::` on the older release binary).

### JUnit XML (`--format junit`) and inline annotations (`--annotate`)

`--format junit` emits deterministic JUnit XML (`<testsuites name="rustmetrics">` wrapping a single `<testsuite name="rustmetrics">`, `time="0"`, no timestamps) compatible with GitLab CI `artifacts:reports:junit` and other JUnit readers:

- `<failure message="..." type="...">` for each measured threshold violation (`failures` equals the number of `threshold_violations`), and `<error message="..." type="...">` for each provider error in `errors[]` (`errors` equals `errors.len()`);
- passing `<testcase>` pseudo-cases (`coverage_gate`, `function_size_gate`, `dead_code_gate`, `unused_deps_gate`, `diff_coverage_gate`) **only for gate groups that are actually configured (threshold set + provider enabled) and measured passing** — groups with measured violations emit their individual `<failure>` testcases instead of a group pseudo-case;
- `<skipped/>` pseudo-cases for groups that cannot truthfully report a pass: `<skipped message="gate not configured or provider disabled"/>` for unconfigured/unset or disabled gates (e.g. `diff_coverage_gate` when `min_diff_coverage` is unset), and `<skipped message="unevaluated due to provider failure"/>` for gate groups left unevaluated by a failed provider (`--partial-on-error`); the `tests`/`failures`/`errors`/`skipped` attributes always equal the actual `<testcase>` / child element counts;
- all five XML entities are escaped, XML-1.0-invalid characters (including ANSI `ESC`) are replaced with a space, and line breaks in attributes use character references.

GitLab CI example (use `when: always` so partial/failing reports still upload):

```yaml
rustmetrics:
  stage: test
  script:
    - rustmetrics . --format junit --output rustmetrics-junit.xml
  artifacts:
    when: always
    reports:
      junit: rustmetrics-junit.xml
```

On **free-plan private repositories without GitHub Advanced Security / Code Scanning**, SARIF upload is unavailable, so pass `--annotate` to surface findings as inline workflow commands in the job log and on the PR diff:

```bash
rustmetrics . --format markdown --annotate --output summary.md >> "$GITHUB_STEP_SUMMARY"
```

- Annotations are written to **stderr only** after the report payload is written, so `--output` files, `$GITHUB_STEP_SUMMARY` appends, and stdout JSON/SARIF/JUnit stay byte-for-byte pure. Exit codes are unchanged (including exit `3` on partial runs with `--partial-on-error`, which still annotates provider errors).
- Escaping follows GitHub workflow-command rules: in message data `%` → `%25`, `\r` → `%0D`, `\n` → `%0A`; in property values (`file=`, `title=`) additionally `,` → `%2C` and `:` → `%3A`.
- Levels: `::error` for threshold violations and provider errors, `::warning` for informational `dead_code` / `unused_deps` items, and `file=...,line=...` properties when the finding has a source location (violations without a file use `title=rustmetrics::<threshold>`).
- Output is capped at **10 annotations**; when more findings exist, one trailing `::notice::…and N more findings; see Job Summary / report.html` line reports how many were omitted.

> Composite `action.yml` wiring: `action.yml` exposes the `annotate` input (default `"true"`), which passes `--annotate` in the `run-metrics` `ARGS` array after probing `--help` for support — because annotations go to stderr, the Markdown `$GITHUB_STEP_SUMMARY` written via `--format markdown --output` is unaffected.

### SARIF for GitHub Code Scanning (`--format sarif`)

SARIF 2.1.0 output includes stable `partialFingerprints["rustmetrics/v1"]` (16-hex FNV-1a 64-bit) so GitHub Code Scanning deduplicates alerts across line shifts: code findings hash `ruleId` + relative POSIX `artifactLocation.uri` + function name (excluding line numbers), while `provider_error` results hash `provider_error` + provider + kind + tool + message. When a violation has no matching function entry, the symbol fallback uses a leading config-key prefix from `detail` (for `gate_loosened` like `min_line_coverage: base 0.8 -> current 0.5`, keeping distinct loosened gates in the same `rustmetrics.toml` distinct and line-shift stable), then `line-<line>` for other located findings, then a hash of normalized `detail` for file-wide findings. Every result carries a `locations` region (`startLine >= 1`, `startColumn >= 1`), falling back to `Cargo.toml` line 1 for project-wide violations and provider errors. Threshold/informational severities are `error` for threshold violations and `provider_error`, and `warning` for informational `dead_code` / `unused_deps`. Every rule in `tool.driver.rules` (including dynamically inserted unknown rules such as `gate_loosened`) has a `helpUri` of `https://kevincouton.github.io/rustmetrics/#rules` (the Rules reference table on GitHub Pages has matching `#rule-<id>` anchors). In JSON output, function-size `threshold_violations` now also carry `file` and `line`.

### CI on `kevincouton/rustmetrics` itself

This repository uses both:

1. **GitHub Actions on GitHub-hosted runners** (`.github/workflows/rustmetrics.yml`): a `metrics` job runs the composite action with `version: source` to self-gate the checkout; `test` runs `cargo fmt --check`, `cargo clippy -D warnings`, and `cargo test --workspace` on `ubuntu-latest` plus `python3 scripts/test_docs.py` (preinstalled PyYAML), `bash scripts/test_examples_stub.sh`, real `bash examples/run-all.sh` with `RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1` (fails on any capability skip), a gating `benches/parsers.rs` compile step (`cargo bench --no-run --locked --bench parsers`) and a non-gating `continue-on-error: true` criterion `--quick` pass for informational timings; `test-macos` runs formatting, clippy, and `cargo test --workspace` on `macos-26-intel`; `msrv` runs `cargo +1.90 check --workspace --all-targets --locked` on `ubuntu-latest`; `site` runs `python3 scripts/test_site.py`; `deny` runs `cargo-deny`; `zizmor` audits workflows and `action.yml`. Tag pushes (`v*`) trigger `.github/workflows/release.yml` to build, checksum-verify, and attach all four prebuilt target archives to the GitHub Release. No self-hosted runner is attached.
2. **A nightly systemd timer on `myserver`** (`scripts/ci/self-report-cron.sh` via `scripts/ci/self-report.sh --publish`): runs in a dedicated clone under `flock` with `CARGO_BUILD_JOBS=2`, refreshes `docs/report.json`, `docs/report.html`, badges, and the Pages site, commits them, and posts a GitHub commit status with context `rustmetrics/self-report` pointing to `https://kevincouton.github.io/rustmetrics/report.html`. `docs/badge.json` powers the shields.io endpoint badge.

## Offline and air-gapped CI

Regulated and egress-restricted environments can run rustmetrics with **zero network access during execution**.

**Installation network vs execution network:**

- **Installation needs network** (unless artifacts are mirrored into your internal registry/artifact store): downloading the rustmetrics release tarball and `.sha256` from GitHub Releases (`curl ... https://github.com/...`) or running `cargo install --git ...` (clones from GitHub and fetches dependencies from crates.io), plus installing `cargo-llvm-cov` and (optionally) `cargo-machete`. Composite-action users normally run this install step on a networked build agent **before** moving into the air-gapped runner/network namespace.
- **Execution of rustmetrics makes zero HTTP calls of its own.** It only spawns child tools (`cargo llvm-cov`, `cargo check`, `cargo machete`/`cargo-machete`, and `git diff` for diff coverage). Without `--offline`/`--frozen` those child `cargo` commands can try to update the crates.io index or download missing crates. With pre-installed toolchain + cached dependencies + pre-installed helper tools and `--offline` or `--frozen`, execution requires **no network at all** (verified in tests under `unshare --user --map-root-user --net` with no external network interface up).

**`--offline` / `--frozen` flags and `[cargo]` table:**

- `--offline` passes `--offline` to `cargo llvm-cov` (the single whole-crate `--json` pass, plus `--lcov` diff coverage if the standalone fallback runs) and `cargo check` (dead code), and sets `CARGO_NET_OFFLINE=true` on every spawned cargo/machete child.
- `--frozen` passes `--frozen` (Cargo's shorthand for `--locked` + `--offline`) to `cargo llvm-cov` / `cargo check` and also sets `CARGO_NET_OFFLINE=true` on all children.
- CLI `--offline` and `--frozen` are mutually exclusive (`conflicts_with` → clap usage error exit `2`). In TOML, `[cargo] offline = true` and `frozen = true` together are **valid** and `frozen` supersedes. Effective rule: `frozen = cli.frozen || cfg.cargo.frozen`, `offline = !frozen && (cli.offline || cfg.cargo.offline)` — so when both resolve true only `--frozen` (never both) is passed.
- `[cargo].extra_args` (e.g. `["--locked"]`) is passed to `cargo llvm-cov` / `cargo check` after rustmetrics' subcommand-specific flags (and before any positional `--`, and before provider `extra_args`). Provider `extra_args` and `[cargo].extra_args` before a literal `"--"` never duplicate rustmetrics-owned singleton flags already present before `--` (`--json`, `--summary-only`, `--branch`, `--lcov`, `--workspace`, `--all-targets`, `--message-format=json`, `--offline`, `--frozen`); repeatable flags like `--features`/`--exclude` are left untouched, and items after a literal `"--"` in `extra_args` are appended verbatim. `[cargo].extra_args` and `[cargo]` offline flags are **never** passed to `cargo machete` (machete rejects unknown cargo flags); machete instead relies on `CARGO_NET_OFFLINE=true` plus its own on-disk analysis (note machete uses `cargo metadata` only with `--with-metadata`, which rustmetrics does not pass).

```toml
[cargo]
offline = true
# frozen = true   # alternative: pass --frozen (supersedes offline if both are true)
extra_args = []   # e.g. ["--locked"]
```

**Pre-seeded cargo cache & toolchain checklist for air-gapped runners:**

1. **Rust toolchain:** pre-install the desired `rustup` toolchain (or distro toolchain), `cargo`, `rustc`, and the **`llvm-tools-preview`** rustup component (required by `cargo-llvm-cov`).
2. **Locked dependencies:** commit `Cargo.lock` (and make sure you run with `--frozen` or `--locked` so Cargo never wants to rewrite it).
3. **Crate sources — either vendor directory OR warm cargo registry cache:**
   - *Vendored sources (recommended for reproducible air-gapped builds):* run `cargo vendor vendor` on a networked machine with the same lockfile, copy `vendor/` and `.cargo/config.toml` into the repo/image, and set `[cargo] offline = true` or pass `--offline`. `cargo llvm-cov --offline` and `cargo check --offline` both consume vendored sources normally.
   - *Pre-warmed cargo cache:* run `cargo fetch --locked` (and ideally a warm-up `cargo llvm-cov` + `cargo check --workspace --all-targets` run) on a networked machine using the exact same Rust toolchain version, then carry over `$CARGO_HOME/registry` and `$CARGO_HOME/git` caches (plus prebuilt `target/` cache if desired).
4. **Helper binaries pre-installed:** `cargo-llvm-cov` and (if unused-deps gating is enabled) `cargo-machete` already installed on `PATH` (or in `$CARGO_HOME/bin` — cargo's subcommand lookup finds `cargo-machete` there for the `cargo machete` fallback) and the `rustmetrics` binary itself (the static `x86_64-unknown-linux-musl` / `aarch64-unknown-linux-musl` binaries run on minimal distroless/Alpine images without glibc).
5. **Git history for diff coverage (only if `--diff-base` / `diff_base` is used):** `git diff` against the base ref is purely local, but the base commit/ref must already exist in the local clone (fetch it before disconnecting from the network).

**Vendored Dockerfile example** (Stage 1 has network and does all downloads, including `llvm-tools-preview` and `cargo vendor`; Stage 2 derives `FROM` Stage 1 so the toolchain component and helper binaries are already present, and the **gate run** — not the networked build — is executed with `docker run --network=none`):

Prerequisite: place a prebuilt `rustmetrics` binary at the build context root as `./rustmetrics` (for example `cargo build --release --locked && cp target/release/rustmetrics ./rustmetrics`, or unpack a GitHub release musl binary there). Build with normal network access (`docker build --target gate -t rustmetrics-gate .` — never pass `--network=none` to a build stage that runs `cargo install` or `rustup component add`), then run the gate container with `--network=none`.

```dockerfile
# syntax=docker/dockerfile:1
# Stage 1 — networked: install components/tools, vendor crate sources, write Cargo config.
FROM rust:1.90-bookworm AS vendor
WORKDIR /src
RUN rustup component add llvm-tools-preview
RUN cargo install --locked --version 0.9.4 cargo-llvm-cov && cargo install --locked cargo-machete
COPY Cargo.toml Cargo.lock rustmetrics.toml build.rs ./
COPY src ./src
COPY tests ./tests
# cargo vendor only prints source-replacement config to stdout; write it explicitly so
# offline Cargo uses /vendor-src instead of trying the crates.io index/registry.
RUN mkdir -p /src/.cargo && \
    printf '[source.crates-io]\nreplace-with = "vendored-sources"\n\n[source.vendored-sources]\ndirectory = "/vendor-src"\n' \
      > /src/.cargo/config.toml && \
    cargo vendor --locked /vendor-src

# Stage 2 — offline gate: inherits llvm-tools-preview and cargo-llvm-cov/machete from vendor.
FROM vendor AS gate
WORKDIR /work
COPY --from=vendor /vendor-src /vendor-src
COPY --from=vendor /src/.cargo/config.toml /work/.cargo/config.toml
COPY Cargo.toml Cargo.lock rustmetrics.toml build.rs ./
COPY src ./src
COPY tests ./tests
# Prebuilt rustmetrics binary prepared in the build-context prerequisite step above:
COPY rustmetrics /usr/local/bin/rustmetrics
```

Equivalent Cargo source-replacement config for `.cargo/config.toml` (also written inside Stage 1 above; when vendoring on a host machine instead, run `cargo vendor --locked vendor` and paste the `[source.*]` block it prints):

<!-- Fenced with title=... so tests/config_test.rs (which parses bare ```toml fences as rustmetrics Config) skips this Cargo source-replacement file. -->
```toml title=".cargo/config.toml"
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "/vendor-src"
```

Then in the fully disconnected container run the gate (`docker run --rm --network=none -v "$PWD/out:/out" rustmetrics-gate rustmetrics /work --frozen --format json -o /out/report.json`, after `mkdir -p out` on the host, or use `--offline` instead of `--frozen` when `Cargo.lock` verification is already handled). All crate sources resolve from `/vendor-src` via `/work/.cargo/config.toml` without touching the network. For namespace-level enforcement inside Linux CI runners without containers, `unshare --user --map-root-user --net rustmetrics . --offline` works too (requires unprivileged user namespaces enabled; rustmetrics' own tests skip that probe cleanly with an explicit log when the sandbox forbids `unshare`).

## How dead-code detection works (and its cost)

- Runs `cargo check --workspace --all-targets --message-format=json` with `rustflags` (`-W dead_code` by default) and deduplicates warnings by `(file, line, column, name)`.
- Uses an isolated target directory `target/rustmetrics-dead-code` so changing `RUSTFLAGS` never invalidates your normal `cargo build` / `cargo test` cache.
- Strips inherited `cargo llvm-cov` wrapper variables (`RUSTC_WRAPPER`, `CARGO_LLVM_COV`, `LLVM_PROFILE_FILE`, etc.) when nested inside an outer coverage run — both for dead-code `cargo check`, `cargo-machete`, and diff-coverage `cargo llvm-cov` invocations. Without this, spawning cargo inside an llvm-cov test run can recursively re-invoke the wrapper.
- Uses `cargo llvm-cov --json --summary-only --branch` for whole-crate coverage (when `coverage.branch` is true, the default) so reports stay small while branch counters are measured. When per-file coverage is enabled (`agent`/`llm` default, `--per-file-coverage`, `--uncovered-lines`, or `per_file`/`uncovered_lines` in TOML), rustmetrics drops `--summary-only` and makes a single full `cargo llvm-cov --json` call to get both the summary and `file_coverage`.

## Honest limitations

- **Configured gates fail closed on missing metrics.** If `min_branch_coverage`, `min_function_coverage`, or `min_diff_coverage` is set and the coverage report does not provide that metric, rustmetrics records a threshold violation instead of silently passing. Unset the threshold to opt out. Whole-crate branch rates require branch instrumentation (`[providers.coverage].branch = true`, the default); with `branch = false`, `branch_rate` is `null`/`n/a` and any `min_branch_coverage` threshold is rejected at config load time instead of failing on a fake 0% rate.
- **Diff coverage counts LCOV-instrumented changed lines and runs a second coverage pass.** Whole-crate gates remain the default; enable `min_diff_coverage` when you want changed-line gating and budget the extra `cargo llvm-cov --lcov` runtime. Per-line `DA` sums can differ slightly from cargo-llvm-cov summary totals.
- **No unused-`pub`-API detection.** Rustc's `dead_code` lint does not flag public library items that are reachable in principle. Unused Cargo dependencies are supported only through the optional external `cargo-machete` binary (not bundled).
- **First-run build cost.** Cold runs compile check metadata into `target/rustmetrics-dead-code` and instrumented test binaries for llvm-cov. Subsequent runs are cached. Helper functions used only by tests but not marked `#[cfg(test)]` can still be reported as dead in non-test builds — mark test-only helpers `#[cfg(test)]` to exclude them from production builds.
- **Function size is syntactic.** Lines and statements come from a tree-sitter parse of Rust source files; nested functions are attributed to their enclosing scope by the scanner.

## Frequently asked questions

**How do I migrate from the v0.2 exit-code behavior (all failures exited 1)?**
`v0.3.0` changes exit-code semantics: only threshold violations exit `1`; CLI/config errors now exit `2`, missing or failing tools (including `cargo-machete` absent and `git diff` bad refs) exit `3`, and timeouts exit `4`. Update automation that previously matched `1` for tool errors to follow the new table and stderr `remediation:` hints, or opt into the one-major-version compatibility switch `[exit_codes] mode = "legacy"` in `rustmetrics.toml` (or pass `--exit-code-mode legacy`) to restore `1` for all run failures (clap parse-time usage errors still exit `2`; TOML syntax-broken config files only use legacy via the CLI flag since their file `mode` cannot be parsed). In the composite action, `fail-on-violation: "false"` now swallows **only** exit code `1`; tool/config/timeout errors still fail CI unless you explicitly set `continue-on-tool-error: "true"`.

**How do I get reproducible build/version metadata for a bug report?**
Run `rustmetrics --version` (or `-V`) for the package version, or `rustmetrics --version-json` for a single-line JSON object containing `name`, `version` (Cargo package version), `report_schema_version`, `rust_edition`, `target` (exact Rust target triple from the build), and `features` (enabled Cargo feature names). Both exit `0` and do not read `rustmetrics.toml` or spawn providers. The MSRV floor declared in `Cargo.toml` (`rust-version = "1.90"`) is the highest `rust_version` required by the locked dependencies.

**How do I gate Rust PR coverage on a legacy codebase without blocking everyone?**
Use a ratchet threshold in `rustmetrics.toml`: set `min_line_coverage` to the coverage you measure today (rounded down slightly) and raise it over time as tests improve — or automate pinning with `rustmetrics --update-baseline` (floors downward, refuses to lower without `--allow-lower`, and preserves comments/formatting) and protect PRs against gate edits with `--verify-gates-against origin/${{ github.base_ref }}` (with `fetch-depth: 0` in checkout). For changed lines only, set `min_diff_coverage` (for example `0.80`) and `diff_base = "origin/main"` in `rustmetrics.toml`, or pass `--diff-base origin/main` on the CLI. rustmetrics exits with code 1 when either gate falls short.

**Why run rustmetrics when cargo llvm-cov already reports coverage?**
cargo llvm-cov measures coverage, but does not enforce a combined policy across line/diff coverage, dead code, function size, and unused dependencies or emit GitHub Job Summaries, self-contained HTML, and SARIF out of the box. rustmetrics orchestrates those tools behind one threshold set and one pass/fail exit code.

**How do I add rustmetrics to GitHub Actions CI?**
Use `uses: kevincouton/rustmetrics@v0.2.1` (see above) or run the CLI and append `--format markdown` output to `$GITHUB_STEP_SUMMARY`. Uploading SARIF via Code Scanning requires `security-events: write`. For changed-line PR gates, pass `diff-base` or set `min_diff_coverage` in `rustmetrics.toml`.

**Does rustmetrics find unused Cargo dependencies or unused public functions?**
Unused Cargo dependencies are supported via the optional cargo-machete provider: pass `--unused-deps` or set `providers.unused_deps.enabled = true` and `max_unused_deps = 0` (requires the cargo-machete binary on PATH). Unused public functions in library crates are still not flagged, because rustc's `dead_code` lint treats reachable `pub` API items as used; rustmetrics reliably catches private items unused even across test targets.

**Can I run rustmetrics without GitHub Actions?**
Yes — download the static binary and run it in any CI, pre-push hook, or local shell. `scripts/ci/self-report.sh --publish` publishes reports, refreshes Pages, and posts commit statuses without Actions. This repo runs both GitHub-hosted Actions and a nightly systemd timer on the maintainer's server.

**Is rustmetrics on crates.io, and which platforms are supported?**
crates.io publication is planned but not live yet, so do not rely on `cargo install rustmetrics` until the crate page resolves. Today install a prebuilt binary from GitHub Releases (static musl on Linux x86_64/aarch64, native on macOS Intel/Apple Silicon) or build from source with `cargo install --locked --git https://github.com/kevincouton/rustmetrics --tag v0.2.1` (Linux and macOS). Coverage additionally requires cargo-llvm-cov, and unused-dependency checks require cargo-machete.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo bench --no-run --locked --bench parsers
cargo bench --locked --bench parsers -- --quick  # non-gating criterion parser/serializer benches
scripts/ci/self-report.sh
python3 scripts/test_site.py
```

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
