#!/usr/bin/env bash
# Full pre-push tier: line coverage plus diff coverage against DIFF_BASE (default origin/main).
# Requires cargo-llvm-cov on PATH and DIFF_BASE fetched locally (see docs/ci/local-hooks.md).
set -euo pipefail

RUSTMETRICS_BIN="${RUSTMETRICS_BIN:-rustmetrics}"
CRATE_ROOT="${CRATE_ROOT:-.}"
DIFF_BASE="${DIFF_BASE:-origin/main}"

exec "$RUSTMETRICS_BIN" "$CRATE_ROOT" --diff-base "$DIFF_BASE" "$@"
