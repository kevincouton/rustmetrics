#!/usr/bin/env bash
# Pre-Wave-B verification of examples/run-all.sh using a spec-conformant stub `rustmetrics`.
# Verifies script logic, expected exit-code assertions, golden comparison, and --update-baseline
# walkthrough control flow (including fail-closed behavior on an unexpected failure).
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
  echo "      --format <FORMAT>  human, json, markdown, html, sarif, agent, junit"
  echo "      --update-baseline"
  echo "      --allow-lower"
  echo "      --baseline-keys <KEYS>"
  echo "      --precision <N>"
  echo "      --workspace"
  exit 0
fi

format="human"
out=""
crate=""
update=0
allow_lower=0
prev=""
for arg in "$@"; do
  if [ "$prev" = "--format" ]; then format="$arg"; fi
  if [ "$prev" = "--output" ]; then out="$arg"; fi
  case "$arg" in
    --update-baseline) update=1 ;;
    --allow-lower) allow_lower=1 ;;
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
    printf '%s' "$1"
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

if [ -f "$crate/expected-first-run.agent.md" ]; then
  emit "$(cat "$crate/expected-first-run.agent.md")"
  exit 1
fi

emit '{"coverage":{"line_rate":0.98},"threshold_violations":[]}'
exit 0
SH
chmod +x "$STUB"

echo "== Stub run: examples/run-all.sh should PASS =="
RUSTMETRICS_BIN="$STUB" bash examples/run-all.sh

echo "== Negative check: unexpected greenfield failure must make run-all.sh fail =="
if STUB_FORCE_GREENFIELD_FAIL=1 RUSTMETRICS_BIN="$STUB" bash examples/run-all.sh >/dev/null 2>"$TMP_DIR/neg.err"; then
  echo "stub negative check failed: run-all.sh exited 0 on forced gate failure" >&2
  exit 1
fi
grep -q "expected exit 0" "$TMP_DIR/neg.err"

echo "scripts/test_examples_stub.sh: stub positive + fail-closed negative tests PASSED"
