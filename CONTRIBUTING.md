# Contributing to rustmetrics

Thank you for your interest in contributing! Please read this guide, [`AGENTS.md`](AGENTS.md), and [`RUST_STYLE.md`](RUST_STYLE.md) before opening a pull request. By participating you agree to the [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md).

## Getting started

```bash
git clone https://github.com/kevincouton/rustmetrics.git
cd rustmetrics
cargo test --workspace --locked
```

MSRV is **Rust `1.90`** (stable only; see the MSRV policy in [`README.md`](README.md)). Install `llvm-tools-preview` and `cargo-llvm-cov` for coverage tests, and `cargo-machete` for unused-dependency checks. On Linux install Python 3 (stdlib `tomllib` requires Python 3.11+; PyYAML is needed only for `scripts/test_docs.py`). CI uses `python3` with PyYAML preinstalled on GitHub's `ubuntu-latest` image (no pip step in CI); locally, if PyYAML is missing, install a pinned version (`python3 -m pip install --user pyyaml==6.0.3`, or your distro's `python3-yaml` package).

## Golden verification commands

Run all four before opening or updating a PR (CI runs them on `ubuntu-latest` and the first three on `macos-26-intel`):

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python3 scripts/test_site.py
```

Additional hygiene checks when touching docs, CI YAML, snippets, or examples:

```bash
python3 scripts/generate_agent_snippets.py --check
python3 scripts/test_docs.py          # requires PyYAML (preinstalled on CI ubuntu-latest; locally pyyaml==6.0.3 if missing)
bash scripts/test_examples_stub.sh     # stubbed runner: strict zero-skip, partial-stub skip, fail-closed checks
```

If you have a built debug binary, run `bash examples/run-all.sh` (all scenario capabilities — #40, #47, and #55 — are merged and active in this tree, so scenarios run for real; `SKIP` notes print only on older external binaries lacking those flags. Set `RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1` to fail on any skip — CI always sets it) and the binary self-check `cargo build --locked && ./target/debug/rustmetrics`. See `examples/README.md` for the scenario table and capability-probe behavior.

## Non-negotiable engineering invariants

1. **Functions ≤ 100 lines (`max_function_lines`).** The repository self-gates with `max_function_lines = 100` (enforced by `metrics` / `Self-check via composite action`). Keep functions small and cohesive — including test helpers and Rust tests — and never raise the self-check limit to fit a PR. Never add `#[allow(...)]` to silence dead-code or clippy findings without a documented, reviewed reason (agent instructions explicitly forbid it).
2. **Nested cargo isolation: `sanitize_nested_coverage_env`.** Every spawned `cargo`, `cargo llvm-cov`, or `cargo machete` / `cargo-machete` child command (in production code **and** integration tests) MUST pass through `rustmetrics::providers::sanitize_nested_coverage_env(&mut cmd)` — see `src/providers/mod.rs`. When rustmetrics runs inside an outer `cargo llvm-cov` test run, inherited `RUSTC_WRAPPER`, `CARGO_LLVM_COV`, and `LLVM_PROFILE_FILE` variables cause the child `cargo` to invoke the llvm-cov rustc wrapper recursively (fork-loop CPU load spikes and broken instrumentation). Shell scripts invoking cargo directly must likewise `unset RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER CARGO_LLVM_COV LLVM_PROFILE_FILE`.
3. **Stdout purity.** The report payload goes **only** to stdout (or to `--output <FILE>` when `-o` is passed); progress messages, diagnostics, and warnings go to **stderr**. Never print banners, timings, or logs to stdout in report modes (`json`, `agent`, `sarif`, `junit`, `markdown`), or machine consumers break.
4. **Strict config (unknown-key rejection).** Unknown TOML keys must fail fast so a typo like `min_lien_coverage` never silently disables a gate. Wave A (#36) enforces this in `src/config/strict.rs` via a TOML pre-pass against explicit key/table allowlists (`TOP_LEVEL_KEYS`, table key lists, `KNOWN_TABLES`) with default `strict_config = true` (opt-out via `strict_config = false` in TOML or `--strict-config=false`), plus `#[schemars(deny_unknown_fields)]` for JSON-schema parity. **When adding a config key or table (for example `[[overrides]]`), update BOTH the `src/config/strict.rs` allowlists AND the JSON schema.** Remember TOML nesting rules: top-level keys (`diff_base`) belong **before** `[providers]` or `[thresholds]` tables. Never disable `strict_config` by default or add catch-all flatten maps to silence a config error.
5. **No unnecessary new dependencies.** Before adding or upgrading a crate:
   - Show reverse/duplicate impact with `cargo tree` (e.g. `cargo tree -d` for duplicate versions) in the PR description — justify why stdlib or an existing dep cannot do the job.
   - Confirm `rust-version` compatibility with **MSRV `1.90`** and keep `Cargo.lock` updated via `--locked`-compatible resolution.
   - Pass `cargo deny check` (`deny.toml` licenses, bans, advisories, sources) and `cargo machete` (zero unused deps).
   - Run `cargo +1.90 check --workspace --all-targets --locked` — MSRV bumps are not allowed outside minor releases with a release-note callout and maintainer agreement.
6. **Runnable examples layout.** Every standalone crate in `examples/<name>/` has its own `[workspace]` table in `Cargo.toml` and its executable in `src/main.rs` (never `examples/<name>/main.rs`, which Cargo auto-discovers as a root package example target). Workspace member crates *inside* an example workspace must not have their own `[workspace]`. Do not commit `examples/**/target/` or `examples/*/Cargo.lock` (ignored in `.gitignore`), and document expected exit codes/goldens in `examples/README.md`. Audit `function_size` path skipping when adding new top-level directories, and keep root `.ignore` narrow (`/examples/llm-loop/` directory pattern ONLY): that excludes only `llm-loop`'s intentional unused `itoa` from root `cargo-machete` while other examples stay machete-checked and visible to root `rg`. Note `rg` also skips `examples/llm-loop/` from root unless `--no-ignore` or an explicit `examples/llm-loop` path is passed.
7. **Exit-code and threshold contract.** Configured gates fail closed on missing metrics. Documented exit codes (`0` pass, `1` threshold violations, `2` config/CLI error, `3` tool/git error, `4` timeout in standard mode) must match `src/main.rs` and the snippets generated by `scripts/generate_agent_snippets.py`. Never lower default thresholds to make a test pass.
8. **Licensing & licenses.** `LICENSE-APACHE` and `LICENSE-MIT` are canonical verbatim texts guarded by `tests/license_test.rs` — never edit or paraphrase them.

## Pages regeneration and the nightly self-report bot

GitHub Pages serves `docs/` from `main`. Two different processes update files there — **do not confuse them**:

- **Site template / FAQ changes (`tools/site_template.html`, `tools/generate_site.py`):** edit the generator/template and run `python3 tools/generate_site.py` (requires Python Pillow for `og-image.png`). Commit **only** `tools/` changes and the intended `docs/index.html` diff; if `tools/generate_site.py` rewrites `docs/site-data.json`, `docs/badge.json`, `docs/sitemap.xml`, `docs/robots.txt`, or `docs/og-image.png` from your local `docs/report.json`, revert those to avoid clobbering the nightly measured artifacts (`git checkout -- docs/site-data.json docs/badge.json docs/sitemap.xml docs/robots.txt docs/og-image.png`). Always run `python3 scripts/test_site.py` afterwards.
- **Measured self-report artifacts (`docs/report.json`, `docs/report.html`, `docs/site-data.json`, `docs/badge.json`, `docs/og-image.png`):** generated by `scripts/ci/self-report.sh`. Running `bash scripts/ci/self-report.sh` locally (without `--publish`) runs a full coverage self-check and refreshes local report files for inspection — review or discard the result locally. **Do NOT commit `docs/report.json` or `docs/site-data.json` churn in feature PRs unless the maintainer explicitly asks.** They conflict with every other PR and get overwritten nightly.
- **Nightly bot behavior:** systemd timer `rustmetrics-self-report.timer` on the maintainer server runs `scripts/ci/self-report-cron.sh` in a dedicated clone `/srv/rustmetrics-selfreport` (under `flock`), **hard-resets that clone to `origin/main`**, and runs `scripts/ci/self-report.sh --publish` which commits regenerated `docs/` artifacts and pushes directly to `main` plus a commit status `rustmetrics/self-report`. Never run `--publish` from a PR or manual local checkout, and never touch `/srv/rustmetrics-selfreport`.

## CI expectations

GitHub Actions runs on **GitHub-hosted runners only** (`ubuntu-latest`, plus `macos-26-intel` for the macOS test job — never `macos-latest` while arm64 capacity is constrained, and never attach self-hosted runners):

- `metrics` (`Self-check via composite action`) — composite action self-gate: 0 dead code, 0 functions > 100 lines, 0 unused deps, line coverage above `min_line_coverage`.
- `test` (`Format, clippy, and tests`, on `ubuntu-latest`) — fmt, clippy `-D warnings`, `cargo test --workspace --locked`, `scripts/test_docs.py` (using preinstalled PyYAML, no pip install), `scripts/test_examples_stub.sh`, and real `examples/run-all.sh` with `RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1` (zero skips allowed — #40, #47, and #55 are all merged).
- `test-macos` (`macOS format, clippy, and tests`, on `macos-26-intel`) — fmt, clippy, `cargo test --workspace --locked` on macOS.
- `msrv` (`MSRV (Rust 1.90)`, on `ubuntu-latest`) — `cargo +1.90 check --workspace --all-targets --locked`.
- `site` (`Pages SEO/AEO and asset checks`) — `python3 scripts/test_site.py` (stdlib only).
- `deny` (`Supply-chain policy (cargo-deny)`) — `cargo-deny` against `deny.toml`.
- `zizmor` (`GitHub Actions static audit (zizmor)`) — offline security audit of `.github/workflows/` and `action.yml`. Pin all `uses:` to full commit SHAs, keep `persist-credentials: false`, pin downloads by SHA-256, and never use third-party `pull_request_target` checkout of untrusted code.

Ruleset `protect-main` requires PRs plus exact check contexts `Format, clippy, and tests`, `Self-check via composite action`, and `rustmetrics/self-report` (and we recommend adding `MSRV (Rust 1.90)`). Because the nightly timer posts `rustmetrics/self-report` on `main`, maintainers may merge green PRs via admin bypass when that context is pending on a branch.

## Commit messages and pull requests

Use [Conventional Commits](https://www.conventionalcommits.org/):

- Format: `type(scope): lowercase subject` (types such as `feat`, `fix`, `docs`, `test`, `chore`, `refactor`, `ci`).
- Subject line in **lowercase, ≤ 72 characters**, imperative mood, no trailing period.

Examples: `feat: add junit reporter`, `docs(ci): document gitlab shallow clone fetch`, `fix(diff): hint shallow fetch on missing ref`.

Before submitting a PR, verify the checklist in [`.github/PULL_REQUEST_TEMPLATE.md`](.github/PULL_REQUEST_TEMPLATE.md): tests added/passing, fmt & clippy `--locked` clean, ≤ 100-line functions, README/`docs/agents`/FAQ sync for user-facing flags or exit codes, snippets regenerated via `python3 scripts/generate_agent_snippets.py`, no secrets committed, no `docs/report.json`/`docs/site-data.json` churn, and no threshold weakening. Check [`ROADMAP.md`](ROADMAP.md) before starting large features — owner-gated items (crates.io publishing, macOS runner expansion, billing decisions) are not open for unsolicited implementation PRs.
