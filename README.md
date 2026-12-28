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

Exit codes: `0` when all configured thresholds pass; `1` on threshold violations or execution errors (error messages go to stderr).

### Diff coverage (`min_diff_coverage` / `--diff-base`)

Diff coverage compares `git diff --unified=0 <base> -- '*.rs'` (working tree against `<base>`, so uncommitted changes count locally) with per-line `DA` hit records from an LCOV run of `cargo llvm-cov --lcov`:

- Only **changed lines that appear as executable `DA` records** are counted — comments, blank lines, and pure doc lines do not depress the percentage.
- Files not instrumented by coverage (e.g. non-Rust files, or `.rs` files never compiled in the tested targets) contribute 0 lines; an empty executable diff yields a line rate of `1.0` (100%).
- Base ref resolution order: `--diff-base` flag → `diff_base` config key → `GITHUB_BASE_REF` (tries `origin/<ref>` then `<ref>`) → `origin/main` (if it exists) → `main`.
- If `git diff` fails (for example a nonexistent ref), rustmetrics fails with exit code 1 and a clear stderr message — it never silently treats a failed diff as 0 changes.
- **Cost & precision:** diff coverage runs its own `cargo llvm-cov --lcov` pass (so tests run again when enabled). Its per-line `DA` sum can differ slightly from `cargo llvm-cov --json --summary-only` totals because llvm-cov summary aggregation handles macro/region lines differently.

### Unused dependencies (`unused_deps` provider)

Enable with `--unused-deps` or in TOML:

```toml
[providers.unused_deps]
enabled = true
command = "cargo-machete"
```

rustmetrics runs `cargo-machete --json .` inside `CRATE_ROOT`. `cargo-machete` exits with code `1` when it finds unused crates and prints JSON on stdout — rustmetrics accepts that valid JSON result and records each entry as `{ manifest_path, package_name, name }` in the report. Missing binary → clear `tool ... is not installed` error; non-JSON failure → command exit error.

## Configuration (`rustmetrics.toml`)

Lookup order:

1. `--config <path>` if given.
2. `<crate_root>/.rustmetrics.toml`, then `<crate_root>/rustmetrics.toml`.
3. `./.rustmetrics.toml` or `./rustmetrics.toml` in the current working directory (compatibility fallback).
4. Built-in defaults.

Partial `[thresholds]` tables are allowed — omitted fields keep defaults. **TOML syntax rule:** top-level keys like `diff_base` must appear **before** `[providers]` or `[thresholds]`, otherwise TOML nests them inside the preceding table and parsing fails.

```toml
diff_base = "origin/main"  # optional: activates diff coverage by default

[providers]
coverage = { enabled = true, command = "cargo-llvm-cov" }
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
min_branch_coverage = 0.60
min_function_coverage = 0.85
max_function_statements = 50
min_diff_coverage = 0.80
max_unused_deps = 0
```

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
| `fail-on-violation` | `"true"` | Exit non-zero when thresholds fail. |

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

### CI recipes for GitHub, GitLab, Azure, CircleCI, Jenkins, and local hooks

Copy-paste recipes with valid YAML, shallow-clone fetch fixes, merge-queue support, and local hook tiers:

- [GitHub Actions (`docs/ci/github-actions.md`)](docs/ci/github-actions.md) — fork-safe PRs, `merge_group`, concurrency cancellation, and `fail-on-violation` vs tool errors.
- [GitLab CI (`docs/ci/gitlab-ci.md`)](docs/ci/gitlab-ci.md) — MR pipelines, JUnit reports, and explicit target-branch fetch (`GIT_DEPTH`).
- [Azure Pipelines (`docs/ci/azure-pipelines.md`)](docs/ci/azure-pipelines.md) — `PublishTestResults@2` and HTML artifacts.
- [CircleCI (`docs/ci/circleci.md`)](docs/ci/circleci.md) — `store_test_results` and `store_artifacts`.
- [Jenkins (`docs/ci/jenkins.md`)](docs/ci/jenkins.md) — JUnit / `xunit` post-build publishing and credentials-free binary install.
- [Local git hook tiers (`docs/ci/local-hooks.md`)](docs/ci/local-hooks.md) — manual `.git/hooks`, Lefthook, pre-commit framework, and why server-side branch rules are the real enforcement boundary.

Junit/XML publishing recipes reference `--format junit` from issue #45; on `v0.2.1` use `--format html --output report.html` and exit-code gating as noted in each guide. Runnable scenario crates and an end-to-end runner live in [`examples/README.md`](examples/README.md) (`bash examples/run-all.sh`).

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

### CI on `kevincouton/rustmetrics` itself

This repository uses both:

1. **GitHub Actions on GitHub-hosted runners** (`.github/workflows/rustmetrics.yml`): a `metrics` job runs the composite action with `version: source` to self-gate the checkout; `test` runs `cargo fmt --check`, `cargo clippy -D warnings`, and `cargo test --workspace` on `ubuntu-latest` plus `python3 scripts/test_docs.py` (preinstalled PyYAML) and real `bash examples/run-all.sh` with `RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1` (after strict/partial stub verification — fails on any capability skip), `test-macos` runs formatting, clippy, and `cargo test --workspace` on `macos-26-intel`, and `msrv` runs `cargo +1.90 check --workspace --all-targets --locked` on `ubuntu-latest`; `site` runs `python3 scripts/test_site.py`; `deny` runs `cargo-deny`; `zizmor` audits workflows and `action.yml`. Tag pushes (`v*`) trigger `.github/workflows/release.yml` to build, checksum-verify, and attach all four prebuilt target archives to the GitHub Release. No self-hosted runner is attached.
2. **A nightly systemd timer on `myserver`** (`scripts/ci/self-report-cron.sh` via `scripts/ci/self-report.sh --publish`): runs in a dedicated clone under `flock` with `CARGO_BUILD_JOBS=2`, refreshes `docs/report.json`, `docs/report.html`, badges, and the Pages site, commits them, and posts a GitHub commit status with context `rustmetrics/self-report` pointing to `https://kevincouton.github.io/rustmetrics/report.html`. `docs/badge.json` powers the shields.io endpoint badge.

## How dead-code detection works (and its cost)

- Runs `cargo check --workspace --all-targets --message-format=json` with `rustflags` (`-W dead_code` by default) and deduplicates warnings by `(file, line, column, name)`.
- Uses an isolated target directory `target/rustmetrics-dead-code` so changing `RUSTFLAGS` never invalidates your normal `cargo build` / `cargo test` cache.
- Strips inherited `cargo llvm-cov` wrapper variables (`RUSTC_WRAPPER`, `CARGO_LLVM_COV`, `LLVM_PROFILE_FILE`, etc.) when nested inside an outer coverage run — both for dead-code `cargo check`, `cargo-machete`, and diff-coverage `cargo llvm-cov` invocations. Without this, spawning cargo inside an llvm-cov test run can recursively re-invoke the wrapper.
- Uses `cargo llvm-cov --json --summary-only` for whole-crate coverage so reports stay small.

## Honest limitations

- **Configured gates fail closed on missing metrics.** If `min_branch_coverage`, `min_function_coverage`, or `min_diff_coverage` is set and the coverage report does not provide that metric, rustmetrics records a threshold violation instead of silently passing. Unset the threshold to opt out. Note: whole-crate branch rates require branch instrumentation from `cargo llvm-cov` (tracked in issue #38).
- **Diff coverage counts LCOV-instrumented changed lines and runs a second coverage pass.** Whole-crate gates remain the default; enable `min_diff_coverage` when you want changed-line gating and budget the extra `cargo llvm-cov --lcov` runtime. Per-line `DA` sums can differ slightly from cargo-llvm-cov summary totals.
- **No unused-`pub`-API detection.** Rustc's `dead_code` lint does not flag public library items that are reachable in principle. Unused Cargo dependencies are supported only through the optional external `cargo-machete` binary (not bundled).
- **First-run build cost.** Cold runs compile check metadata into `target/rustmetrics-dead-code` and instrumented test binaries for llvm-cov. Subsequent runs are cached. Helper functions used only by tests but not marked `#[cfg(test)]` can still be reported as dead in non-test builds — mark test-only helpers `#[cfg(test)]` to exclude them from production builds.
- **Function size is syntactic.** Lines and statements come from a tree-sitter parse of Rust source files; nested functions are attributed to their enclosing scope by the scanner.

## Frequently asked questions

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
