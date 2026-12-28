# Roadmap

This file is a short, curated overview of where `rustmetrics` is heading. **GitHub milestones and the master tracking epic are the live source of truth** — check them for current issue status, owners, and scope changes.

- **Current release:** [`v0.2.1`](https://github.com/kevincouton/rustmetrics/releases/tag/v0.2.1) — one CI quality gate for Rust combining `cargo-llvm-cov` line/diff coverage, `rustc` dead-code checks, tree-sitter function-size metrics, and optional `cargo-machete` unused-dependency checks, with human, JSON, Markdown, HTML, and SARIF 2.1.0 reports, prebuilt Linux (musl x86_64/aarch64) and macOS (Intel/Apple Silicon) binaries with `.sha256` checksums, and a composite GitHub Action. `crates.io` publication is **not yet live**.

## Planned milestones

### 1. Milestone #1 — `v0.3.0 - Trust, output contracts & the LLM loop`

Link: https://github.com/kevincouton/rustmetrics/milestone/1

Theme: make `rustmetrics` a reliable, deterministic building block inside CI pipelines and coding-agent loops.

Focus areas include:

- Stable exit-code taxonomy (`0` pass, `1` threshold violations, `2` config/CLI error, `3` tool/git error, `4` timeout) and explicit `--exit-code-mode` migration behavior.
- `--format agent` and `--format junit` reporters, GitHub check-run annotations, and optional source snippets with strict report contracts.
- Config strictness (`deny_unknown_fields`), baseline updates / ratchet ergonomics, provider timeouts, and hardened workflow checksum behavior.
- Agent-facing docs, copy-paste configs, and runnable examples proving the closed loop.

### 2. Milestone #2 — `v0.4.0 - Scale, enterprise hardening & adoption`

Link: https://github.com/kevincouton/rustmetrics/milestone/2

Theme: scale across large monorepos and enterprise CI environments.

Focus areas include:

- Monorepo per-crate overrides and `--workspace` behavior.
- Baseline/comparison workflows, branch coverage gating maturity, and additional CI platform recipes (JUnit ingestion on GitLab, Azure DevOps, CircleCI, Jenkins).
- Distribution and platform expansion gated on owner decisions below.

## Master tracking epic

Master tracking epic: https://github.com/kevincouton/rustmetrics/issues/62

Follow epic #62 for cross-issue sequencing (Wave A foundation → Wave B outputs/flags → adoption kits), dependencies between issues, and what external contributors can pick up safely.

## Owner-decision gates — do NOT open unsolicited implementation PRs

Some roadmap items depend on maintainer-only credentials, billing decisions, or policy sign-off. **External contributors must not open PRs claiming to complete these items without an explicit maintainer go-ahead in the issue first:**

| Gate | Issues | Why it is owner-gated | What external contributors CAN do |
| --- | --- | --- | --- |
| **crates.io publication** | [#28](https://github.com/kevincouton/rustmetrics/issues/28) | Requires owner's crates.io API token, package ownership policy, and publish timing decision. README and Pages intentionally say crates.io is "planned / not live" until the owner publishes. | Help prepare packaging metadata review or dry-run findings; never publish or change docs to claim crates.io is live. |
| **Release multi-target / macOS binary matrix expansion** | [#32](https://github.com/kevincouton/rustmetrics/issues/32), [#33](https://github.com/kevincouton/rustmetrics/issues/33) | Changing runner matrices or release targets can add paid runner cost and signing/notarization policy decisions. | Test on existing free-tier targets and report platform-specific failures with logs. |
| **macOS CI runner labels and expansion** | [#32](https://github.com/kevincouton/rustmetrics/issues/32), [#33](https://github.com/kevincouton/rustmetrics/issues/33) | GitHub-hosted macOS runner minutes are billed/expansion-sensitive. Owner has already approved **`macos-26-intel`** (temporary, while `macos-latest` arm64 capacity is constrained). | Keep new CI jobs on `ubuntu-latest` by default; do not add macOS matrix legs or change `macos-26-intel` without owner sign-off. |
| **Branch protection / rulesets & repo security settings** | Owner ruleset `protect-main` | Modifying required status check contexts or branch rules affects merge safety repo-wide. | Propose exact context names in PR descriptions (`Format, clippy, and tests`, `Self-check via composite action`, `rustmetrics/self-report`, recommended `MSRV (Rust 1.90)`). |

Also: never attach self-hosted runners to this repository, never modify nightly self-report state on the maintainer server, and never modify workflow/job check names that branch protection requires without coordinating with the owner.
