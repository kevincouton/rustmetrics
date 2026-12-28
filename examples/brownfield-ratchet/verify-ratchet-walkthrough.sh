#!/usr/bin/env bash
# Verifies the brownfield-ratchet README walkthrough end-to-end on a temporary copy
# (never mutates the checked-in example directory).
set -euo pipefail

RUSTMETRICS_BIN="${RUSTMETRICS_BIN:-target/debug/rustmetrics}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ -f "$RUSTMETRICS_BIN" ]; then
  BIN_DIR="$(cd "$(dirname "$RUSTMETRICS_BIN")" && pwd)"
  BIN="$BIN_DIR/$(basename "$RUSTMETRICS_BIN")"
else
  BIN="$RUSTMETRICS_BIN"
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT
WORK="$TMP_DIR/crate"
mkdir -p "$WORK"
cp "$HERE/Cargo.toml" "$HERE/rustmetrics.toml" "$WORK/"
cp -R "$HERE/src" "$WORK/src"
cp -R "$HERE/tests" "$WORK/tests"
cp -R "$HERE/walkthrough" "$WORK/walkthrough"

run_expect() {
  local expected="$1"
  shift
  local rc=0
  "$@" || rc=$?
  if [ "$rc" -ne "$expected" ]; then
    echo "expected exit $expected, got $rc from: $*" >&2
    exit 1
  fi
}

read_gate() {
  python3 - "$WORK/rustmetrics.toml" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
m = re.search(r"(?m)^min_line_coverage\s*=\s*([0-9.]+)", text)
assert m, "min_line_coverage key not found"
print(m.group(1))
PY
}

measure_rate() {
  local json_out="$TMP_DIR/measured.json"
  run_expect 0 "$BIN" "$WORK" --format json --output "$json_out"
  python3 - "$json_out" <<'PY'
import json, sys
data = json.load(open(sys.argv[1], encoding="utf-8"))
rate = data["coverage"]["line_rate"]
assert rate is not None
print(rate)
PY
}

check_config_integrity() {
  python3 - "$HERE/rustmetrics.toml" "$WORK/rustmetrics.toml" <<'PY'
import difflib, re, sys
orig_path, cur_path = sys.argv[1], sys.argv[2]
orig = open(orig_path, encoding="utf-8").read()
cur = open(cur_path, encoding="utf-8").read()
pat = re.compile(r"(?m)^min_line_coverage\s*=\s*[0-9.]+")
assert len(pat.findall(orig)) == 1, "pristine config must have one min_line_coverage"
assert len(pat.findall(cur)) == 1, "updated config must have one min_line_coverage"
mask = lambda s: pat.sub("min_line_coverage = <NUM>", s)
masked_orig, masked_cur = mask(orig), mask(cur)
if masked_cur != masked_orig:
    diff = "\n".join(difflib.unified_diff(
        masked_orig.splitlines(), masked_cur.splitlines(),
        fromfile="pristine-masked", tofile="updated-masked", lineterm="",
    ))
    raise AssertionError(f"non-numeric config content changed outside min_line_coverage:\n{diff}")
PY
}

sha256_file() {
  python3 - "$1" <<'PY'
import hashlib, pathlib, sys
print(hashlib.sha256(pathlib.Path(sys.argv[1]).read_bytes()).hexdigest())
PY
}

echo "1/5 initial ratchet gate (min_line_coverage = 0.55) passes"
run_expect 0 "$BIN" "$WORK"
R1="$(measure_rate)"
echo "   measured initial coverage rate: $R1"

echo "2/5 --update-baseline pins today's floor (rounded down, comments preserved)"
run_expect 0 "$BIN" "$WORK" --update-baseline --baseline-keys min_line_coverage --precision 2
G1="$(read_gate)"
check_config_integrity
run_expect 0 "$BIN" "$WORK"
echo "   pinned gate: $G1"

echo "3/5 add tests from walkthrough/extended_tests.rs and ratchet up past 0.60"
cp "$WORK/walkthrough/extended_tests.rs" "$WORK/tests/extended.rs"
run_expect 0 "$BIN" "$WORK" --update-baseline --baseline-keys min_line_coverage --precision 2
G2="$(read_gate)"
check_config_integrity
python3 - "$G1" "$G2" <<'PY'
import sys
g1, g2 = float(sys.argv[1]), float(sys.argv[2])
assert g2 > g1, f"gate did not rise: {g1} -> {g2}"
assert g2 >= 0.60, f"expected ratchet to reach >= 0.60, got {g2}"
print(f"   ratcheted {g1} -> {g2} (>= 0.60)")
PY
run_expect 0 "$BIN" "$WORK"

echo "4/5 lower measured coverage refuses --update-baseline without --allow-lower (bytes unchanged)"
rm "$WORK/tests/extended.rs"
BEFORE_SHA="$(sha256_file "$WORK/rustmetrics.toml")"
if "$BIN" "$WORK" --update-baseline --baseline-keys min_line_coverage --precision 2 >/dev/null 2>"$TMP_DIR/refuse.err"; then
  echo "expected --update-baseline to refuse lowering gate" >&2
  exit 1
fi
AFTER_SHA="$(sha256_file "$WORK/rustmetrics.toml")"
if [ "$BEFORE_SHA" != "$AFTER_SHA" ]; then
  echo "rustmetrics.toml changed during refused baseline update" >&2
  exit 1
fi

echo "5/5 --allow-lower explicitly permits lowering; restoring tests ratchets back up"
run_expect 0 "$BIN" "$WORK" --update-baseline --allow-lower --baseline-keys min_line_coverage --precision 2
G3="$(read_gate)"
python3 - "$G3" "$G2" <<'PY'
import sys
g3, g2 = float(sys.argv[1]), float(sys.argv[2])
assert g3 < g2, f"--allow-lower did not lower gate: {g3} vs {g2}"
PY
run_expect 0 "$BIN" "$WORK"
cp "$WORK/walkthrough/extended_tests.rs" "$WORK/tests/extended.rs"
run_expect 0 "$BIN" "$WORK" --update-baseline --baseline-keys min_line_coverage --precision 2
G4="$(read_gate)"
check_config_integrity
run_expect 0 "$BIN" "$WORK"

echo "brownfield-ratchet walkthrough OK (0.55 -> $G1 -> $G2 -> allow-lower $G3 -> $G4)"
