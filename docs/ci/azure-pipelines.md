# Azure Pipelines recipe

Azure DevOps ingests JUnit XML with `PublishTestResults@2` and archives HTML reports with `PublishBuildArtifacts@1`. Both publish tasks use `condition: succeededOrFailed()` so failed gates still upload their results.

```yaml
trigger:
  branches:
    include:
      - main
pr:
  branches:
    include:
      - main

pool:
  vmImage: ubuntu-latest

steps:
  - checkout: self
    fetchDepth: 0
    persistCredentials: false

  - script: |
      set -euo pipefail
      rustup component add llvm-tools-preview
      mkdir -p "$HOME/.cargo/bin"
      curl -fsSL "https://github.com/taiki-e/cargo-llvm-cov/releases/download/v0.9.4/cargo-llvm-cov-x86_64-unknown-linux-musl.tar.gz" -o /tmp/llvm-cov.tar.gz
      echo "bbb821cd0a04d712d80a667724b86139373fdf534e51cdbf158ece6d90613267  /tmp/llvm-cov.tar.gz" | sha256sum -c -
      tar -xzf /tmp/llvm-cov.tar.gz -C "$HOME/.cargo/bin" cargo-llvm-cov
      cargo install --locked --git https://github.com/kevincouton/rustmetrics --tag v0.2.1 rustmetrics
    displayName: Install rustmetrics and cargo-llvm-cov

  - script: |
      set -euo pipefail
      BASE="origin/main"
      if [ "$(Build.Reason)" = "PullRequest" ]; then
        TARGET="$(System.PullRequest.TargetBranch)"
        BRANCH="${TARGET#refs/heads/}"
        git fetch --depth=50 origin "+refs/heads/${BRANCH}:refs/remotes/origin/${BRANCH}"
        BASE="origin/${BRANCH}"
      fi
      # --format junit is merged on main (v0.3.0 line). On published v0.2.1 run instead:
      # rustmetrics . --format markdown --output rustmetrics.md --diff-base "$BASE"
      rustmetrics . --format junit --output rustmetrics-junit.xml --diff-base "$BASE"
    displayName: Run rustmetrics gate

  - script: |
      rustmetrics . --format html --output rustmetrics.html || echo "Optional HTML render failed; gate result above is authoritative."
    displayName: Render HTML report
    condition: succeededOrFailed()
    continueOnError: true

  - task: PublishTestResults@2
    condition: succeededOrFailed()
    inputs:
      testResultsFormat: JUnit
      testResultsFiles: rustmetrics-junit.xml
      failTaskOnFailedTests: false
      testRunTitle: rustmetrics quality gate

  - task: PublishBuildArtifacts@1
    condition: succeededOrFailed()
    inputs:
      PathtoPublish: rustmetrics.html
      ArtifactName: rustmetrics-report
```

Notes:

- Azure DevOps exposes `System.PullRequest.TargetBranch` as `refs/heads/main`; the script strips `refs/heads/` so `--diff-base` becomes `origin/main`, and fetches `refs/remotes/origin/<branch>` explicitly for shallow PR checkouts.
- `--format junit` is merged on `main` (in the `v0.3.0` milestone line; use `version: source` or a source build on `main` until `v0.3.0` is released). On the published `v0.2.1` tag, gate on the exit code with `--format markdown --output rustmetrics.md` and publish `rustmetrics.md` via `PublishBuildArtifacts@1` instead of `PublishTestResults@2`.
- `failTaskOnFailedTests: false` avoids a redundant second failure because the `rustmetrics` script step already fails the job on non-zero exit codes. Set it to `true` and `continueOnError: true` on the gate script only if you want `PublishTestResults@2` to be the step that marks the build failed. Remember that tool/config errors (exit `2`/`3`/`4` in standard mode) must not be mistaken for ordinary JUnit test failures when configuring `continueOnError`.
