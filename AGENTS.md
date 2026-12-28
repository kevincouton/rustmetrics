# Agent Guide for rustmetrics

`rustmetrics` is a Rust CI quality gate aggregating `cargo-llvm-cov` (line and diff coverage), `rustc` dead-code checks, tree-sitter function size, and optional `cargo-machete` unused-dependency checks behind configurable thresholds, with human, JSON, Markdown, HTML, and SARIF 2.1.0 reporters and a composite GitHub Action (`action.yml`).

Rust style house standard: see [RUST_STYLE.md](RUST_STYLE.md) (Google Rust Style Guide; clippy `wildcard_imports`, `uninlined_format_args`, `implicit_clone`, `redundant_field_names`, `ptr_arg` denied in `Cargo.toml`).

## Common Commands

- Format check: `cargo fmt --all -- --check`
- Lint: `cargo clippy --workspace --all-targets --locked -- -D warnings`
- Run all tests: `cargo test --workspace --locked`
- Run one test binary: `cargo test --test runner_test`
- Manual smoke test (no external tools): `cargo run -- --no-coverage --no-dead-code tests/fixtures/minimal_crate`
- Site / SEO / schema checks (stdlib Python 3.11+): `python3 scripts/test_site.py`
- Regenerate Pages from `docs/report.json` (needs Python Pillow for `og-image.png`): `python3 tools/generate_site.py`
- Supply-chain policy: `cargo deny check`
- Workflow/action static audit: `zizmor --no-online-audits .github/workflows/ action.yml`
- Build release tarball + `.sha256`: `bash scripts/release.sh [version] [target-triple]`

## Architecture

- `src/cli.rs` — clap CLI flags (`--format`, `-o/--output`, `--config`, `--diff-base`, `--unused-deps`/`--no-unused-deps`, `--no-coverage`, `--no-dead-code`, `--no-function-size`)
- `src/config.rs` — TOML config loading (`load_for_root` crate_root precedence, defaults for partial `[thresholds]`). Top-level keys like `diff_base` MUST appear BEFORE `[providers]` in TOML.
- `src/model.rs` — shared data types (`Report`, `CoverageSummary`, `DiffCoverage`, `ThresholdViolation`, etc.)
- `src/diff.rs` — LCOV `DA` diff-coverage parsing and `git diff --unified=0 <base>` working-tree diff collection
- `src/providers/`
  - `coverage.rs` — wraps `cargo llvm-cov --json --summary-only`
  - `dead_code.rs` — wraps `cargo check --workspace --all-targets` in isolated `target/rustmetrics-dead-code`
  - `function_size.rs` — tree-sitter line and statement counts (streaming query iterator)
  - `unused_deps.rs` — wraps `cargo-machete` (disabled by default; handles machete exit code 1 JSON output)
  - `sanitize_nested_coverage_env` in `src/providers/mod.rs` — **critical invariant:** strip `RUSTC_WRAPPER`, `CARGO_LLVM_COV`, `LLVM_PROFILE_FILE`, etc. from every spawned cargo/cargo-machete command. Without this, running inside an outer `cargo llvm-cov` recursively spawns the wrapper (caused fork-loop load spikes).
- `src/runner.rs` — orchestrates providers and applies thresholds. **Configured gates fail closed:** when `min_branch_coverage`, `min_function_coverage`, or `min_diff_coverage` is set and the corresponding metric is `None`, a `ThresholdViolation` is emitted rather than passing silently. Whole `coverage == None` (explicit `--no-coverage` opt-out) skips line gates.
- `src/reporter/` — `human`, `json`, `markdown`/`md`, `html` (escaped template), `sarif` (2.1.0); unknown formats error strictly in `lib.rs::run`
- `tests/fixtures/minimal_crate/` — integration test fixture

## Adding a Provider / Reporter

1. Add module under `src/providers/` (or `src/reporter/`), implement `MetricProvider` (or `Reporter`).
2. Add `ProviderOutput` variant (if new metric kind), extend `Report` and `Runner::new` / `Runner::run` / `apply_thresholds`.
3. For reporters, register in `src/reporter/mod.rs::reporter_for` AND `is_supported_format`.
4. Add unit + integration tests and keep self-check green: `max_function_lines = 100`, `min_line_coverage = 0.80` (currently ~94%), `max_dead_code_items = 0`, `max_unused_deps = 0` (no new unused deps!). Any nested cargo invocations in tests MUST NOT run inside an outer `cargo llvm-cov` on a dev box with small RAM.

## Licensing (do not paraphrase license text!)

Dual-licensed `MIT OR Apache-2.0` (`Cargo.toml`). `LICENSE-APACHE` must remain **verbatim canonical** Apache-2.0 text from apache.org and `LICENSE-MIT` standard MIT text. Altered/paraphrased license clauses caused GitHub licensee `NOASSERTION` and invalid terms once; `tests/license_test.rs` guards against regressions.

## CI & Release Policy

- **GitHub Actions is enabled on this repo ONLY, on GitHub-hosted runners** (`ubuntu-latest` and `macos-26-intel`; macOS CI approved by owner 2026-12-28). `macos-26-intel` is used temporarily instead of `macos-latest` because GitHub's arm64 macOS runners (`macos-latest` = macOS 26 arm64) have had a capacity shortage since 2026-11-02 leaving jobs queued indefinitely; revisit after Jan–Feb 2027. Note arm64 binaries cross-built on `macos-26-intel` cannot execute there (Rosetta 2 only translates x86_64 on ARM, not ARM on Intel), so release smoke tests run `--version` only when host arch matches target arch and use `file` otherwise. **Never attach self-hosted runners on `myserver`.**
- `.github/workflows/rustmetrics.yml` jobs:
  - `metrics`: composite action self-check with `version: "source"` and `fail-on-violation: "true"`. Local `uses: ./` is intentional (zizmor `self-repository` ignored inline with comment).
  - `test` (`Format, clippy, and tests` on `ubuntu-latest`) and `test-macos` (`macOS format, clippy, and tests` on `macos-26-intel`) — `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` after installing sha256-verified pinned `cargo-llvm-cov` v0.9.4 and `cargo-machete` v0.10.1. Keep `test` check name `Format, clippy, and tests` exact: ruleset `protect-main` (id 30702981) requires check contexts `Format, clippy, and tests`, `Self-check via composite action`, and `rustmetrics/self-report`, and blocks direct/force pushes to `main` (PR required). Since `rustmetrics/self-report` is normally posted on `main` by the nightly timer, PRs may merge via Admin bypass (`gh pr merge --admin`) once all GitHub Actions checks are green.
  - `site`: `python3 scripts/test_site.py` (stdlib only — no pip install needed).
  - `deny`: `EmbarkStudios/cargo-deny-action` pinned by commit SHA against `deny.toml`.
  - `zizmor`: sha256-pinned zizmor v1.30.1 offline audit of `.github/workflows/` and `action.yml` (must exit 0 findings).
- `.github/workflows/release.yml` on `v*` tags (and `workflow_dispatch` for dry-run builds without release upload): builds `x86_64-unknown-linux-musl` (`ubuntu-latest`), `aarch64-unknown-linux-musl` (`ubuntu-24.04-arm` native arm64 + `musl-tools`), `x86_64-apple-darwin` and `aarch64-apple-darwin` (`macos-26-intel`). Verifies tag == `Cargo.toml` version, builds via `scripts/release.sh`, verifies `.sha256` and arch-matched `--version` smoke test, then a single `publish` job checks all checksums and uploads via gh release --repo "" (publish job intentionally has no actions/checkout; gh release commands must not rely on a local .git dir or --verify-tag). Uploads `rustmetrics-<version>-<target>.tar.gz` (+ `.sha256`) via `gh release upload`. Keep asset layout matching `package.metadata.binstall`.
- All `uses:` references pinned to full commit SHA with version comment; `actions/checkout` with `persist-credentials: false`; third-party binary downloads pinned by version + sha256. `action.yml` avoids `GITHUB_ENV`/`GITHUB_PATH` writes (invokes `$RUNNER_TEMP/rustmetrics-tool/bin/rustmetrics` directly and passes exit code via `GITHUB_OUTPUT` + step `env:`).
- **MSRV rule (`rust-version = "1.90"` in `Cargo.toml`):** never bump MSRV casually. MSRV may rise at most in minor releases with a release-note callout and owner/maintainer agreement, and must stay on stable Rust (no nightly features). CI `msrv` job (`MSRV (Rust 1.90)` on `ubuntu-latest`) runs `cargo +1.90 check --workspace --all-targets --locked` (covers dev-deps too); stable `clippy` lints newer std APIs via `clippy::incompatible_msrv`. If MSRV intentionally changes, update `Cargo.toml` (`rust-version`), the `msrv` job toolchain + README policy text together. Dependency upgrades (e.g. `toml`, `tree-sitter`, `indexmap`) must be checked against 1.90 before merging.
- Standalone crates under `examples/<name>/` must keep their own `Cargo.toml` with an empty `[workspace]` table and `src/main.rs` (never `examples/<name>/main.rs`, which Cargo auto-discovers as a root example target) and never be committed with `target/` or `Cargo.lock`. Root `.ignore` excludes **only** `/examples/llm-loop/` (anchored directory pattern, never `/Cargo.toml` file pattern) from root `cargo-machete` so `llm-loop`'s intentional unused `itoa` never fails root `max_unused_deps = 0` self-gate, while greenfield/brownfield/monorepo stay checked by root machete. `llm-loop` gates its own `unused_deps` in its scenario. Because ripgrep also honors `.ignore`, root `rg` skips `examples/llm-loop/` by default — use `rg --no-ignore` or pass `examples/llm-loop` explicitly to search it. Never broaden `.ignore` to all of `examples/`. Also note `test` job CI runs real `examples/run-all.sh` with `RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1` (fails on ANY Wave B capability skip), uses preinstalled PyYAML on `ubuntu-latest` (no pip step), and keeps PyYAML-only checks out of `cargo test`.

## Composite action notes (`action.yml`)

- Default `version` is the latest release tag (`v0.2.1`); `version: source` builds checkout via `github.action_path`.
- Maps `uname -s`/`uname -m` to `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, `x86_64-apple-darwin`, `aarch64-apple-darwin`.
- Prebuilt rustmetrics `.sha256` check is **mandatory once tarball downloads** (missing/mismatched checksum fails the job). `cargo install --git ... --tag` fallback runs only when prebuilt tarball is unavailable.
- Helper tools (`cargo-llvm-cov`, `cargo-machete`) install sha256-verified prebuilts into `$HOME/.cargo/bin` (already on runner PATH) with `cargo install --locked --version ...` fallback.

## Pages & nightly server self-report

- GitHub Pages serves `main` `/docs` (legacy build, `.nojekyll`).
- `tools/generate_site.py` is the **generator** for `docs/index.html` (incl. JSON-LD `SoftwareApplication`, `SoftwareSourceCode`, `FAQPage`, canonical/OG tags) and `docs/sitemap.xml` / `docs/robots.txt` / `docs/site-data.json` / `docs/badge.json` / `docs/og-image.png`. Edit the generator + `tools/site_template.html`, not only `docs/index.html`.
- Nightly systemd timer `rustmetrics-self-report.timer` on `myserver` runs `scripts/ci/self-report-cron.sh` inside dedicated clone `/srv/rustmetrics-selfreport` (`flock`, `CARGO_BUILD_JOBS=2`, `MemoryMax=4G`). That script hard-resets its clone to `origin/main` and pushes regenerated `docs/` artifacts directly to `main` via `scripts/ci/self-report.sh --publish` (keep its `git add` list complete if adding new `docs/` outputs). Never disturb `/srv/rustmetrics-selfreport` git state manually.

## Retired local CI (removed — do not resurrect)

`rustmetrics-ci.service` watcher unit, `/root/rustmetrics` stale clone, `.actrc`, `scripts/ci/local-ci.sh`, and `scripts/ci/watch.sh` were retired/deleted (owner-approved 2026-12-28). Do not use `act` or local systemd CI watchers for this repo.

## crates.io status

Not published on crates.io yet (issue #28; `README.md` and Pages state this honestly). Deferred publish helper on `myserver`: `/root/rustmetrics-publish-later.sh` (requires owner crates.io API token via hidden prompt; runs `cargo publish --dry-run --locked` first). After any crates.io publish, update README/Pages/`FAQS` and remove "planned" wording.
