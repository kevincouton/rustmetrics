#!/usr/bin/env bash
# Run all standalone examples against a rustmetrics binary and fail on any mismatch.
#
# Default binary: target/debug/rustmetrics (override with RUSTMETRICS_BIN).
# Requires a build with --format agent (issue #40) and --update-baseline (issue #47) for
# llm-loop and brownfield-ratchet. When run before those Wave B features are in the binary,
# run `bash scripts/test_examples_stub.sh` for the pre-Wave-B stubbed verification instead.
set -euo pipefail

RUSTMETRICS_BIN="${RUSTMETRICS_BIN:-target/debug/rustmetrics}"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [ -f "$RUSTMETRICS_BIN" ]; then
  BIN="$(cd "$(dirname "$RUSTMETRICS_BIN")" && pwd)/$(basename "$RUSTMETRICS_BIN")"
else
  BIN="$RUSTMETRICS_BIN"
fi

# Never inherit an outer cargo llvm-cov rustc wrapper into example checks.
unset RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER CARGO_LLVM_COV CARGO_LLVM_COV_TARGET_DIR LLVM_PROFILE_FILE

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

LAST_RC=0
capture_rc() {
  set +e
  "$@"
  LAST_RC=$?
  set -e
}

fail() {
  echo "examples/run-all.sh: FAIL: $*" >&2
  exit 1
}

echo "== Checking Cargo manifests standalone ([workspace] present) =="
for name in greenfield brownfield-ratchet monorepo-overrides llm-loop; do
  cargo check --manifest-path "$ROOT/examples/$name/Cargo.toml" --all-targets
done

echo "== Scenario: greenfield =="
GF_DIR="$ROOT/examples/greenfield"
capture_rc "$BIN" "$GF_DIR" --format json --output "$TMP_DIR/greenfield.json"
[ "$LAST_RC" -eq 0 ] || fail "greenfield gate expected exit 0, got $LAST_RC"
python3 - "$TMP_DIR/greenfield.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["threshold_violations"] == [], d["threshold_violations"]
assert d["coverage"] is not None and d["coverage"]["line_rate"] >= 0.90
PY

echo "== Scenario: brownfield-ratchet (walkthrough incl. --update-baseline) =="
RUSTMETRICS_BIN="$BIN" bash "$ROOT/examples/brownfield-ratchet/verify-ratchet-walkthrough.sh"

echo "== Scenario: monorepo-overrides =="
MONO_DIR="$ROOT/examples/monorepo-overrides"
capture_rc "$BIN" "$MONO_DIR" --no-coverage --config "$MONO_DIR/rustmetrics.toml" --format json --output "$TMP_DIR/mono.json"
[ "$LAST_RC" -eq 0 ] || fail "monorepo base gate expected exit 0, got $LAST_RC"
python3 - "$TMP_DIR/mono.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["threshold_violations"] == [], d["threshold_violations"]
PY
HELP_TEXT="$("$BIN" --help)"
if printf '%s\n' "$HELP_TEXT" | grep -q -- '--workspace'; then
  capture_rc "$BIN" "$MONO_DIR" --workspace --no-coverage --config "$MONO_DIR/rustmetrics-overrides.toml" --format json --output "$TMP_DIR/mono-overrides.json"
  [ "$LAST_RC" -eq 0 ] || fail "monorepo --workspace overrides gate expected exit 0, got $LAST_RC"
  python3 - "$TMP_DIR/mono-overrides.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["threshold_violations"] == [], d["threshold_violations"]
PY
  echo "   monorepo --workspace per-crate override check passed"
else
  echo "   note: binary does not advertise --workspace (issue #55 not merged); base monorepo gates above verified"
fi

echo "== Scenario: llm-loop (--format agent golden) =="
LLM_DIR="$ROOT/examples/llm-loop"
capture_rc "$BIN" "$LLM_DIR" --format agent --no-coverage --output "$TMP_DIR/llm-loop.agent.md"
[ "$LAST_RC" -eq 1 ] || fail "llm-loop expected exit 1 on intentional violations, got $LAST_RC"
python3 "$LLM_DIR/check_golden.py" "$TMP_DIR/llm-loop.agent.md" "$LLM_DIR/expected-first-run.agent.md"

echo "examples/run-all.sh: ALL SCENARIOS PASSED"
