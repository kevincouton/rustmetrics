# rustmetrics

[![rustmetrics self-check](https://img.shields.io/endpoint?url=https://kevincouton.github.io/rustmetrics/badge.json)](https://kevincouton.github.io/rustmetrics/report.html)
[![crates.io](https://img.shields.io/crates/v/rustmetrics.svg)](https://crates.io/crates/rustmetrics)
[![Release](https://img.shields.io/badge/release-v0.1.0-f4662b)](https://github.com/kevincouton/rustmetrics/releases/tag/v0.1.0)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](https://github.com/kevincouton/rustmetrics)

**One CI gate for Rust line/branch coverage, dead code, and function size** — combining `cargo llvm-cov`, `rustc` dead-code checks, and tree-sitter function metrics behind a single pass/fail command, with Markdown, self-contained HTML, JSON, and SARIF 2.1.0 reports.

🌐 **Interactive site & live report:** https://kevincouton.github.io/rustmetrics/ · [HTML report](https://kevincouton.github.io/rustmetrics/report.html)

On its own repository, rustmetrics currently measures **92.8% line coverage (1115 / 1202)**, **0 dead-code items**, and **0 functions over 100 lines** — passing all default thresholds.

## Quick install

**From crates.io (recommended):**

```bash
cargo install rustmetrics
```

(Use `cargo install --locked rustmetrics` to pin the packaged `Cargo.lock`.)

**Prebuilt static Linux x86_64 binary (musl — works on glibc and musl distros, no Rust toolchain needed):**

```bash
curl -fsSLO https://github.com/kevincouton/rustmetrics/releases/download/v0.1.0/rustmetrics-0.1.0-x86_64-unknown-linux-musl.tar.gz
tar -xzf rustmetrics-0.1.0-x86_64-unknown-linux-musl.tar.gz rustmetrics
./rustmetrics --help
```

Verify integrity with the published checksum:

```bash
curl -fsSLO https://github.com/kevincouton/rustmetrics/releases/download/v0.1.0/rustmetrics-0.1.0-x86_64-unknown-linux-musl.tar.gz.sha256
sha256sum -c rustmetrics-0.1.0-x86_64-unknown-linux-musl.tar.gz.sha256
```

**From source (any platform with a Rust toolchain):**

```bash
cargo install --locked --git https://github.com/kevincouton/rustmetrics --tag v0.1.0
```

Coverage additionally requires [`cargo-llvm-cov`](https://github.com/taiki-e/cargo-llvm-cov) (`cargo install cargo-llvm-cov` or its prebuilt release) and LLVM tools. Pass `--no-coverage` to skip coverage entirely.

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
| `--no-coverage` | Skip `cargo llvm-cov`. |
| `--no-dead-code` | Skip the dead-code provider. |
| `--no-function-size` | Skip the function-size provider. |

Exit codes: `0` when all configured thresholds pass; `1` on threshold violations or execution errors (error messages go to stderr).

### Output formats

| Format | Use case | Details |
| --- | --- | --- |
| `human` | Terminal runs | Concise text summary. |
| `json` | Tooling & automation | Full `Report` JSON (`crate_root`, `coverage`, `dead_code`, `function_sizes`, `threshold_violations`). |
| `markdown` / `md` | `$GITHUB_STEP_SUMMARY`, PR comments | GFM summary tables, pass/fail status line, top 25 largest functions, pipe-escaped cells. |
| `html` | Hosted Pages reports, artifacts | Single self-contained file (inline CSS + tiny filter JS), all user strings HTML-escaped. |
| `sarif` | GitHub Code Scanning | SARIF 2.1.0 with declared `ruleId`s and file/line/column locations for dead code and function violations. |

## Configuration (`rustmetrics.toml`)

Lookup order:

1. `--config <path>` if given.
2. `<crate_root>/.rustmetrics.toml`, then `<crate_root>/rustmetrics.toml`.
3. `./.rustmetrics.toml` or `./rustmetrics.toml` in the current working directory (compatibility fallback).
4. Built-in defaults.

Partial `[thresholds]` tables are allowed — omitted fields keep defaults.

```toml
[providers]
coverage = { enabled = true, command = "cargo-llvm-cov" }
dead_code = { enabled = true, rustflags = "-W dead_code" }
function_size = { enabled = true }

[thresholds]
min_line_coverage = 0.80
max_function_lines = 100
max_dead_code_items = 0
# Optional gates — disabled (None) unless explicitly set:
min_branch_coverage = 0.60
min_function_coverage = 0.85
max_function_statements = 50
```

## CI integration

### GitHub Actions composite action (for downstream repos)

This repo includes a composite `action.yml` (and `.github/workflows/rustmetrics.yml` as a reference workflow). It downloads the prebuilt musl binary (verifying `.sha256` when present), falls back to `cargo install --git` on other platforms, writes a Markdown Job Summary, and can upload SARIF to Code Scanning.

```yaml
permissions:
  contents: read
  security-events: write # only needed if upload-sarif is "true"

steps:
  - uses: actions/checkout@v4
  - uses: kevincouton/rustmetrics@v0.1.0
    with:
      crate-root: "."
      upload-sarif: "false"
      fail-on-violation: "true"
```

Or wire the binary manually in any workflow:

```bash
set +e
rustmetrics . --format markdown --output summary.md
rc=$?
cat summary.md >> "$GITHUB_STEP_SUMMARY"
exit "$rc"
```

### Self-hosted CI without GitHub Actions (how this repo runs)

GitHub Actions are **intentionally disabled** on `kevincouton/rustmetrics`. On `myserver`, CI runs locally:

```bash
# Generate docs/report.json, docs/report.html, badges, and refresh docs/index.html:
scripts/ci/self-report.sh

# Also commit+push changed report artifacts and post a GitHub commit status on HEAD:
scripts/ci/self-report.sh --publish
```

The commit status uses context `rustmetrics/self-report` and sets `target_url` to `https://kevincouton.github.io/rustmetrics/report.html`, so the status check link on GitHub opens the browsable HTML report. `docs/badge.json` follows the [shields.io endpoint schema](https://shields.io/badges/endpoint-badge) and powers the self-check badge.

## How dead-code detection works (and its cost)

- Runs `cargo check --workspace --all-targets --message-format=json` with `rustflags` (`-W dead_code` by default) and deduplicates warnings by `(file, line, column, name)`.
- Uses an isolated target directory `target/rustmetrics-dead-code` so changing `RUSTFLAGS` never invalidates your normal `cargo build` / `cargo test` cache.
- Strips inherited `cargo llvm-cov` wrapper variables (`RUSTC_WRAPPER`, `CARGO_LLVM_COV`, `LLVM_PROFILE_FILE`, etc.) when nested inside an outer coverage run. **Without this, spawning cargo inside an llvm-cov test run recursively re-invokes the `cargo-llvm-cov` wrapper.** Also skips `instrument-coverage` flags from inherited `RUSTFLAGS`.
- Uses `cargo llvm-cov --json --summary-only` so reports stay small and parse `data[0].totals`.

## Honest limitations

- **Whole-crate gates, not diff coverage.** Thresholds apply to aggregate line/branch/function rates and all functions. For legacy repos, set `min_line_coverage` to your current measured baseline and ratchet it upward over time. Diff coverage is roadmap.
- **No `pub` API or unused-dependency detection.** Rustc's `dead_code` lint does not flag public library items and cannot flag unused Cargo dependencies. Pair rustmetrics with `cargo machete` or `cargo-udeps` for dependencies.
- **First-run build cost.** Cold runs compile check metadata into `target/rustmetrics-dead-code` and instrumented test binaries for llvm-cov. Subsequent runs are cached. Helper functions used only by tests but not marked `#[cfg(test)]` can still be reported as dead in non-test builds — mark test-only helpers `#[cfg(test)]` (idiomatic Rust) to exclude them from production builds.
- **Function size is syntactic.** Lines and statements come from a tree-sitter parse of Rust source files; nested functions are attributed to their enclosing scope by the scanner.

## Frequently asked questions

**How do I gate Rust PR coverage on a legacy codebase without blocking everyone?**
Use a ratchet threshold in `rustmetrics.toml`: set `min_line_coverage` to the coverage you measure today (rounded down slightly) and raise it over time as tests improve. rustmetrics exits 1 below the gate. Diff-only coverage is on the roadmap.

**Why run rustmetrics when cargo llvm-cov already reports coverage?**
cargo llvm-cov measures coverage, but does not enforce a combined policy across coverage, dead code, and function size or emit GitHub Job Summaries, self-contained HTML summaries, and SARIF from one pass/fail command.

**How do I add rustmetrics to GitHub Actions CI?**
Use `uses: kevincouton/rustmetrics@v0.1.0` (see above) or run the CLI and append `--format markdown` output to `$GITHUB_STEP_SUMMARY`. Uploading SARIF via Code Scanning requires `security-events: write`.

**Does rustmetrics find unused Cargo dependencies or unused public functions?**
Not currently. It catches private items unused across `cargo check --workspace --all-targets`. Pair with `cargo machete` / `cargo-udeps` for dependencies.

**Can I run rustmetrics without GitHub Actions?**
Yes — run the static binary in any CI, locally, or use `scripts/ci/self-report.sh --publish` to publish reports and GitHub commit statuses without Actions.

**Is rustmetrics on crates.io, and which platforms are supported?**
Yes — install with `cargo install rustmetrics`. Prebuilt static binary targets Linux x86_64 (musl); crates.io and source builds work on Linux and macOS.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python3 scripts/test_site.py
```

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
