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
| `-f, --format <FORMAT>` | `human` (default), `json`, `junit`, `markdown` (`md`), `html`, or `sarif`. Unknown values fail with an error. |
| `-o, --output <FILE>` | Write report to a file instead of stdout. |
| `-c, --config <FILE>` | Explicit TOML config path. |
| `--diff-base <REF>` | Also compute line coverage on changed executable lines vs `<REF>` (see below). |
| `--unused-deps` | Enable unused Cargo dependency detection via `cargo-machete`. |
| `--no-unused-deps` | Skip unused dependency detection even if enabled in config. |
| `--no-coverage` | Skip whole-crate `cargo llvm-cov` (and diff coverage unless `--diff-base` is given). |
| `--no-dead-code` | Skip the dead-code provider. |
| `--no-function-size` | Skip the function-size provider. |
| `--strict-config[=<BOOL>]` | Reject unknown TOML keys (default: `true`; `--strict-config=false` temporarily ignores them with a deprecation warning). |
| `--partial-on-error` | Keep running other providers when one fails and emit partial results plus `errors[]` (default: off / fail-fast exit `3`). Enables `[runner].partial_on_error` (CLI flag wins over `partial_on_error = false` in file). |
| `--annotate` | Also emit GitHub Actions workflow commands (`::error`, `::warning`, `::notice`) to **stderr only** after the report is written (stdout and `-o FILE` stay pure). Off by default. |
| `--color <WHEN>` | Colorize `human` output: `auto` (default: TTY stdout and `NO_COLOR` unset or empty), `always`, or `never`. Machine formats (`json`, `sarif`, `junit`, `markdown`, `html`) and `-o FILE` never receive ANSI codes. |
| `--check-config` | Load and validate config only (zero subprocesses), print the resolved source path, and exit. |
| `--print-effective-config` | Print the fully resolved `Config` as canonical TOML (sorted keys) to stdout and exit. |
| `--config-schema` | Print the JSON Schema for `rustmetrics.toml` to stdout and exit (for editor autocomplete). |
| `--exit-code-mode <MODE>` | Exit-code taxonomy override: `standard` (default) or `legacy` (all non-zero run failures = `1`). Overrides `[exit_codes].mode`. |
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

Precedence rule for provider failures: if any configured threshold failed (including fail-closed gates on metrics that **were** measured, such as `branch_rate: None`) → exit `1`; otherwise if any provider failed (leaving a configured gate unevaluated) → exit `3` (or `4` for timeout). Rustmetrics never returns `0` when a configured gate could not be evaluated, unless the loud opt-in `partial_on_error_fail_open = true` is explicitly configured (see below).

### Partial results on provider failure (`--partial-on-error`)

By default (`partial_on_error = false`), rustmetrics is **fail-fast**: the first failing provider (or failing diff-coverage `git` / `cargo llvm-cov` command) aborts the run with exit `3` and actionable `remediation:` text on stderr, with no report emitted.

With `--partial-on-error` (or `[runner] partial_on_error = true` in TOML), a failing provider does not block the remaining providers. Rustmetrics:

- records a structured `ProviderErrorInfo` object in `Report.errors` (JSON key `errors`, omitted entirely from JSON when empty), with fields `provider` (`coverage`, `dead_code`, `function_size`, `unused_deps`), `kind`, `tool`, `message`, `remediation`, and `affected_thresholds`;
- `kind` vocabulary: `"tool_not_found"` (binary missing on PATH / nonexistent command), `"execution_failed"` (non-zero exit / spawn error / diff git failure), `"parse_failed"` (unparseable tool output), and `"timeout"` (reserved for provider timeouts; exits `4`). `CommandExit` messages include the **last 20 lines of stderr** bounded to **≤ 2000 characters** so huge compiler logs never flood LLM context;
- `affected_thresholds` lists **only the thresholds configured in `[thresholds]`** that depend on the failed provider (for example `max_unused_deps` for a failed `unused_deps` run, or `min_line_coverage` / `min_branch_coverage` / `min_function_coverage` for a failed `coverage` run). Diff-coverage collection failures list `min_diff_coverage`;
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

> Composite `action.yml` wiring: an `annotate` input on the composite action is intentionally deferred to **#51 / B2b-2** and is **not** wired on this branch. B2b-2 should pass `--annotate` in the `run-metrics` `ARGS` array (recommended default `"true"`) — because annotations go to stderr, the Markdown `$GITHUB_STEP_SUMMARY` written via `--format markdown --output` is unaffected.

### SARIF for GitHub Code Scanning (`--format sarif`)

SARIF 2.1.0 output includes stable `partialFingerprints["rustmetrics/v1"]` (16-hex FNV-1a 64-bit) so GitHub Code Scanning deduplicates alerts across line shifts: code findings hash `ruleId` + relative POSIX `artifactLocation.uri` + function name (excluding line numbers), while `provider_error` results hash `provider_error` + provider + kind + tool + message. When a violation has no matching function entry, the symbol fallback uses a leading config-key prefix from `detail` (for `gate_loosened` like `min_line_coverage: base 0.8 -> current 0.5`, keeping distinct loosened gates in the same `rustmetrics.toml` distinct and line-shift stable), then `line-<line>` for other located findings, then a hash of normalized `detail` for file-wide findings. Every result carries a `locations` region (`startLine >= 1`, `startColumn >= 1`), falling back to `Cargo.toml` line 1 for project-wide violations and provider errors. Threshold/informational severities are `error` for threshold violations and `provider_error`, and `warning` for informational `dead_code` / `unused_deps`. Every rule in `tool.driver.rules` (including dynamically inserted unknown rules such as `gate_loosened`) has a `helpUri` of `https://kevincouton.github.io/rustmetrics/#rules` (the Rules reference table on GitHub Pages has matching `#rule-<id>` anchors). In JSON output, function-size `threshold_violations` now also carry `file` and `line`.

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
Use a ratchet threshold in `rustmetrics.toml`: set `min_line_coverage` to the coverage you measure today (rounded down slightly) and raise it over time as tests improve. For changed lines only, set `min_diff_coverage` (for example `0.80`) and `diff_base = "origin/main"` in `rustmetrics.toml`, or pass `--diff-base origin/main` on the CLI. rustmetrics exits with code 1 when either gate falls short.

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
