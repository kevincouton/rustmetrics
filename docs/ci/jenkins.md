# Jenkins recipe

Jenkins core (with the bundled JUnit plugin) ingests JUnit XML via the `junit` post-build step; the `xunit` plugin offers the same via `xunit` / `JUnit(pattern: ...)`. Neither requires GitHub credentials for downloading and verifying prebuilt `rustmetrics` binaries.

## Credentials-free binary install (bash)

Download both the tarball and its published `.sha256` checksum from public GitHub Releases and verify before unpacking (Linux x86_64 musl static binary needs no glibc match on agent):

```bash
#!/usr/bin/env bash
set -euo pipefail
VERSION="0.2.1"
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
tar -xzf "rustmetrics-0.2.1-x86_64-unknown-linux-musl.tar.gz" -C "$WORKSPACE/.tools/bin" rustmetrics
export PATH="$WORKSPACE/.tools/bin:$PATH"
```

## Declarative Pipeline (Jenkinsfile, Groovy)

```groovy
pipeline {
    agent any
    options {
        timeout(time: 15, unit: 'MINUTES')
    }
    stages {
        stage('rustmetrics gate') {
            steps {
                sh '''
                    set -euo pipefail
                    # Fetch target branch explicitly on shallow Jenkins checkouts.
                    git fetch --no-tags origin +refs/heads/main:refs/remotes/origin/main || true
                    # --format junit requires issue #45; on v0.2.1 run --format json --output report.json.
                    rustmetrics . --format junit --output rustmetrics-junit.xml --diff-base origin/main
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

- Jenkins multibranch shallow clones (checkout depth limited to `1` or `2` in `GitSCM` shallow settings) miss `origin/main` and other target branches. Either disable shallow clone for this job or fetch the explicit `refs/remotes/origin/<branch>` refspec above.
- Jenkins reports only see `<testcase>` results from JUnit files. Keep `allowEmptyResults: false` so a broken CLI invocation (exit `2`/`3`) does not produce a green JUnit widget with zero tests — the `sh` step itself will already fail the build on non-zero exit codes.
- If you use `version: source` builds or `--format json` on `v0.2.1`, convert the JSON or use exit-code gating until `--format junit` (issue #45) is in your installed build.
