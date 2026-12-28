# rustmetrics for coding agents (Claude Code, Codex, Cursor, custom harnesses)

This directory contains official, copy-paste agent instructions and tested shell scripts so coding agents fix Rust quality-gate findings **without weakening thresholds or adding `#[allow]` suppressions**.

Requires a `rustmetrics` build with `--format agent` (issue #40, merged on `main`) and standard exit codes `0/1/2/3/4` (issue #37, merged on `main`) for the full closed loop. Both are merged on `main` in the `v0.3.0` milestone line; on older builds (such as the published `v0.2.1` tag) use `--format markdown --output report.md` and expect exit `1` on both violations and execution errors.

## Verbatim snippets

All snippets are generated from a single source of truth by `python3 scripts/generate_agent_snippets.py` (CI runs `--check` via `scripts/test_docs.py`):

- [`snippets/CLAUDE.md.snippet`](snippets/CLAUDE.md.snippet) — paste or append into your project's `CLAUDE.md` (`cat docs/agents/snippets/CLAUDE.md.snippet >> CLAUDE.md`).
- [`snippets/AGENTS.md.snippet`](snippets/AGENTS.md.snippet) — paste or append into your project's `AGENTS.md` (Codex and other AGENTS.md-aware agents).
- [`snippets/.cursor/rules/rustmetrics.mdc`](snippets/.cursor/rules/rustmetrics.mdc) — copy to `<your-project>/.cursor/rules/rustmetrics.mdc` (`mkdir -p .cursor/rules && cp ... .cursor/rules/rustmetrics.mdc`). Frontmatter sets `description`, `globs: ["**/*.rs"]`, `alwaysApply: false` so the rule activates on Rust file edits.

Canonical contract block:

<!-- begin canonical-contract -->
```markdown
## Rust quality gate (rustmetrics)
- Verify changes with: `rustmetrics . --format agent --diff-base origin/main` (requires `cargo-llvm-cov`; add `--no-coverage` only for quick iteration).
- Exit codes: 0 = pass; 1 = threshold violations (edit code/tests and re-run); 2 = config/CLI error; 3 = missing/broken external tool; 4 = timeout.
- Never lower thresholds in `rustmetrics.toml`, never add `#[allow(dead_code)]` or `#[allow(clippy::...)]` to silence findings, and never delete/ignore tests just to pass. If a gate seems wrong, stop and explain why to the user.
- In `agent` output, function-size failures list only over-limit functions; fix by extracting cohesive helpers and re-running tests.
- Stop after 3 fix-and-verify iterations if still failing and report the remaining violations verbatim.
```
<!-- end canonical-contract -->

Exit-code contract summary:

| Exit code | Meaning | Agent action |
| --- | --- | --- |
| `0` | All configured thresholds passed | Stop; report success. |
| `1` | Threshold violations only (report produced) | Read report, fix code/tests, re-run (up to 3 iterations). Never edit thresholds. |
| `2` | CLI argument or TOML config error | Read stderr, fix invocation/config only (or ask human). Never edit Rust source to chase exit 2. |
| `3` | Provider / external tool / git failure (e.g. missing `cargo-machete` or `cargo-llvm-cov`, bad `--diff-base` ref) | Follow remediation hint on stderr (install tool, fetch ref) — do not edit project source. |
| `4` | Provider timeout | Raise `timeout_secs` or reduce scope, or report infra bottleneck. |

`--exit-code-mode legacy` restores old `1`-on-everything behavior; do not use `legacy` mode for LLM loops.

## `examples/agent-loop.sh` — bounded closed-loop script

[`examples/agent-loop.sh`](../../examples/agent-loop.sh) is a dependency-free bash wrapper that runs `rustmetrics --format agent --output report.llm.md` and implements the exit-code switch and 3-iteration budget for you.

```bash
# Basic bounded loop (re-runs up to 3 times on exit 1; useful with a watcher or harness):
MAX_ITERATIONS=3 DIFF_BASE=origin/main bash examples/agent-loop.sh

# Full closed loop with your own fixer command (script is report-path agnostic, no LLM SDK):
AGENT_FIX_CMD='my-agent-cli fix --report' \
DIFF_BASE=origin/main \
MAX_ITERATIONS=3 \
  bash examples/agent-loop.sh --no-coverage
```

Configuration (environment variables):

| Variable | Default | Purpose |
| --- | --- | --- |
| `RUSTMETRICS_BIN` | `rustmetrics` | Binary path (useful for testing a local build `target/debug/rustmetrics`). |
| `CRATE_ROOT` | `.` | Crate root positional argument. |
| `REPORT_FILE` | `report.llm.md` | File passed to `--output`. |
| `MAX_ITERATIONS` | `3` | Maximum attempts on exit code `1` (positive integer; invalid values exit `2` immediately). |
| `DIFF_BASE` | unset | When non-empty, appends `--diff-base <value>` (for example `origin/main`). |
| `AGENT_FIX_CMD` | unset | Optional command run after an exit-`1` attempt when iterations remain. Invoked via `bash -c "$AGENT_FIX_CMD" _ <report_path>` with `RUSTMETRICS_REPORT=<report_path>` in env and report path as `$1`. |

Extra positional arguments passed to `agent-loop.sh` are forwarded to `rustmetrics` (for example `--no-coverage` for fast iteration before the final full run).

**Wrapper-harness status line:** `agent-loop.sh` prints **exactly one line** to stdout per invocation and sends all progress notes to stderr:

```text
rustmetrics_loop status=pass attempt=2 max_iterations=3 exit_code=0 report=report.llm.md
```

`status` values: `pass` (exit `0`), `exhausted` (exit `1` after `MAX_ITERATIONS`), `config_error` (exit `2`), `tool_error` (exit `3`), `timeout` (exit `4`), `fix_failed` (exit code from failed `AGENT_FIX_CMD`), `unexpected_exit` (other non-zero code), `invalid_budget` (exit `2`).

Exit `1` retries and never masks failures; exit `2`, `3`, and `4` fail fast on the first attempt (no infinite loop). If `AGENT_FIX_CMD` itself fails, the loop exits immediately with that command's exit code (`status=fix_failed`).

## Two-tier local hooks

Canonical scripts live once in `examples/` (never fork their flags into per-tool copies):

- [`examples/pre-commit.sh`](../../examples/pre-commit.sh): `rustmetrics . --no-coverage` (dead-code + function-size, no `cargo llvm-cov` run).
  - Cold cost: first run compiles check metadata in `target/rustmetrics-dead-code` (can take tens of seconds on large repos).
  - Warm cost: cached check typically runs in seconds.
  - Ultra-fast option: `bash examples/pre-commit.sh --no-dead-code` skips rustc dead-code check too, keeping function-size gating. Optional unused deps via `--unused-deps` (requires `cargo-machete`).
- [`examples/pre-push.sh`](../../examples/pre-push.sh): `rustmetrics . --diff-base origin/main` (full line coverage + diff coverage). Override base with `DIFF_BASE=origin/develop bash examples/pre-push.sh`. Requires `cargo-llvm-cov` and `origin/main` fetched locally.

Manager configs:

- **Lefthook:** [`examples/lefthook.yml`](../../examples/lefthook.yml) — delegates to the canonical scripts above (`bash examples/pre-commit.sh`, `bash examples/pre-push.sh`) with `parallel: false`.
- **pre-commit framework:** root [`.pre-commit-hooks.yaml`](../../.pre-commit-hooks.yaml) defines `rustmetrics-fast` and `rustmetrics-full` with `language: rust` and `pass_filenames: false`.
  - **`pass_filenames: false` is essential**: without it pre-commit appends staged filenames (`src/foo.rs`) to `entry`, and rustmetrics either analyzes the wrong path (`src/foo.rs` as `CRATE_ROOT`) or rejects extra positional arguments with clap exit code `2`.
  - **`language: rust` first-run cost**: pre-commit compiles the `rustmetrics` crate into its own cached toolchain environment on first install/run (typically 1–3 minutes on cold cache; instant afterwards until `rev` changes). External tools (`cargo-llvm-cov` for `rustmetrics-full`, `cargo-machete` if enabled) must still exist on your normal `PATH` — pre-commit only installs rustmetrics itself.
  - To run `rustmetrics-full` at push time in pre-commit, pass `stages: [pre-push]` in your `.pre-commit-config.yaml` and install both hook types: `pre-commit install --hook-type pre-commit --hook-type pre-push`.

Comparison of manual `.git/hooks`, Lefthook, pre-commit, local bypass (`git push --no-verify`) and why server-side branch rules are the real enforcement boundary: see [docs/ci/local-hooks.md](../ci/local-hooks.md). Remember: **client hooks alone are never a quality gate** — enforce server-side via required CI status checks.

## Related runnable examples

See [`examples/README.md`](../../examples/README.md) for runnable `greenfield`, `brownfield-ratchet`, `monorepo-overrides`, and `llm-loop` scenarios with golden `agent` output.
