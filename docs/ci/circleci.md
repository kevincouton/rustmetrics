# CircleCI recipe

CircleCI surfaces JUnit XML in the Tests tab via `store_test_results` and HTML reports under Artifacts via `store_artifacts`. Use `when: always` on both steps so a failing gate still shows per-rule results.

```yaml
version: 2.1

jobs:
  rustmetrics:
    docker:
      - image: cimg/rust:1.90.0
    steps:
      - checkout
      - run:
          name: Install rustmetrics and cargo-llvm-cov
          command: |
            set -euo pipefail
            rustup component add llvm-tools-preview
            mkdir -p "$HOME/.local/bin"
            echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$BASH_ENV"
            export PATH="$HOME/.local/bin:$PATH"
            curl -fsSL "https://github.com/taiki-e/cargo-llvm-cov/releases/download/v0.9.4/cargo-llvm-cov-x86_64-unknown-linux-musl.tar.gz" -o /tmp/llvm-cov.tar.gz
            echo "bbb821cd0a04d712d80a667724b86139373fdf534e51cdbf158ece6d90613267  /tmp/llvm-cov.tar.gz" | sha256sum -c -
            tar -xzf /tmp/llvm-cov.tar.gz -C "$HOME/.local/bin" cargo-llvm-cov
            cargo install --locked --git https://github.com/kevincouton/rustmetrics --tag v0.2.1 rustmetrics
      - run:
          name: Run rustmetrics gates
          command: |
            set -euo pipefail
            mkdir -p test-results
            export PATH="$HOME/.local/bin:$PATH"
            git fetch --depth=50 origin "+refs/heads/main:refs/remotes/origin/main" || echo "origin/main already present or fetch skipped"
            set +e
            # --format junit is merged on main (v0.3.0 line). On published v0.2.1 use --format json --output test-results/rustmetrics.json.
            rustmetrics . --format junit --output test-results/rustmetrics.xml --diff-base origin/main
            RC=$?
            set -e
            rustmetrics . --format html --output rustmetrics.html || echo "Optional HTML render failed; exit code $RC from gate is authoritative."
            exit "$RC"
      - store_test_results:
          path: test-results
          when: always
      - store_artifacts:
          path: rustmetrics.html
          destination: rustmetrics.html
          when: always

workflows:
  ci:
    jobs:
      - rustmetrics
```

Notes:

- `RC` is captured from the gate command with `set +e` / `set -e` and returned at the end via `exit "$RC"`. The optional HTML render uses `|| echo` so a report-rendering hiccup never masks or replaces the gate's real exit code. Never put `|| true` directly on the gate command in a required CI job.
- On PRs from branches other than `main`, fetch the actual target branch (for example `git fetch --depth=50 origin "+refs/heads/$TARGET_BRANCH:refs/remotes/origin/$TARGET_BRANCH"`) and pass `--diff-base "origin/$TARGET_BRANCH"` instead of hardcoding `main`.
