#!/usr/bin/env bash
# Fast pre-commit tier: dead-code + function-size checks (and any enabled config checks)
# without a coverage instrumentation pass.
# Cold cost: first run compiles metadata in target/rustmetrics-dead-code (tens of seconds).
# Warm cost: cached check is typically a few seconds. Extra flags via "$@" (e.g. --no-dead-code).
set -euo pipefail

RUSTMETRICS_BIN="${RUSTMETRICS_BIN:-rustmetrics}"
CRATE_ROOT="${CRATE_ROOT:-.}"

exec "$RUSTMETRICS_BIN" "$CRATE_ROOT" --no-coverage "$@"
