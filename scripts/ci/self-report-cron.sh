#!/usr/bin/env bash
# Nightly self-report runner intended for a DEDICATED clone (e.g. /root/srv/rustmetrics-selfreport).
# Serializes with flock and resets that clone hard to origin/main before running.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

export PATH="$HOME/.cargo/bin:/usr/local/bin:/usr/bin:/bin"
export CARGO_BUILD_JOBS=2

exec /usr/bin/flock -n /run/lock/rustmetrics-self-report.lock bash -c '
  set -euo pipefail
  git fetch --prune origin main
  git checkout -q main
  git reset --hard origin/main
  git clean -fd -e target
  # Invoke via bash explicitly: SELinux enforcing hosts can deny script entrypoint exec.
  /usr/bin/bash scripts/ci/self-report.sh --publish
'
