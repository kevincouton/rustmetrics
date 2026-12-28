## Summary

<!-- What does this PR change and why? Link the issue it closes (e.g. Closes #NN). -->

Closes #

## Checklist

- [ ] Added or updated tests covering new behavior and failure paths; `cargo test --workspace --locked` passes locally.
- [ ] Ran `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` cleanly (`--locked` everywhere; `Cargo.lock` updated only if intentionally changing deps).
- [ ] Every new or modified function (including test helpers) is ≤ 100 lines (`max_function_lines` self-gate) and no unjustified `#[allow(...)]` suppressions were added.
- [ ] Every spawned `cargo` / `cargo-machete` command (in src and tests) passes through `sanitize_nested_coverage_env`, and stdout carries report payload only (logs on stderr).
- [ ] Docs synced: `README.md`, `docs/` guides, `AGENTS.md` (if workflows/invariants changed), and Pages `FAQS` in `tools/generate_site.py` when user-facing flags, formats, or exit codes changed. Agent snippets regenerated with `python3 scripts/generate_agent_snippets.py` if contract text changed.
- [ ] YAML / hook / snippet / docs checks pass: `python3 scripts/test_docs.py`, `python3 scripts/test_site.py`, and `bash scripts/test_examples_stub.sh` when touching examples.
- [ ] Examples keep `[workspace]` in standalone `Cargo.toml` files and sources in `src/main.rs` (never committed `target/` or `examples/*/Cargo.lock`).
- [ ] MSRV `1.90` respected (`cargo +1.90 check --workspace --all-targets --locked` clean; any new dependency justified with `cargo tree` and passing `cargo deny check`).
- [ ] No secrets, tokens, or private paths committed; no threshold lowering or config `deny_unknown_fields` weakening to make checks pass.
- [ ] No `docs/report.json` / `docs/site-data.json` / nightly self-report churn committed (the nightly self-report bot owns those files).
- [ ] Commit messages follow Conventional Commits (`type(scope): lowercase subject` ≤ 72 chars).
