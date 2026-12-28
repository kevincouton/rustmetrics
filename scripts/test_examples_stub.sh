#!/usr/bin/env bash
# Verifies examples/run-all.sh control flow with a spec-conformant stub `rustmetrics`:
# - full stub passes strict (RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1) with zero skips
# - partial stub (pre-Wave-B flags hidden) fails strict mode and fails closed on skips
# - partial stub non-strict passes with explicit SKIP notices (pre-rebase behavior)
# - unexpected scenario failures (greenfield gate, walkthrough) fail run-all.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

bash -n examples/run-all.sh
bash -n examples/agent-loop.sh
bash -n examples/pre-commit.sh
bash -n examples/pre-push.sh
bash -n examples/brownfield-ratchet/verify-ratchet-walkthrough.sh

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

STUB="$TMP_DIR/rustmetrics"
cat > "$STUB" <<'SH'
#!/usr/bin/env bash
set -euo pipefail

if [ "${1:-}" = "--help" ]; then
  echo "Usage: rustmetrics [CRATE_ROOT] [OPTIONS]"
  if [ "${STUB_HIDE_WAVE_B:-0}" = "1" ]; then
    echo "      --format <FORMAT>  human, json, markdown, html, sarif"
  else
    echo "      --format <FORMAT>  human, json, markdown, html, sarif, agent, junit"
    echo "      --update-baseline"
    echo "      --allow-lower"
    echo "      --baseline-keys <KEYS>"
    echo "      --precision <N>"
    echo "      --workspace"
  fi
  exit 0
fi

format="human"
out=""
crate=""
cfg=""
workspace=0
update=0
allow_lower=0
prev=""
for arg in "$@"; do
  if [ "$prev" = "--format" ]; then format="$arg"; fi
  if [ "$prev" = "--output" ]; then out="$arg"; fi
  if [ "$prev" = "--config" ]; then cfg="$arg"; fi
  case "$arg" in
    --update-baseline) update=1 ;;
    --allow-lower) allow_lower=1 ;;
    --workspace) workspace=1 ;;
    --*) ;;
    *)
      if [ "$prev" != "--format" ] && [ "$prev" != "--output" ] && [ "$prev" != "--config" ] && [ "$prev" != "--baseline-keys" ] && [ "$prev" != "--precision" ] && [ "$prev" != "--diff-base" ]; then
        if [ -z "$crate" ]; then crate="$arg"; fi
      fi
      ;;
  esac
  prev="$arg"
done
crate="${crate:-.}"

emit() {
  if [ -n "$out" ]; then
    printf '%s' "$1" > "$out"
  else
    printf '%s\n' "$1"
  fi
}

if [ "${STUB_FORCE_GREENFIELD_FAIL:-0}" = "1" ] && [ -d "$crate/src" ] && [ -f "$crate/tests/bin.rs" ]; then
  emit '{"threshold_violations":[{"threshold":"stub"}]}'
  exit 1
fi

if [ -d "$crate/walkthrough" ]; then
  measured=$(python3 - "$crate" <<'PY'
import pathlib, sys
w = pathlib.Path(sys.argv[1]) / "tests" / "extended.rs"
print(0.8648648648648648 if w.exists() else 0.5675675675675675)
PY
)
  cfg="$crate/rustmetrics.toml"
  if [ "$update" -eq 1 ]; then
    if [ "${STUB_FAIL_WALKTHROUGH:-0}" = "1" ]; then
      echo "simulated walkthrough tool failure" >&2
      exit 3
    fi
    python3 - "$cfg" "$measured" "$allow_lower" <<'PY'
import math, pathlib, re, sys
path, measured, allow = pathlib.Path(sys.argv[1]), float(sys.argv[2]), sys.argv[3] == "1"
text = path.read_text()
m = re.search(r"(?m)^min_line_coverage\s*=\s*([0-9.]+)", text)
assert m, "min_line_coverage missing"
cur = float(m.group(1))
new = math.floor(measured * 100.0 + 1e-9) / 100.0
if new < cur - 1e-12 and not allow:
    print(f"refusing to lower min_line_coverage {cur} -> {new}", file=sys.stderr)
    raise SystemExit(1)
def repl(match):
    return f"min_line_coverage = {new:.2f}{match.group(1)}"
text = re.sub(r"(?m)^min_line_coverage\s*=\s*[0-9.]+([^\n]*)", repl, text)
path.write_text(text)
print(f"min_line_coverage: {cur} -> {new:.2f}")
PY
    exit 0
  fi
  python3 - "$cfg" "$measured" "$out" "$format" <<'PY'
import json, pathlib, re, sys
cfg, measured, out, fmt = pathlib.Path(sys.argv[1]), float(sys.argv[2]), sys.argv[3], sys.argv[4]
m = re.search(r"(?m)^min_line_coverage\s*=\s*([0-9.]+)", cfg.read_text())
gate = float(m.group(1))
ok = gate <= measured + 1e-12
payload = {"coverage": {"line_rate": measured}, "threshold_violations": [] if ok else [{"threshold": "min_line_coverage", "actual": measured, "limit": gate}]}
text = json.dumps(payload) if fmt == "json" else "human summary"
if out:
    pathlib.Path(out).write_text(text)
else:
    print(text)
raise SystemExit(0 if ok else 1)
PY
  exit $?
fi

if [ "$workspace" -eq 1 ]; then
  if [ -n "$cfg" ] && [ -f "$cfg" ] && ! grep -q '^\[\[overrides\]\]' "$cfg"; then
    emit '{"threshold_violations":[{"threshold":"min_line_coverage","member":"legacy-adapter"}],"coverage":{"line_rate":0.42}}'
    exit 1
  fi
  emit '{"threshold_violations":[],"coverage":{"line_rate":0.90},"members":[{"name":"monorepo-demo","thresholds":{"min_line_coverage":0.80},"coverage":{"line_rate":1.0}},{"name":"legacy-adapter","thresholds":{"min_line_coverage":0.10},"coverage":{"line_rate":0.42}},{"name":"core-calc","thresholds":{"min_line_coverage":0.80},"coverage":{"line_rate":1.0}}]}'
  exit 0
fi

if [ -f "$crate/expected-first-run.agent.md" ]; then
  if [ "$format" = "agent" ]; then
    emit "$(cat "$crate/expected-first-run.agent.md")"
  else
    emit '{"threshold_violations":[{"threshold":"max_function_lines"},{"threshold":"max_dead_code_items"},{"threshold":"max_unused_deps"}]}'
  fi
  exit 1
fi

emit '{"coverage":{"line_rate":0.98},"threshold_violations":[]}'
exit 0
SH
chmod +x "$STUB"

echo "== Stub positive: full capabilities pass strict REQUIRE_ALL=1 with 0 skips =="
out="$(RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1 RUSTMETRICS_BIN="$STUB" bash examples/run-all.sh)"
printf '%s\n' "$out" | grep -q "(skips=0)" || { printf '%s\n' "$out" >&2; exit 1; }

echo "== Stub positive: full capabilities pass non-strict default =="
RUSTMETRICS_BIN="$STUB" bash examples/run-all.sh >/dev/null

echo "== Partial stub strict: hidden Wave B flags must FAIL when REQUIRE_ALL=1 =="
if STUB_HIDE_WAVE_B=1 RUSTMETRICS_EXAMPLES_REQUIRE_ALL=1 RUSTMETRICS_BIN="$STUB" bash examples/run-all.sh >"$TMP_DIR/part-strict.out" 2>"$TMP_DIR/part-strict.err"; then
  echo "partial-stub strict check failed: run-all.sh exited 0 with skipped scenarios" >&2
  exit 1
fi
grep -q "scenario skipped under strict mode" "$TMP_DIR/part-strict.err"

echo "== Partial stub --require-all flag also fails on skips =="
if STUB_HIDE_WAVE_B=1 RUSTMETRICS_BIN="$STUB" bash examples/run-all.sh --require-all >"$TMP_DIR/part-flag.out" 2>"$TMP_DIR/part-flag.err"; then
  echo "--require-all check failed: run-all.sh exited 0 with skipped scenarios" >&2
  exit 1
fi
grep -q "scenario skipped under strict mode" "$TMP_DIR/part-flag.err"

echo "== Partial stub non-strict: pre-rebase behavior passes with 3 explicit SKIP notices =="
STUB_HIDE_WAVE_B=1 RUSTMETRICS_BIN="$STUB" bash examples/run-all.sh >"$TMP_DIR/part-nonstrict.out" 2>"$TMP_DIR/part-nonstrict.err"
grep -q "(skips=3)" "$TMP_DIR/part-nonstrict.out"
grep -q "SKIP: requires --update-baseline" "$TMP_DIR/part-nonstrict.err"
grep -q "SKIP: requires --workspace" "$TMP_DIR/part-nonstrict.err"
grep -q "SKIP: requires --format agent" "$TMP_DIR/part-nonstrict.err"

echo "== Negative check: unexpected greenfield failure must make run-all.sh fail =="
if STUB_FORCE_GREENFIELD_FAIL=1 RUSTMETRICS_BIN="$STUB" bash examples/run-all.sh >/dev/null 2>"$TMP_DIR/neg.err"; then
  echo "stub negative check failed: run-all.sh exited 0 on forced gate failure" >&2
  exit 1
fi
grep -q "expected exit 0" "$TMP_DIR/neg.err"

echo "== Negative check: walkthrough tool failure is never swallowed as a skip =="
if STUB_FAIL_WALKTHROUGH=1 RUSTMETRICS_BIN="$STUB" bash examples/run-all.sh >/dev/null 2>"$TMP_DIR/walk-neg.err"; then
  echo "walkthrough failure check failed: run-all.sh exited 0 on walkthrough failure" >&2
  exit 1
fi

echo "scripts/test_examples_stub.sh: stub positive + strict-skip + fail-closed negative tests PASSED"
