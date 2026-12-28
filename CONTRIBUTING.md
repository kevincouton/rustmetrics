# Contributing to rustmetrics

Thank you for your interest in contributing!

## Getting Started

```bash
git clone https://github.com/kevincouton/rustmetrics.git
cd rustmetrics
cargo test --workspace --locked
```

## Development Workflow

1. Create a feature branch: `git checkout -b feat/my-change` (or `fix/...`).
2. Make your changes (read `AGENTS.md` and `RUST_STYLE.md` first).
3. Ensure local checks pass:
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   cargo test --workspace --locked
   python3 scripts/test_site.py
   ```
4. Commit with a descriptive message and open a pull request against `main`.

## CI Expectations

GitHub Actions is the CI gate on pull requests and `main` (GitHub-hosted runners only; no `act` or local watcher daemon):

- `metrics` — runs the composite action (`version: source`) as a self-gate on the repo itself. Your changes must not introduce dead code, >100-line functions, unused dependencies, or drop line coverage below `min_line_coverage`.
- `test` and `test-macos` — formatting, clippy `-D warnings`, and `cargo test --workspace --locked` on `ubuntu-latest` and `macos-latest`. Branch ruleset `protect-main` requires PRs plus the `Format, clippy, and tests` and `Self-check via composite action` checks.
- `site` — `python3 scripts/test_site.py` validating JSON-LD (`SoftwareApplication`, `SoftwareSourceCode`, `FAQPage`), canonical/OG tags, sitemap XML, and local assets in `docs/`.
- `deny` — `cargo-deny` checks against `deny.toml` (advisories, bans, licenses, sources).
- `zizmor` — GitHub Actions security audit of workflows and `action.yml`.

If you change `tools/generate_site.py` or `tools/site_template.html`, run `python3 tools/generate_site.py` locally (requires Pillow) and commit the updated `docs/` files so the generated site stays in sync with the generator.

## Code Style

- Run `cargo fmt` before committing.
- Keep `cargo clippy --all-targets -- -D warnings` clean.
- Write tests for new behavior; never silently skip configured gates.
- Never modify license text files with paraphrased clauses (`LICENSE-APACHE` must stay verbatim Apache-2.0).
- Update documentation and examples as needed.

## Reporting Issues

Use the issue templates for bug reports and feature requests. Check existing issues and milestones before opening duplicates.
