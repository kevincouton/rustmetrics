#!/usr/bin/env bash
# Run standalone examples against a rustmetrics binary and fail on any mismatch.
#
# Default binary: target/debug/rustmetrics (override with RUSTMETRICS_BIN).
# Capability probes against `--help` decide whether optional scenarios (agent format,
# --update-baseline, --workspace overrides — all merged on main) can run. Missing
# capabilities print explicit SKIP lines to stderr (plus a summary) and exit 0 locally
# on older binaries — NEVER because a scenario failed. Set RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1
# or pass --require-all (CI does) to turn every capability skip into a hard failure.
set -euo pipefail

RUSTMETRICS_BIN="${RUSTMETRICS_BIN:-target/debug/rustmetrics}"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

unset RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER CARGO_LLVM_COV CARGO_LLVM_COV_TARGET_DIR LLVM_PROFILE_FILE

fail() {
  echo "examples/run-all.sh: FAIL: $*" >&2
  exit 1
}

REQUIRE_ALL="${RUSTMETRICS_EXAMPLES_REQUIRE_ALL:-0}"
for arg in "$@"; do
  case "$arg" in
    --require-all) REQUIRE_ALL=1 ;;
    *) fail "unknown argument '$arg' (expected only --require-all)" ;;
  esac
done

if [ -f "$RUSTMETRICS_BIN" ]; then
  BIN="$(cd "$(dirname "$RUSTMETRICS_BIN")" && pwd)/$(basename "$RUSTMETRICS_BIN")"
else
  BIN="$RUSTMETRICS_BIN"
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

LAST_RC=0
capture_rc() {
  set +e
  "$@"
  LAST_RC=$?
  set -e
}

SKIPS=0
SKIP_NOTES=()
skip_or_fail() {
  local reason="$1"
  if [ "$REQUIRE_ALL" = "1" ]; then
    fail "scenario skipped under strict mode (RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1): $reason"
  fi
  SKIPS=$((SKIPS + 1))
  SKIP_NOTES+=("$reason")
  echo "SKIP: $reason" >&2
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
assert d["coverage"] is not None and d["coverage"]["line_rate"] >= 0.90, d.get("coverage")
PY

HELP_TEXT="$("$BIN" --help)"
has_agent_format() {
  # clap wraps the long --format value list onto following indented lines.
  printf '%s\n' "$HELP_TEXT" | grep -A 5 -- '--format <' | grep -q 'agent'
}
has_update_baseline() {
  printf '%s\n' "$HELP_TEXT" | grep -q -- '--update-baseline' \
    && printf '%s\n' "$HELP_TEXT" | grep -q -- '--baseline-keys' \
    && printf '%s\n' "$HELP_TEXT" | grep -q -- '--allow-lower'
}
has_workspace() {
  printf '%s\n' "$HELP_TEXT" | grep -q -- '--workspace'
}

echo "== Scenario: brownfield-ratchet =="
BROWN_DIR="$ROOT/examples/brownfield-ratchet"
capture_rc "$BIN" "$BROWN_DIR" --format json --output "$TMP_DIR/brown-base.json"
[ "$LAST_RC" -eq 0 ] || fail "brownfield initial 0.55 gate expected exit 0, got $LAST_RC"
python3 - "$TMP_DIR/brown-base.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["threshold_violations"] == [], d["threshold_violations"]
assert d["coverage"] is not None and d["coverage"]["line_rate"] >= 0.55, d.get("coverage")
PY
if has_update_baseline; then
  RUSTMETRICS_BIN="$BIN" bash "$ROOT/examples/brownfield-ratchet/verify-ratchet-walkthrough.sh"
else
  skip_or_fail "requires --update-baseline (merged on main, absent on older binaries); initial 0.55 brownfield gate ran for real"
fi

echo "== Scenario: monorepo-overrides =="
MONO_DIR="$ROOT/examples/monorepo-overrides"
capture_rc "$BIN" "$MONO_DIR" --no-coverage --config "$MONO_DIR/rustmetrics.toml" --format json --output "$TMP_DIR/mono.json"
[ "$LAST_RC" -eq 0 ] || fail "monorepo base gate expected exit 0, got $LAST_RC"
python3 - "$TMP_DIR/mono.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["threshold_violations"] == [], d["threshold_violations"]
PY
if has_workspace; then
  # Coverage enabled: legacy-adapter has real line rate below root 0.80, so this run
  # only passes when [[overrides]] actually lowers its effective floor.
  capture_rc "$BIN" "$MONO_DIR" --workspace --config "$MONO_DIR/rustmetrics-overrides.toml" --format json --output "$TMP_DIR/mono-overrides.json"
  [ "$LAST_RC" -eq 0 ] || fail "monorepo --workspace override gate expected exit 0 (overrides must apply), got $LAST_RC"
  python3 - "$TMP_DIR/mono-overrides.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["threshold_violations"] == [], d["threshold_violations"]
# Soft per-member introspection guarded by field presence (#55 schema may vary);
# hard non-vacuity comes from negative control below (must exit 1 without overrides).
members = d.get("members")
if isinstance(members, list):
    for m in members:
        if not isinstance(m, dict) or m.get("name") != "legacy-adapter":
            continue
        cov = m.get("coverage")
        if isinstance(cov, dict) and isinstance(cov.get("line_rate"), (int, float)):
            assert cov["line_rate"] < 0.80, cov
        th = m.get("thresholds")
        if isinstance(th, dict) and isinstance(th.get("min_line_coverage"), (int, float)):
            assert th["min_line_coverage"] < 0.80, th
PY
  # Negative control: identical root thresholds WITHOUT [[overrides]] MUST fail on legacy-adapter.
  cat > "$TMP_DIR/mono-no-overrides.toml" <<'TOML'
[thresholds]
min_line_coverage = 0.80
max_function_lines = 100
max_dead_code_items = 0
TOML
  capture_rc "$BIN" "$MONO_DIR" --workspace --config "$TMP_DIR/mono-no-overrides.toml" --format json --output "$TMP_DIR/mono-no-overrides.json"
  if [ "$LAST_RC" -eq 0 ]; then
    fail "monorepo config without [[overrides]] unexpectedly passed — overrides cannot be proven non-vacuous"
  fi
  [ "$LAST_RC" -eq 1 ] || fail "monorepo negative control expected exit 1 (violations), got $LAST_RC"
  python3 - "$TMP_DIR/mono-no-overrides.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["threshold_violations"], "expected threshold_violations without overrides"
PY
  echo "   monorepo per-crate override positive + negative control checks passed"
else
  skip_or_fail "requires --workspace per-member overrides (merged on main, absent on older binaries); monorepo base gate ran for real"
fi

echo "== Scenario: llm-loop =="
LLM_DIR="$ROOT/examples/llm-loop"
if has_agent_format; then
  capture_rc "$BIN" "$LLM_DIR" --format agent --no-coverage --output "$TMP_DIR/llm-loop.agent.md"
  [ "$LAST_RC" -eq 1 ] || fail "llm-loop expected exit 1 on intentional violations, got $LAST_RC"
  python3 "$LLM_DIR/check_golden.py" "$TMP_DIR/llm-loop.agent.md" "$LLM_DIR/expected-first-run.agent.md"
else
  # Real fallback check for binaries without --format agent: verify 3-violation JSON findings, never a fake pass.
  capture_rc "$BIN" "$LLM_DIR" --no-coverage --format json --output "$TMP_DIR/llm-json.json"
  [ "$LAST_RC" -eq 1 ] || fail "llm-loop JSON fallback expected exit 1 on intentional violations, got $LAST_RC"
  python3 - "$TMP_DIR/llm-json.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
v = d["threshold_violations"]
assert len(v) == 3, f"expected exactly 3 llm-loop violations, got {len(v)}: {v}"
PY
  skip_or_fail "requires --format agent (merged on main, absent on older binaries); real JSON 3-violation findings verified above"
fi

echo "examples/run-all.sh: all non-skipped scenarios passed (skips=$SKIPS)"
if [ "$SKIPS" -gt 0 ]; then
  echo "NOTE: skipped scenarios (set RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1 to fail on skips):" >&2
  for note in "${SKIP_NOTES[@]}"; do
    echo "  - $note" >&2
  done
fi
if [ "$SKIPS" -gt 0 ] && [ "$REQUIRE_ALL" = "1" ]; then
  exit 1
fi
