# GitLab CI recipe

GitLab CI ingests JUnit XML via `artifacts:reports:junit` and renders HTML reports as downloadable build artifacts. MR pipelines run in detached merge-request refs, so **`origin/$CI_MERGE_REQUEST_TARGET_BRANCH_NAME` frequently does not exist** in GitLab's shallow clone (`GIT_DEPTH` default is `20`). That is the #1 real-world cause of `git diff` failing on `--diff-base origin/main` in GitLab CI.

## `.gitlab-ci.yml` (prebuilt binary, sha256-verified)

```yaml
stages:
  - test

variables:
  # 0 fetches full history; 50 is enough for typical MRs. before_script still fetches target explicitly.
  GIT_DEPTH: "50"

rustmetrics:
  stage: test
  image: rust:1.90
  rules:
    - if: '$CI_PIPELINE_SOURCE == "merge_request_event"'
    - if: '$CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH'
  before_script:
    - rustup component add llvm-tools-preview
    # Ensure origin/<target-branch> exists even in single-branch shallow clones (explicit refspec).
    - if [ -n "${CI_MERGE_REQUEST_TARGET_BRANCH_NAME:-}" ]; then git fetch --depth=50 origin "+refs/heads/${CI_MERGE_REQUEST_TARGET_BRANCH_NAME}:refs/remotes/origin/${CI_MERGE_REQUEST_TARGET_BRANCH_NAME}"; fi
    # Equivalent simple form on non-single-branch clones: git fetch origin "$CI_MERGE_REQUEST_TARGET_BRANCH_NAME"
    - export RM_VERSION="0.2.1"
    - export RM_ARCHIVE="rustmetrics-${RM_VERSION}-x86_64-unknown-linux-musl.tar.gz"
    - curl -fsSL "https://github.com/kevincouton/rustmetrics/releases/download/v${RM_VERSION}/${RM_ARCHIVE}" -o "/tmp/${RM_ARCHIVE}"
    - curl -fsSL "https://github.com/kevincouton/rustmetrics/releases/download/v${RM_VERSION}/${RM_ARCHIVE}.sha256" -o "/tmp/${RM_ARCHIVE}.sha256"
    - (cd /tmp && sha256sum -c "${RM_ARCHIVE}.sha256")
    - tar -xzf "/tmp/${RM_ARCHIVE}" -C /usr/local/bin rustmetrics
    - chmod +x /usr/local/bin/rustmetrics
    # cargo-llvm-cov v0.9.4 prebuilt (same pinned sha256 as rustmetrics' own CI).
    - curl -fsSL "https://github.com/taiki-e/cargo-llvm-cov/releases/download/v0.9.4/cargo-llvm-cov-x86_64-unknown-linux-musl.tar.gz" -o /tmp/llvm-cov.tar.gz
    - echo "bbb821cd0a04d712d80a667724b86139373fdf534e51cdbf158ece6d90613267  /tmp/llvm-cov.tar.gz" | sha256sum -c -
    - tar -xzf /tmp/llvm-cov.tar.gz -C /usr/local/bin cargo-llvm-cov
  script:
    # --format junit is merged on main (v0.3.0 line). On published v0.2.1 use --format html --output rustmetrics.html instead.
    - |
      BASE=""
      if [ -n "${CI_MERGE_REQUEST_TARGET_BRANCH_NAME:-}" ]; then
        BASE="origin/${CI_MERGE_REQUEST_TARGET_BRANCH_NAME}"
        rustmetrics . --format junit --output rustmetrics-junit.xml --diff-base "$BASE"
      else
        rustmetrics . --format junit --output rustmetrics-junit.xml
      fi
  artifacts:
    when: always
    reports:
      junit: rustmetrics-junit.xml
    paths:
      - rustmetrics.html
      - rustmetrics-junit.xml
```

If your runner uses a prebuilt image with `rustmetrics` already installed, you can drop the tarball download lines from `before_script`. Keep `sha256sum -c` verification when downloading release tarballs (supply-chain policy, hardened in #31): the sidecar file records the exact release asset name (`rustmetrics-<version>-<triple>.tar.gz`), so `RM_ARCHIVE` must keep that exact filename and `sha256sum -c` must run from the directory holding the archive (`/tmp`) — never rename the archive before verification.

## Alternative: source install with cargo-machete

Use this when you also want the unused-dependency gate via `cargo-machete`:

```yaml
rustmetrics-source:
  stage: test
  image: rust:1.90
  rules:
    - if: '$CI_PIPELINE_SOURCE == "merge_request_event"'
  variables:
    GIT_DEPTH: "0"
  before_script:
    - rustup component add llvm-tools-preview
    - cargo install --locked --version 0.9.4 cargo-llvm-cov
    - cargo install --locked --version 0.10.1 cargo-machete
    - cargo install --locked --git https://github.com/kevincouton/rustmetrics --tag v0.2.1 rustmetrics
    - git fetch origin "$CI_MERGE_REQUEST_TARGET_BRANCH_NAME:refs/remotes/origin/$CI_MERGE_REQUEST_TARGET_BRANCH_NAME"
  script:
    - rustmetrics . --diff-base "origin/$CI_MERGE_REQUEST_TARGET_BRANCH_NAME" --format junit --output rustmetrics-junit.xml
  artifacts:
    when: always
    reports:
      junit: rustmetrics-junit.xml
```

## Why the fetch step matters

- `GIT_DEPTH: "20"` (GitLab default) fetches only the last 20 commits of the MR source branch; `origin/<target>` is often missing or stale, and merge-base commits may be beyond the shallow boundary.
- Plain `git fetch origin <branch>` only updates `FETCH_HEAD` when the clone has a single-branch `remote.origin.fetch` refspec. Writing the explicit refspec `+refs/heads/<branch>:refs/remotes/origin/<branch>` guarantees `origin/<branch>` resolves for `--diff-base origin/<branch>`.
- Set `GIT_DEPTH: "0"` on projects with deep branches or squash-merge-heavy histories, and use `artifacts: when: always` so JUnit failures are visible in the MR widget even when `rustmetrics` exits `1` (threshold violations).
