# GitHub Actions recipes

`rustmetrics` ships a composite GitHub Action (`kevincouton/rustmetrics`) and a plain CLI binary. All GitHub-hosted examples below run on `ubuntu-latest`.

## Fork-safe pull request gate

Fork pull requests receive a read-only `GITHUB_TOKEN` and cannot upload to Code Scanning. Keep default permissions read-only, never pass secrets to PR jobs, and disable SARIF upload on forks:

```yaml
name: rustmetrics-gate

on:
  pull_request:

permissions:
  contents: read

jobs:
  gate:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
          fetch-depth: 0
      - uses: kevincouton/rustmetrics@v0.2.1
        with:
          diff-base: origin/main
          upload-sarif: "${{ github.event_name != 'pull_request' || !github.event.pull_request.head.repo.fork }}"
          fail-on-violation: "true"
```

For `upload-sarif: "true"` on non-fork PRs you also need `permissions: security-events: write` at job level. Recent `action.yml` versions skip fork SARIF uploads automatically when enabled (tracked in issue #51); the expression above keeps the workflow safe regardless. Without GitHub Advanced Security on private repos, use `--annotate` (issue #45) or the Markdown Job Summary instead of Code Scanning.

## Merge queue (`merge_group`) support

Branch protection with a GitHub merge queue requires checks to run on the `merge_group` event — a workflow that only triggers on `pull_request` leaves required checks `Pending` inside the queue and blocks every merge.

```yaml
name: rustmetrics-merge-queue

on:
  pull_request:
  merge_group:
    types: [checks_requested]
  push:
    branches: [main]

permissions:
  contents: read

concurrency:
  group: "${{ github.workflow }}-${{ github.ref }}"
  cancel-in-progress: ${{ github.event_name == 'pull_request' }}

jobs:
  gate:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
          fetch-depth: 0
      - uses: kevincouton/rustmetrics@v0.2.1
        with:
          diff-base: origin/main
          fail-on-violation: "true"
```

Notes on `concurrency`:

- `cancel-in-progress: ${{ github.event_name == 'pull_request' }}` cancels superseded runs on the same PR branch (saves CI minutes when authors push rapid fixups) while **never cancelling `merge_group` or `main` runs** — cancelling merge-group runs aborts in-progress queue merges.
- On `merge_group`, `GITHUB_BASE_REF` is empty; set `diff-base` explicitly (for example `origin/${{ github.event.merge_group.base_ref || 'main' }}` or rely on `origin/main` in `rustmetrics.toml`) if you gate diff coverage.

## `fail-on-violation` vs tool-failure handling

`fail-on-violation` and tool-error behavior solve different problems:

- **Threshold violations (exit `1`)** mean the gate ran and measured your code, and coverage/dead-code/size/dependency numbers missed the configured policy. `fail-on-violation: "true"` (default) fails the job; `fail-on-violation: "false"` makes threshold violations informational-only.
- **Config, tool, and timeout failures (exit `2`, `3`, `4`)** mean the gate never produced a trustworthy verdict (bad TOML, missing `cargo-machete`/`cargo llvm-cov`, bad git diff ref, timeout). They must **not** be silently swallowed as "informational threshold failures".

Under the distinct exit-code taxonomy (issue #37, `--exit-code-mode standard`, default in `0.3.0`), `fail-on-violation: "false"` swallows **only** exit code `1`; exit codes `2`, `3`, and `4` still fail the step unless an explicit tool-error opt-out is configured. On older `v0.2.x` builds, all errors exited `1`, so `fail-on-violation: "false"` also swallowed missing-tool/config failures — upgrade before relying on informational mode for branch safety.

**Tool-error switch (`continue-on-tool-error`, default `"false"`):** on `action.yml` versions that ship Wave A (issue #37), `fail-on-violation: "false"` swallows **only** exit code `1`; exit codes `2` (config/CLI), `3` (provider/tool/git), `4` (timeout), and unexpected non-zero codes still fail the job. The action also exposes `continue-on-tool-error` (default `"false"`). Setting `continue-on-tool-error: "true"` additionally tolerates `2`/`3`/`4` and unexpected non-zero exit codes — **it CAN turn broken tool or config runs into non-blocking passes, so NEVER set it on a required gating job.** Keep it `"false"` (or omit it) for merge queues and required checks:

```yaml
      - uses: kevincouton/rustmetrics@v0.3.0 # Any tag/SHA containing Wave A action.yml; see note below
        with:
          diff-base: origin/main
          fail-on-violation: "false"       # Informational thresholds only; 2/3/4 still block
          continue-on-tool-error: "false"  # Default; never set "true" on gating jobs
```

> **Version note:** tag `v0.2.1`'s `action.yml` predates Wave A — it does not have `continue-on-tool-error`, and its `v0.2.1` binary maps all failures (threshold, config, tool) to exit `1`, so `fail-on-violation: "false"` at `v0.2.1` also hides config/tool failures. Pin an action ref containing Wave A (for example `v0.3.0` once released, or a merged post-Wave-A commit SHA) for split `1` vs `2/3/4` semantics. For CLI-based GitHub steps (no action), use the exit code directly:

```yaml
steps:
  - run: |
      set +e
      rustmetrics . --format markdown --output summary.md
      rc=$?
      cat summary.md >> "$GITHUB_STEP_SUMMARY"
      exit "$rc"
```

## Shallow clones and diff coverage

`actions/checkout` defaults to `fetch-depth: 1` (single branch). Either set `fetch-depth: 0` as above, or fetch the base branch explicitly before running with `--diff-base`:

```bash
git fetch --depth=100 origin +refs/heads/main:refs/remotes/origin/main
rustmetrics . --diff-base origin/main --format markdown --output summary.md
```

When a base ref is missing locally, `rustmetrics` appends a shallow-clone remediation hint to the `git diff` error (and exits `3` in standard exit-code mode).

## Related guides

- [GitLab CI](gitlab-ci.md), [Azure Pipelines](azure-pipelines.md), [CircleCI](circleci.md), [Jenkins](jenkins.md)
- [Local git hook tiers](local-hooks.md)
