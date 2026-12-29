# Roadmap

This file is a short, curated overview of where `rustmetrics` is heading. **GitHub milestones and the master tracking epic are the live source of truth** — check them for current issue status, owners, and scope changes.

- **Current release:** [`v0.4.0`](https://github.com/kevincouton/rustmetrics/releases/tag/v0.4.0) — one CI quality gate for Rust combining `cargo-llvm-cov` line/diff coverage, `rustc` dead-code checks, tree-sitter function-size metrics, and optional `cargo-machete` unused-dependency checks, with human, JSON, Markdown, HTML, and SARIF 2.1.0 reports, prebuilt Linux (musl x86_64/aarch64) and macOS (Intel/Apple Silicon) binaries with `.sha256` checksums, and a composite GitHub Action. `crates.io` publication is **not yet live**.

## Planned milestones

### 1. Milestone #1 — `v0.3.0 - Trust, output contracts & the LLM loop`

Link: https://github.com/kevincouton/rustmetrics/milestone/1

Theme: make `rustmetrics` a reliable, deterministic building block inside CI pipelines and coding-agent loops.

Focus areas include (GitHub milestone #1 assignment covers #36–#52):

- Stable exit-code taxonomy (`0` pass, `1` threshold violations, `2` config/CLI error, `3` tool/git error, `4` timeout) and explicit `--exit-code-mode` migration behavior (Wave A #36–#39 are already merged and closed on `main`).
- `--format agent` (#40) and `--format junit` (#45) reporters, GitHub check-run annotations, and optional source snippets with strict report contracts.
- Config strictness (unknown-key rejection, completed in #36), baseline updates / ratchet ergonomics (`--update-baseline` #47), and workflow governance/action hardening.
- Agent-facing docs, copy-paste configs, and agent kit (#52 — delivered in branch `docs/adoption-kit` ahead of the tag; note GitHub tracks adoption/MSRV/example issues #53–#61 under milestone #2 below).

### 2. Milestone #2 — `v0.4.0 - Scale, enterprise hardening & adoption`

Link: https://github.com/kevincouton/rustmetrics/milestone/2

Theme: scale across large monorepos and enterprise CI environments.

Focus areas include (GitHub milestone #2 assignment covers #53–#61, including #57, #58, #59, #60 and #55):

- Monorepo per-crate overrides and `--workspace` behavior (#55), MSRV declaration and policy (#57 — delivered ahead of tag via `docs/adoption-kit`).
- Baseline/comparison workflows, branch coverage gating maturity, and non-GitHub CI platform recipes (#58 — GitLab, Azure DevOps, CircleCI, Jenkins; also delivered ahead of tag via `docs/adoption-kit`).
- Runnable examples proving the closed loop (#59) and community/governance/issue-form templates (#60) — **#57–#60 are delivered on branch `docs/adoption-kit` ahead of milestone tags** (so they may merge into `main` while still tagged against GitHub milestone #2); Milestone #2 release notes group them when tagged.
- Distribution and platform expansion gated on owner decisions below.

## Master tracking epic

Master tracking epic: https://github.com/kevincouton/rustmetrics/issues/62

Follow epic #62 for cross-issue sequencing (Wave A foundation → Wave B outputs/flags → adoption kits), dependencies between issues, and what external contributors can pick up safely.

## Owner-decision gates — do NOT open unsolicited implementation PRs

Some roadmap items depend on maintainer-only credentials, billing decisions, or policy sign-off. **External contributors must not open PRs claiming to complete these items without an explicit maintainer go-ahead in the issue first:**

| Gate | Issues | Why it is owner-gated | What external contributors CAN do |
| --- | --- | --- | --- |
| **crates.io publication** | [#28](https://github.com/kevincouton/rustmetrics/issues/28) | Requires owner's crates.io API token, package ownership policy, and publish timing decision. README and Pages intentionally say crates.io is "planned / not live" until the owner publishes. | Help prepare packaging metadata review or dry-run findings; never publish or change docs to claim crates.io is live. |
| **Ongoing policy gate on future macOS CI / release matrix expansion** (historical context: [#32](https://github.com/kevincouton/rustmetrics/issues/32) and [#33](https://github.com/kevincouton/rustmetrics/issues/33) are **closed/completed** — no PR is needed or accepted to "complete" them) | Policy gate only; closed #32/#33 for context | Future runner-matrix or release-target changes can add paid runner cost and signing/notarization decisions. Owner already approved **`macos-26-intel`** temporarily while `macos-latest` arm64 capacity is constrained. | Keep new CI jobs on `ubuntu-latest` by default; do not add macOS matrix legs, change `macos-26-intel`, or expand release targets without owner sign-off. Test on existing free-tier targets. |
| **Branch protection / rulesets & repo security settings** | Owner ruleset `protect-main` | Modifying required status check contexts or branch rules affects merge safety repo-wide. | Propose exact context names in PR descriptions (`Format, clippy, and tests`, `Self-check via composite action`, `rustmetrics/self-report`, recommended `MSRV (Rust 1.90)`). |

Also: never attach self-hosted runners to this repository, never modify nightly self-report state on the maintainer server, and never modify workflow/job check names that branch protection requires without coordinating with the owner.
