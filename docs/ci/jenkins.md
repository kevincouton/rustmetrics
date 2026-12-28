# Jenkins recipe

Jenkins core (with the bundled JUnit plugin) ingests JUnit XML via the `junit` post-build step; the `xunit` plugin offers the same via `xunit` / `JUnit(pattern: ...)`. Neither requires GitHub credentials for downloading and verifying prebuilt `rustmetrics` binaries.

## Credentials-free binary install (bash)

Download both the tarball and its published `.sha256` checksum from public GitHub Releases and verify before unpacking (Linux x86_64 musl static binary needs no glibc match on agent). Keep the exact release asset filename so the checksum sidecar (which names the tarball) verifies cleanly:

```bash
#!/usr/bin/env bash
set -euo pipefail
VERSION="0.3.0"
ARCHIVE="rustmetrics-${VERSION}-x86_64-unknown-linux-musl.tar.gz"
BASE_URL="https://github.com/kevincouton/rustmetrics/releases/download/v${VERSION}"
curl -fsSL "${BASE_URL}/${ARCHIVE}" -o "${ARCHIVE}"
curl -fsSL "${BASE_URL}/${ARCHIVE}.sha256" -o "${ARCHIVE}.sha256"
sha256sum -c "${ARCHIVE}.sha256"
sudo tar -xzf "${ARCHIVE}" -C /usr/local/bin rustmetrics
sudo chmod +x /usr/local/bin/rustmetrics
rustmetrics --version
```

On Jenkins agents without `sudo`, unpack into `$WORKSPACE/.tools/bin` and prepend that directory to `PATH` inside the stage:

```bash
mkdir -p "$WORKSPACE/.tools/bin"
tar -xzf "rustmetrics-0.3.0-x86_64-unknown-linux-musl.tar.gz" -C "$WORKSPACE/.tools/bin" rustmetrics
export PATH="$WORKSPACE/.tools/bin:$PATH"
```

## Declarative Pipeline (Jenkinsfile, Groovy)

By default Jenkins `sh` runs `/bin/sh` (on Debian/Ubuntu that is `dash`, which rejects `set -o pipefail`). Put `#!/usr/bin/env bash` as the **very first characters** inside the opening `sh '''` delimiter so Jenkins' durable task executes the script with bash. The script body itself uses only POSIX-compatible commands and fails closed on any error:

```groovy
pipeline {
    agent any
    options {
        timeout(time: 15, unit: 'MINUTES')
    }
    stages {
        stage('rustmetrics gate') {
            steps {
                sh '''#!/usr/bin/env bash
set -euo pipefail
TARGET_BRANCH="${CHANGE_TARGET:-main}"
# Fetch target branch explicitly on shallow Jenkins checkouts (fail closed if fetch fails).
git fetch --no-tags origin "+refs/heads/${TARGET_BRANCH}:refs/remotes/origin/${TARGET_BRANCH}"
# --format junit requires rustmetrics >= v0.3.0 (install VERSION="0.3.0" from the step above).
rustmetrics . --format junit --output rustmetrics-junit.xml --diff-base "origin/${TARGET_BRANCH}"
                '''
            }
        }
    }
    post {
        always {
            junit testResults: 'rustmetrics-junit.xml', allowEmptyResults: false
        }
        failure {
            archiveArtifacts artifacts: 'rustmetrics-junit.xml', allowEmptyArchive: true
        }
    }
}
```

### Using the xunit plugin instead

```groovy
post {
    always {
        xunit(
            thresholdMode: true,
            thresholds: [
                [$class: 'FailedThreshold', failureThreshold: '1', unstableThreshold: '1']
            ],
            tools: [JUnit(pattern: 'rustmetrics-junit.xml', skipNoTestFiles: false, stopProcessingIfError: true)]
        )
    }
}
```

Notes for Jenkins admins:

- `#!/usr/bin/env bash` immediately after `sh '''` is required for `set -euo pipefail`: without it, `/bin/sh` on Ubuntu/Debian is `dash` and fails with `Illegal option -o pipefail` before rustmetrics runs. (Even so, the body avoids `[[` and other bash-only syntax.)
- Target branch defaults to Jenkins multibranch's `CHANGE_TARGET` env var (for example `main` when a PR targets `main`), falling back to `main` on branch jobs. Set `TARGET_BRANCH` differently if your default branch is `master`/`trunk`. `git fetch` intentionally has **no** `|| true`: a failed target-branch fetch fails the step closed instead of silently diffing a stale base.
- Jenkins multibranch shallow clones (checkout depth limited to `1` or `2` in `GitSCM` shallow settings) miss `origin/main` and other target branches. Either disable shallow clone for this job or keep the explicit `refs/remotes/origin/<branch>` refspec fetch above. If you enforce `min_diff_coverage`, also set `diff_base = "origin/main"` or pass `--diff-base` consistently with merge-base depth.
- Jenkins reports only see `<testcase>` results from JUnit files. Keep `allowEmptyResults: false` so a broken CLI invocation (exit `2`/`3`) does not produce a green JUnit widget with zero tests — the `sh` step itself will already fail the build on non-zero exit codes.
- `--format junit` and `--format agent` require release `v0.3.0` or later (pinned above as `VERSION="0.3.0"` and `rustmetrics-0.3.0-x86_64-unknown-linux-musl.tar.gz`); earlier release binaries reject `junit` and write no JUnit XML for `junit(...)` or `xunit(...)`.
