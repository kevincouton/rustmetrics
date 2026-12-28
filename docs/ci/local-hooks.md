# Local git hook tiers

Client-side git hooks catch quality regressions **before** CI spends minutes compiling a PR. This repo ships canonical hook scripts in `examples/`:

- **Fast tier (`examples/pre-commit.sh`)**: runs `rustmetrics . --no-coverage` — dead-code and function-size checks without the `cargo llvm-cov` instrumentation pass. First run on a cold `target/rustmetrics-dead-code` directory compiles check metadata (can take tens of seconds on large workspaces); warm runs usually finish in a few seconds. To make pre-commit even faster on huge repos you can pass `--no-dead-code` in your own wrapper and keep only function-size gating.
- **Full tier (`examples/pre-push.sh`)**: runs `rustmetrics . --diff-base origin/main` — full line coverage plus changed-line (diff) coverage against `origin/main` (set `DIFF_BASE=<ref>` to override). Budget **one** coverage + test pass (`cargo llvm-cov --json`): diff coverage is computed in-process from that shared pass's segment line hits with no extra test run (see README). A standalone `cargo llvm-cov --lcov` pass runs only in fallback configurations (coverage disabled, or a custom live coverage command returning summary-only JSON without segments).

## Three ways to install

### 1. Manual `.git/hooks` install (zero tooling dependencies)

Copy (or symlink) the canonical scripts into `.git/hooks/` — never copy divergent hand-edited forks of the logic:

```bash
cp examples/pre-commit.sh .git/hooks/pre-commit
cp examples/pre-push.sh .git/hooks/pre-push
chmod +x .git/hooks/pre-commit .git/hooks/pre-push
```

On a pre-existing `pre-commit` or `pre-push` hook, append a call to `examples/pre-commit.sh` (with an absolute or repo-relative path resolved via `git rev-parse --show-toplevel`) instead of overwriting it.

### 2. `lefthook` (polyglot monorepo hook manager)

Use `examples/lefthook.yml` (copy to repo root as `lefthook.yml` or merge its `pre-commit`/`pre-push` `commands` into your existing config):

```yaml
pre-commit:
  parallel: false
  commands:
    rustmetrics-fast:
      run: bash examples/pre-commit.sh
pre-push:
  parallel: false
  commands:
    rustmetrics-full:
      run: bash examples/pre-push.sh
```

Install with `lefthook install`. `parallel: false` avoids two cargo invocations fighting over the same target directory lock at once.

### 3. pre-commit.com framework (`.pre-commit-hooks.yaml`)

Because `rustmetrics` ships `.pre-commit-hooks.yaml` at its repo root starting with `v0.3.0`, users can add this to their `.pre-commit-config.yaml`:

> **Pin `rev: v0.3.0` (or newer).** Tag `v0.3.0` is the first release containing `.pre-commit-hooks.yaml` and binaries with `--format junit` / `--format agent`. Releases before `v0.3.0` do **not** contain `.pre-commit-hooks.yaml` — pre-commit fails immediately with `No .pre-commit-hooks.yaml file was found`. You can also pin a full 40-character commit SHA from upstream `kevincouton/rustmetrics` instead of a tag (never a moving branch name). Resolve an upstream SHA from any directory by querying the upstream remote explicitly — never resolve `origin/main` with `git rev-parse` inside your own project repo, which returns **your project's** commit SHA:
>
> ```bash
> # Upstream tag refs (for an annotated tag, prefer the dereferenced ^{} commit line over the tag-object line):
> git ls-remote https://github.com/kevincouton/rustmetrics 'refs/tags/v0.3.0*'
> # Or the current upstream main tip:
> git ls-remote https://github.com/kevincouton/rustmetrics refs/heads/main
> ```

```yaml
repos:
  - repo: https://github.com/kevincouton/rustmetrics
    rev: v0.3.0 # Minimum tag with .pre-commit-hooks.yaml (or a full 40-char upstream commit SHA)
    hooks:
      - id: rustmetrics-fast
      - id: rustmetrics-full
        stages: [pre-push]
```

Then install both hook types into `.git/hooks/` with:

```bash
pre-commit install --hook-type pre-commit --hook-type pre-push
```

Why `.pre-commit-hooks.yaml` matters for `rustmetrics` users:

- Every hook entry sets `pass_filenames: false`. By default pre-commit appends staged file paths to `entry`, and `rustmetrics` would parse the first filename as its positional `CRATE_ROOT` argument — or fail with clap exit code `2` on extra positional arguments. Never remove `pass_filenames: false` from these entries.
- `language: rust` builds the `rustmetrics` binary from source into pre-commit's cached environment. **The first `pre-commit install` / hook run compiles `rustmetrics` and its dependencies**, which can take a couple of minutes on a cold machine; subsequent runs reuse the cached binary until `rev` changes.
- **Upstream `language: rust` build & toolchain caveats:** pre-commit's upstream `rust` language runs `cargo install --bins --root <envdir> --path .` **without `--locked`** and defaults to `language_version: system` (your host's default Rust toolchain). Your host toolchain on `PATH` must therefore be **Rust ≥ 1.90** (the crate MSRV), and builds resolve Cargo dependencies without the committed lockfile. The hook environment only provides `rustmetrics` itself: `rustmetrics-full` also needs **`cargo-llvm-cov`** on `PATH` (`llvm-tools-preview` component installed).
- **Working tree vs pushed ref:** these hooks analyze the **working tree** at pre-commit's repo-root working directory (not an isolated snapshot of the git index), so unstaged edits are included. The pre-push tier (`entry: rustmetrics --diff-base origin/main`) diffs the working tree against local `origin/main` (override with `DIFF_BASE` when invoking `examples/pre-push.sh`, or edit `entry` to pass `--diff-base <ref>`), not the exact remote pushed ref — keep `origin/main` fetched.
- `rustmetrics-fast` uses `entry: rustmetrics --no-coverage`; `rustmetrics-full` uses `entry: rustmetrics --diff-base origin/main`. `origin/main` must exist locally (see the shallow-clone notes in [GitHub Actions](github-actions.md) and [GitLab CI](gitlab-ci.md)).

## Bypassing locally vs enforcing server-side

- **Local bypass:** developers can skip hooks with `git commit --no-verify` or `git push --no-verify` (or `LEFTHOOK=0` / `SKIP=rustmetrics-fast` for hook managers). This is a normal safety valve for WIP pushes to personal branches.
- **Client hooks are not a security or quality boundary.** **Never rely on client-side git hooks alone for a quality gate.** Any developer or coding agent can bypass or delete a local hook, and hooks are never cloned from the repo into `.git/hooks/` automatically.

For CTOs and platform teams: enforce `rustmetrics` **server-side** via required CI status checks (GitHub branch rulesets / protected branches, GitLab merge request approval rules, or required Azure/CircleCI/Jenkins statuses). Treat pre-commit and pre-push hooks purely as fast feedback that saves CI minutes and developer time, not as enforcement.
