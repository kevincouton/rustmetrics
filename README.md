# rustmetrics

[![rustmetrics self-check](https://img.shields.io/endpoint?url=https://kevincouton.github.io/rustmetrics/badge.json)](https://kevincouton.github.io/rustmetrics/report.html)
[![Release](https://img.shields.io/badge/release-v0.2.1-f4662b)](https://github.com/kevincouton/rustmetrics/releases/tag/v0.2.1)
[![CI](https://github.com/kevincouton/rustmetrics/actions/workflows/rustmetrics.yml/badge.svg)](https://github.com/kevincouton/rustmetrics/actions/workflows/rustmetrics.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](https://github.com/kevincouton/rustmetrics)

**One CI quality gate for Rust** — line and changed-line (diff) coverage, dead code, function size, and unused Cargo dependencies behind a single pass/fail command, with human, JSON, Markdown, self-contained HTML, and SARIF 2.1.0 reports.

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
| Coverage (whole-crate & diff) | `cargo-llvm-cov` + LLVM tools (`llvm-tools-preview`) | `--no-coverage` (skips whole-crate coverage only; diff coverage also needs coverage) |
| Dead code | `cargo` (built-in) | `--no-dead-code` |
| Function size | Built-in (tree-sitter, no external binary) | `--no-function-size` |
| Unused dependencies (opt-in) | `cargo-machete` on `PATH` | Disabled by default; enable with `--unused-deps` |

## Usage

```bash
rustmetrics [CRATE_ROOT] [OPTIONS]
```

Common flags:

| Flag | Description |
| --- | --- |
| `CRATE_ROOT` | Path to analyze (default: `.`). |
| `-f, --format <FORMAT>` | `human` (default), `json`, `markdown` (`md`), `html`, or `sarif`. Unknown values fail with an error. |
| `-o, --output <FILE>` | Write report to a file instead of stdout. |
| `-c, --config <FILE>` | Explicit TOML config path. |
| `--diff-base <REF>` | Also compute line coverage on changed executable lines vs `<REF>` (see below). |
| `--unused-deps` | Enable unused Cargo dependency detection via `cargo-machete`. |
| `--no-unused-deps` | Skip unused dependency detection even if enabled in config. |
| `--no-coverage` | Skip whole-crate `cargo llvm-cov` (and diff coverage unless `--diff-base` is given). |
| `--no-dead-code` | Skip the dead-code provider. |
| `--no-function-size` | Skip the function-size provider. |
| `--strict-config[=<BOOL>]` | Reject unknown TOML keys (default: `true`; `--strict-config=false` temporarily ignores them with a deprecation warning). |
| `--check-config` | Load and validate config only (zero subprocesses), print the resolved source path, and exit. |
| `--print-effective-config` | Print the fully resolved `Config` as canonical TOML (sorted keys) to stdout and exit. |
| `--config-schema` | Print the JSON Schema for `rustmetrics.toml` to stdout and exit (for editor autocomplete). |
| `--exit-code-mode <MODE>` | Exit-code taxonomy override: `standard` (default) or `legacy` (all non-zero run failures = `1`). Overrides `[exit_codes].mode`. |
| `--verify-gates-against <REF>` | Compare effective gates against `<REF>`'s config via `git show` and fail (exit `1`) on gate loosening (`gate_loosened` violations). Overrides `governance.verify_against`. |
| `--update-baseline` | **Mutating:** measure coverage, pin coverage baselines into the active config file, print a before → after summary to stdout, and exit `0`. |
| `--baseline-keys <LIST>` | Comma-separated coverage keys for `--update-baseline` (default `min_line_coverage`; allowed: `min_line_coverage`, `min_branch_coverage`, `min_function_coverage`, `min_diff_coverage`). |
| `--allow-lower` | Permit `--update-baseline` to lower an existing coverage gate (default refuses and leaves the file unchanged). |
| `--precision <N>` | Decimal places of the stored fraction (`2`, `3`, or `4`; default `2`) floored downward by `--update-baseline` (`2` → whole percentage points such as `0.93`). |
| `--version-json` | Print single-line JSON build metadata (`name`, `version`, `report_schema_version`, `rust_edition`, `target`, `features`) to stdout and exit `0`. |
| `-V, --version` | Print `rustmetrics <version>` and exit `0` (also printed on clap `DisplayVersion`). |

## Exit codes

In the default `standard` mode (`v0.3.0` and later), rustmetrics uses distinct exit codes so humans and LLM agents can tell code failures apart from config or environment failures. Errors and remediation hints go to **stderr**, never stdout.

| Exit code | Meaning | Agent next action |
| --- | --- | --- |
| `0` | All enabled thresholds passed | Stop; report success. |
| `1` | Threshold violation(s) only — report was produced | Read report, edit source/tests, re-run. Never edit thresholds. |
| `2` | CLI argument or TOML config error | Inspect error on stderr (or `--format agent` stderr block once #40 lands), fix invocation/config only after asking human if policy changes. |
| `3` | Provider / external tool failure or missing tool (e.g. `cargo-machete` absent, `cargo llvm-cov` missing, `git diff` bad ref) | Follow the structured remediation hint (install tool or enable explicit skip flag) — do not edit project source. |
| `4` | Timeout exceeded (`timeout_secs` from provider timeout issue) | Re-run with higher timeout or fewer jobs, or report infra bottleneck. |

Clap's own argument parser rejects unknown flags and invalid `--exit-code-mode` values with exit code `2` before config loads. Unsupported `--format` values (for example `--format xml`) are validated in code and also exit `2` in standard mode. Config errors include TOML syntax errors, unknown or misplaced keys, invalid threshold ranges (`*_coverage` outside `0.0..=1.0`), `min_branch_coverage` with `branch = false`, and `diff_base` set while `providers.coverage.enabled = false`. Tool failures (`3`) include missing or non-zero provider binaries, failing `cargo check` / `cargo llvm-cov`, and `git diff` against a nonexistent ref. Fail-closed gates from #27 (for example `min_branch_coverage` set when `branch_rate` is `None`/`n/a`) are threshold violations and exit `1`, because the report was produced.

Precedence rule (also used with `--partial-on-error` when added in Wave B): if any configured threshold failed → exit `1`; otherwise if any provider failed (leaving a configured gate unevaluated) → exit `3` (or `4` for timeout). Rustmetrics never returns `0` when a configured gate could not be evaluated.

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

Note: `--format agent` is implemented in issue #40 and is not supported in this build — running the snippet verbatim today exits `2` (unsupported format). It works as written once #40 lands; today use `rustmetrics . --format markdown --output report.llm.md` (or `--format json`) with the exact same `case "$rc"` block.

### Legacy exit-code mode (`legacy`)

For scripts that still expect every failure to exit `1`, select `legacy` via TOML or `--exit-code-mode legacy` (CLI overrides TOML):

```toml
[exit_codes]
mode = "legacy"
```

In `legacy` mode every non-zero failure from a normal analysis run — threshold violations (`1`), config/CLI/format errors (`2`), provider/tool/git failures (`3`), and timeouts (`4`) — exits with code `1`, and `--check-config` config errors also exit `1` when legacy mode resolves. Precedence is CLI `--exit-code-mode` > config file `[exit_codes].mode` > default `standard`. For config strict-key, serde-type, and validation errors where TOML syntax parses, rustmetrics reads `[exit_codes].mode` best-effort from the raw TOML before full validation, so a file setting `mode = "legacy"` exits `1` unless `--exit-code-mode standard` overrides it on the CLI. Two narrow exceptions: clap's own parse-time errors (such as an unknown flag or `--exit-code-mode bogus`) still exit `2` because clap handles them before config or legacy settings are read, and `--help`/`--version`/`--version-json` still exit `0`. When TOML syntax itself is unparseable (or `exit_codes.mode` is missing/invalid), the file mode cannot be read and a pre-load config error uses `--exit-code-mode` from the CLI if given, otherwise `standard` (exit `2`).

### Diff coverage (`min_diff_coverage` / `--diff-base`)

Diff coverage compares `git diff --unified=0 <base> -- '*.rs'` (working tree against `<base>`, so uncommitted changes count locally) with per-line `DA` hit records from an LCOV run of `cargo llvm-cov --lcov`:

- Only **changed lines that appear as executable `DA` records** are counted — comments, blank lines, and pure doc lines do not depress the percentage.
- Files not instrumented by coverage (e.g. non-Rust files, or `.rs` files never compiled in the tested targets) contribute 0 lines; an empty executable diff yields a line rate of `1.0` (100%).
- Base ref resolution order: `--diff-base` flag → `diff_base` config key → `GITHUB_BASE_REF` (tries `origin/<ref>` then `<ref>`) → `origin/main` (if it exists) → `main`.
- If `git diff` fails (for example a nonexistent ref), rustmetrics fails with exit code `3` (or `1` in `legacy` exit-code mode) and a clear stderr remediation hint — it never silently treats a failed diff as 0 changes, nor mislabels a git error as a code threshold violation.
- **Cost & precision:** diff coverage runs its own `cargo llvm-cov --lcov` pass (so tests run again when enabled). Its per-line `DA` sum can differ slightly from `cargo llvm-cov --json --summary-only` totals because llvm-cov summary aggregation handles macro/region lines differently.

### Unused dependencies (`unused_deps` provider)

Enable with `--unused-deps` or in TOML:

```toml
[providers.unused_deps]
enabled = true
command = "cargo-machete"
```

rustmetrics runs `cargo-machete --json .` inside `CRATE_ROOT`. `cargo-machete` exits with code `1` when it finds unused crates and prints JSON on stdout — rustmetrics accepts that valid JSON result and records each entry as `{ manifest_path, package_name, name }` in the report (and exits `1` if `max_unused_deps` is exceeded). Missing binary or non-JSON failure → tool error (exit code `3` in standard mode) with a remediation hint on stderr.

## Configuration (`rustmetrics.toml`)

Lookup order:

1. `--config <path>` if given.
2. `<crate_root>/.rustmetrics.toml`, then `<crate_root>/rustmetrics.toml`.
3. `./.rustmetrics.toml` or `./rustmetrics.toml` in the current working directory (compatibility fallback).
4. Built-in defaults.

Partial `[thresholds]` tables are allowed — omitted fields keep defaults. **TOML syntax rule:** top-level keys like `diff_base` must appear **before** `[providers]` or `[thresholds]`, otherwise TOML nests them inside the preceding table and parsing fails.

```toml
# strict_config = true  # default: reject unknown TOML keys
diff_base = "origin/main"  # optional: activates diff coverage by default

[providers]
coverage = { enabled = true, command = "cargo-llvm-cov", branch = true }
dead_code = { enabled = true, rustflags = "-W dead_code" }
function_size = { enabled = true }

[providers.unused_deps]
enabled = false
command = "cargo-machete"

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

### Strict config and config diagnostics

- Unknown TOML keys are rejected by default, including keys in inline provider tables (`coverage = { ... }`) and sub-tables (`[providers.unused_deps]`). Errors name the bad key and table and suggest the closest valid key via edit distance (for example, `min_line_coverge` → `min_line_coverage`).
- Top-level keys such as `diff_base` or `strict_config` placed *inside* `[thresholds]` or `[providers]` are rejected with an explicit hint to move them above that table.
- `strict_config = false` (top-level in TOML, or `--strict-config=false` on the CLI) ignores unknown fields for one compatibility cycle and prints a deprecation warning to stderr. `--strict-config` overrides a config-level `strict_config = false` and forces strict validation.
- `--check-config [--config <path>]` loads and validates config **without running any subprocesses** (no coverage, git, dead-code, or machete invocations). It prints the resolved config file path (or `<built-in defaults>`) and exits `0`, or exits `2` on error. Use it in CI before running the full gate.
- `--print-effective-config` prints the fully resolved `Config` as canonical TOML with sorted keys to stdout and exits `0`. Its output parses back via `toml::from_str` to an equal `Config`.
- `--config-schema` prints the JSON Schema for `rustmetrics.toml` to stdout and exits `0`; point your editor's TOML plugin at it for key autocomplete and inline validation.

### Coverage `branch` setting and `branch_rate`

`[providers.coverage].branch` defaults to `true` and passes `--branch` to `cargo llvm-cov --json --summary-only`. Note that `cargo-llvm-cov` (including latest v0.9.4) gates its `--branch` flag behind nightly `-Z coverage-options=branch`: when rustmetrics is running under stable Rust and `cargo llvm-cov` rejects `--branch` for requiring nightly, rustmetrics warns on stderr and re-runs line coverage once without `--branch` so line gates still run and `branch_rate` is reported as unmeasured rather than failing the build or inventing `0.0%`. Use a nightly toolchain (`cargo +nightly` or `RUSTUP_TOOLCHAIN=nightly`) to measure real branch rates.

Set `branch = false` to skip branch instrumentation explicitly; when branch counters are absent or `branches.count == 0`, `CoverageSummary.branch_rate` is `null` (`None` in Rust), rendered as `n/a` in Markdown and HTML — never as `0.0%`. `branch_rate: null` means **not measured**, not 0% covered. Setting `min_branch_coverage` while `branch = false` is a config error (exit code `2`): "`min_branch_coverage` is set but `[providers.coverage].branch` is disabled — enable `branch = true`". Setting `min_branch_coverage` with `branch = true` on stable Rust without nightly branch counters also fails closed via a threshold violation (`branch_rate` is `None`), never passes silently.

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

Each `gate_loosened` entry includes `actual` (current numeric value, `0.0` when removed/boolean-off), `limit` (base numeric value, `1.0` for booleans/rustflags/command/branch rules), `file` (repo-relative config path) and `line` (1-based line of the changed key, or section header / `1` fallback) in JSON, plus `detail` with exact `key: base -> current` values and the remediation hint `restore threshold or get explicit maintainer override via governance.allow_relax`. `json`, `markdown`, `html`, `human`, and `sarif` (`ruleId: "gate_loosened"`) all render these entries (`agent` format arrives separately in #40). SARIF rule-catalog metadata (`B2a-2` dynamic rules) and `file`/`line` physical-location mapping in `src/reporter/sarif.rs` are merged from the SARIF track (integrator verifies `gate_loosened` location + rule descriptor on merged tree).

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

`action.yml` is a composite action that installs rustmetrics (prebuilt binary for the runner platform — Linux musl x86_64/aarch64 or macOS Intel/Apple Silicon — with mandatory `.sha256` verification once the tarball downloads and a `cargo install --git` fallback only when the asset is missing, or `version: source` to build the checkout), installs sha256-verified `cargo-llvm-cov` by default on Linux and macOS, optionally installs `cargo-machete`, writes a Markdown `$GITHUB_STEP_SUMMARY`, optionally uploads SARIF to Code Scanning, and fails on threshold violations.

| Action input | Default | Purpose |
| --- | --- | --- |
| `version` | `v0.2.1` | Release tag to download, or `source` to build from the checked-out repo. |
| `install-llvm-cov` | `"true"` | Install sha256-verified `cargo-llvm-cov` and `llvm-tools-preview` on Linux and macOS (x86_64/aarch64). |
| `install-machete` | `"false"` | Install sha256-verified `cargo-machete` v0.10.1 binary on Linux and macOS (x86_64/aarch64). |
| `diff-base` | `""` | Pass `--diff-base` (e.g. `origin/main`) to compute changed-line coverage. |
| `upload-sarif` | `"false"` | Upload SARIF to Code Scanning (needs `security-events: write`). |
| `fail-on-violation` | `"true"` | Fail the job on exit code `1` (threshold violations). When set to `"false"`, **only** exit code `1` is swallowed: exit codes `2` (config/CLI), `3` (tool/provider/git), `4` (timeout), and unexpected codes still fail the step unless `continue-on-tool-error` is `"true"`. |
| `continue-on-tool-error` | `"false"` | Also tolerate non-violation exit codes (`2`, `3`, `4`, and other unexpected non-zero codes). Does not change exit `1` handling (governed by `fail-on-violation`). |

The action always exposes the raw binary exit code in the `exit-code` step/action output (in standard mode `0`/`1`/`2`/`3`/`4`; `1` for non-zero failures if the repo's `rustmetrics.toml` selects `legacy` mode).

Example PR workflow gating changed-line coverage and unused dependencies:

```yaml
permissions:
  contents: read

steps:
  - uses: actions/checkout@v7
    with:
      fetch-depth: 0
  - uses: kevincouton/rustmetrics@v0.2.1
    with:
      diff-base: origin/main
      install-machete: "true"
```

With a `rustmetrics.toml` that sets `min_diff_coverage = 0.80` and `max_unused_deps = 0` (and `[providers.unused_deps] enabled = true`), this gate runs automatically on every PR.

### CI on `kevincouton/rustmetrics` itself

This repository uses both:

1. **GitHub Actions on GitHub-hosted runners** (`.github/workflows/rustmetrics.yml`): a `metrics` job runs the composite action with `version: source` to self-gate the checkout; `test` runs `cargo fmt --check`, `cargo clippy -D warnings`, and `cargo test --workspace` on `ubuntu-latest` and `macos-latest`; `site` runs `python3 scripts/test_site.py`; `deny` runs `cargo-deny`; `zizmor` audits workflows and `action.yml`. Tag pushes (`v*`) trigger `.github/workflows/release.yml` to build, checksum-verify, and attach all four prebuilt target archives to the GitHub Release. No self-hosted runner is attached.
2. **A nightly systemd timer on `myserver`** (`scripts/ci/self-report-cron.sh` via `scripts/ci/self-report.sh --publish`): runs in a dedicated clone under `flock` with `CARGO_BUILD_JOBS=2`, refreshes `docs/report.json`, `docs/report.html`, badges, and the Pages site, commits them, and posts a GitHub commit status with context `rustmetrics/self-report` pointing to `https://kevincouton.github.io/rustmetrics/report.html`. `docs/badge.json` powers the shields.io endpoint badge.

## How dead-code detection works (and its cost)

- Runs `cargo check --workspace --all-targets --message-format=json` with `rustflags` (`-W dead_code` by default) and deduplicates warnings by `(file, line, column, name)`.
- Uses an isolated target directory `target/rustmetrics-dead-code` so changing `RUSTFLAGS` never invalidates your normal `cargo build` / `cargo test` cache.
- Strips inherited `cargo llvm-cov` wrapper variables (`RUSTC_WRAPPER`, `CARGO_LLVM_COV`, `LLVM_PROFILE_FILE`, etc.) when nested inside an outer coverage run — both for dead-code `cargo check`, `cargo-machete`, and diff-coverage `cargo llvm-cov` invocations. Without this, spawning cargo inside an llvm-cov test run can recursively re-invoke the wrapper.
- Uses `cargo llvm-cov --json --summary-only --branch` for whole-crate coverage (when `coverage.branch` is true, the default) so reports stay small while branch counters are measured.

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
scripts/ci/self-report.sh
python3 scripts/test_site.py
```

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
