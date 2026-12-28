#!/usr/bin/env bash
# Thin wrapper to the canonical script (examples/pre-commit.sh) so flags are defined once.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec bash "$HERE/../pre-commit.sh" "$@"
