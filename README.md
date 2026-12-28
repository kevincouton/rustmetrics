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
| Unused dependencies (opt-in) | `cargo-machete` on `PATH` (or `cargo machete` subcommand fallback) | Disabled by default; enable with `--unused-deps` |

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
| `--timeout <SECONDS>` | Global per-provider timeout override in seconds (overrides `timeout_secs` for coverage, dead-code, and unused-deps providers; `0` = no timeout). Timeout exits `4` (`standard`) or `1` (`legacy`). |
| `--offline` | Pass `--offline` to `cargo llvm-cov` / `cargo check` and set `CARGO_NET_OFFLINE=true` on all cargo/machete children. Mutually exclusive with `--frozen` on CLI. |
| `--frozen` | Pass `--frozen` (implies `--locked --offline`) to `cargo llvm-cov` / `cargo check` and set `CARGO_NET_OFFLINE=true` on all cargo/machete children. Mutually exclusive with `--offline` on CLI. |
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
| `4` | Provider or diff-coverage timeout exceeded (`timeout_secs` / `--timeout`) | Re-run with higher `timeout_secs` / `--timeout` or fewer jobs, or investigate a hung test/command (or report infra bottleneck). |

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

rustmetrics runs `cargo-machete --json .` inside `CRATE_ROOT`. If the standalone `cargo-machete` binary is not found (`ErrorKind::NotFound`) and `command` is the default `"cargo-machete"` (with no `command_argv`), rustmetrics retries via Cargo's subcommand resolution as `cargo machete --json .` (useful when machete lives in a non-standard cargo subcommand directory). Both forms run with the same `timeout_secs`, `CARGO_NET_OFFLINE` environment, and nested-coverage env sanitization. `cargo machete` (`cargo-machete`) exits with code `1` when it finds unused crates and prints pure JSON on stdout (progress/warnings go to stderr) — rustmetrics parses stdout strictly with `serde_json::from_str` and records each entry as `{ manifest_path, package_name, name }` in the report (and exits `1` if `max_unused_deps` is exceeded). When both the direct binary and `cargo machete` fallback fail with NotFound (or fallback fails without JSON), the error and remediation mention **both** installing `cargo-machete` (`cargo install --locked cargo-machete`) and skipping via `--no-unused-deps` / `[providers.unused_deps] enabled = false` — a tool error (exit code `3` in standard mode, `1` in `legacy` mode). A timeout on either invocation is **never** treated as missing-binary fallback; it exits with timeout code `4` (`1` in legacy mode).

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
```

### Structured commands (`command`, `command_argv`, `extra_args`) and per-provider timeouts

Each subprocess-spawning provider (`coverage`, `dead_code`, `unused_deps`) accepts these optional keys (never pass anything through a shell — no `sh -c`, no string splitting):

- **`command` (string shorthand):** binary name or path **without arguments** (e.g. `"cargo-llvm-cov"`, `"cargo-machete"`, or an absolute wrapper path). Setting a multi-word string such as `command = "cargo llvm-cov --all-features"` is rejected by `Config::validate()` with a friendly config error (`exit 2` in standard mode, `1` in legacy mode) **before any provider is spawned** — including under `--check-config`: *"`command` must be a binary name/path without arguments; use `extra_args` or `command_argv` to pass arguments"*. Rule on whitespace: **all** whitespace in `command` is rejected unconditionally (pure, deterministic, no filesystem probing); for a binary path that contains spaces, use `command_argv = ["/opt/my tools/cargo-llvm-cov"]` instead. Empty `command = ""` is also rejected.
- **`command_argv` (`Vec<String>`):** structured prefix `[program, args...]` replacing the default program prefix (`["cargo", "llvm-cov"]` for coverage, `["cargo", "check"]` for dead code, `["cargo-machete"]` for unused deps).
  - Mutually exclusive with **non-default `command` overrides**: `command_argv` set together with `command` equal to a value other than the default (`"cargo-llvm-cov"` for coverage, `"cargo-machete"` for unused deps; `dead_code` has no `command` key) fails config validation (exit `2` standard / `1` legacy). Leaving `command` omitted or explicitly equal to its default string is **not** a conflict, so `command_argv` alone always works.
  - Must be non-empty with a non-blank first element (`command_argv = []` or `command_argv = [""]` is rejected with exit `2`).
  - Special equivalence: `command_argv = ["cargo", "llvm-cov", ...]` is treated identically to the cargo subcommand form (cargo flags `[cargo]` apply and `--branch` nightly fallback applies); `["cargo", "machete"]` for unused deps avoids the fallback loop. Other `command_argv` prefixes (e.g. `["/path/to/wrapper.sh"]`) exec that binary directly.
- **`extra_args` (`Vec<String>`):** appended as **discrete argv elements** (an element `"--features foo"` stays a single argument) and never split on spaces or shell-quoted.
- **`timeout_secs` (integer, default `600`):** per-provider timeout in seconds. `0` disables the timeout. The global CLI flag `--timeout <SECONDS>` overrides `timeout_secs` for every spawned provider (coverage, dead-code, unused-deps) and diff-coverage `cargo llvm-cov` when given, including `--timeout 0` to disable.

**Exact argv construction order** (never anything appended after a user-supplied `--` separator):

1. **Coverage, default cargo form** (`command = "cargo-llvm-cov"` or `command_argv` starting with `["cargo", "llvm-cov"]`):
   `cargo llvm-cov --json --summary-only [--branch] [--offline|--frozen] <[cargo].extra_args...> <providers.coverage.extra_args...>`
   (`[--branch]` only when `branch = true`; rustmetrics flags `--json`/`--summary-only`/`--branch` are deduplicated against flags already present in `command_argv`; provider `extra_args` come last.)
   For a **non-cargo custom `command` binary or `command_argv` wrapper**: `<program> <command_argv[1..]...> --json --summary-only [--branch] <providers.coverage.extra_args...>` (cargo-only flags from `[cargo]` are not passed to non-cargo binaries, though `CARGO_NET_OFFLINE` env and timeout/sanitize rules still apply).
2. **Dead code** (`cargo check`):
   `cargo check --workspace --all-targets --message-format=json [--offline|--frozen] <[cargo].extra_args...> <providers.dead_code.extra_args...>` (or `command_argv` prefix in place of `cargo check` when custom).
3. **Unused deps** (machete):
   Direct: `cargo-machete --json <providers.unused_deps.extra_args...> .`
   Fallback (`cargo-machete` spawn NotFound on default `command`): `cargo machete --json <providers.unused_deps.extra_args...> .` (`--offline` is never passed to machete — it has no such flag — only `CARGO_NET_OFFLINE=true` via env.)
4. **Diff coverage** (`diff_base` / `min_diff_coverage`): `cargo llvm-cov --lcov [--offline|--frozen] <[cargo].extra_args...> <providers.coverage.extra_args...>`, using the coverage provider's effective timeout and `command_argv` prefix.

**Timeout implementation & safety:** on Unix every child is spawned with `setsid` (new session/process-group leader via `pre_exec`) with piped stdout/stderr drained concurrently on two background threads (so multi-megabyte JSON/LCOV output never fills a 64 KiB pipe and deadlocks). Rustmetrics polls `try_wait()` every 25 ms against a monotonic `Instant` deadline; on expiry it sends `SIGKILL` to the **entire process group** (`libc::kill(-pgid, SIGKILL)`) so orphaned `rustc`/test/`sleep` grandchildren die too, also calls `child.kill()`, reaps via `child.wait()`, joins the reader threads, and returns `MetricError::Timeout`. That maps to `ExitError::timeout` → exit code **`4`** in `standard` mode (with remediation naming `timeout_secs` and `--timeout`) and **`1`** in `legacy` mode (`--exit-code-mode legacy` or `[exit_codes] mode = "legacy"`). On non-Unix platforms the fallback kills the direct child (`child.kill()`). All spawned provider and diff commands — including `cargo machete` fallback and custom `command_argv` — run through this shared helper, which applies `sanitize_nested_coverage_env` (`RUSTC_WRAPPER`, `CARGO_LLVM_COV`, `LLVM_PROFILE_FILE`, etc. stripped when nested inside coverage) before spawn.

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

### CI on `kevincouton/rustmetrics` itself

This repository uses both:

1. **GitHub Actions on GitHub-hosted runners** (`.github/workflows/rustmetrics.yml`): a `metrics` job runs the composite action with `version: source` to self-gate the checkout; `test` runs `cargo fmt --check`, `cargo clippy -D warnings`, and `cargo test --workspace` on `ubuntu-latest` and `macos-latest`; `site` runs `python3 scripts/test_site.py`; `deny` runs `cargo-deny`; `zizmor` audits workflows and `action.yml`. Tag pushes (`v*`) trigger `.github/workflows/release.yml` to build, checksum-verify, and attach all four prebuilt target archives to the GitHub Release. No self-hosted runner is attached.
2. **A nightly systemd timer on `myserver`** (`scripts/ci/self-report-cron.sh` via `scripts/ci/self-report.sh --publish`): runs in a dedicated clone under `flock` with `CARGO_BUILD_JOBS=2`, refreshes `docs/report.json`, `docs/report.html`, badges, and the Pages site, commits them, and posts a GitHub commit status with context `rustmetrics/self-report` pointing to `https://kevincouton.github.io/rustmetrics/report.html`. `docs/badge.json` powers the shields.io endpoint badge.

## Offline and air-gapped CI

Regulated and egress-restricted environments can run rustmetrics with **zero network access during execution**.

**Installation network vs execution network:**

- **Installation needs network** (unless artifacts are mirrored into your internal registry/artifact store): downloading the rustmetrics release tarball and `.sha256` from GitHub Releases (`curl ... https://github.com/...`) or running `cargo install --git ...` (clones from GitHub and fetches dependencies from crates.io), plus installing `cargo-llvm-cov` and (optionally) `cargo-machete`. Composite-action users normally run this install step on a networked build agent **before** moving into the air-gapped runner/network namespace.
- **Execution of rustmetrics makes zero HTTP calls of its own.** It only spawns child tools (`cargo llvm-cov`, `cargo check`, `cargo machete`/`cargo-machete`, and `git diff` for diff coverage). Without `--offline`/`--frozen` those child `cargo` commands can try to update the crates.io index or download missing crates. With pre-installed toolchain + cached dependencies + pre-installed helper tools and `--offline` or `--frozen`, execution requires **no network at all** (verified in tests under `unshare --user --map-root-user --net` with no external network interface up).

**`--offline` / `--frozen` flags and `[cargo]` table:**

- `--offline` passes `--offline` to `cargo llvm-cov` (whole-crate and `--lcov` diff coverage) and `cargo check` (dead code), and sets `CARGO_NET_OFFLINE=true` on every spawned cargo/machete child.
- `--frozen` passes `--frozen` (Cargo's shorthand for `--locked` + `--offline`) to `cargo llvm-cov` / `cargo check` and also sets `CARGO_NET_OFFLINE=true` on all children.
- CLI `--offline` and `--frozen` are mutually exclusive (`conflicts_with` → clap usage error exit `2`). In TOML, `[cargo] offline = true` and `frozen = true` together are **valid** and `frozen` supersedes. Effective rule: `frozen = cli.frozen || cfg.cargo.frozen`, `offline = !frozen && (cli.offline || cfg.cargo.offline)` — so when both resolve true only `--frozen` (never both) is passed.
- `[cargo].extra_args` (e.g. `["--locked"]`) is passed to `cargo llvm-cov` / `cargo check` after rustmetrics' subcommand-specific flags (and before any positional `--`, and before provider `extra_args`). Provider `extra_args` and `[cargo].extra_args` never duplicate rustmetrics-owned singleton flags already present before `--` (`--json`, `--summary-only`, `--branch`, `--lcov`, `--workspace`, `--all-targets`, `--message-format=json`, `--offline`, `--frozen`); repeatable flags like `--features`/`--exclude` are left untouched. `[cargo].extra_args` and `[cargo]` offline flags are **never** passed to `cargo machete` (machete rejects unknown cargo flags); machete instead relies on `CARGO_NET_OFFLINE=true` plus its own on-disk analysis (note machete uses `cargo metadata` only with `--with-metadata`, which rustmetrics does not pass).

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
