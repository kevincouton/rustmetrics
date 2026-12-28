#!/usr/bin/env bash
# Bounded closed-loop runner for `rustmetrics --format agent` with no LLM SDK dependency.
#
# Behavior by exit code (standard exit-code taxonomy, issue #37):
#   0 -> status=pass, exit 0 immediately
#   1 -> threshold violations: report ready for agent; retry up to MAX_ITERATIONS
#        (running AGENT_FIX_CMD between attempts when set), else status=exhausted, exit 1
#   2 -> config/CLI error: fail fast, status=config_error, exit 2 (never edit source)
#   3 -> tool/environment error: fail fast, status=tool_error, exit 3 (fix environment)
#   4 -> timeout: fail fast, status=timeout, exit 4 (adjust timeout_secs / budget)
#
# Stdout contract: exactly one machine-readable line for wrapper harnesses:
#   rustmetrics_loop status=<s> attempt=<n> max_iterations=<m> exit_code=<rc> report=<path>
# Progress messages and rustmetrics diagnostics go to stderr; report goes to REPORT_FILE.
set -uo pipefail

MAX_ITERATIONS="${MAX_ITERATIONS:-3}"
CRATE_ROOT="${CRATE_ROOT:-.}"
REPORT_FILE="${REPORT_FILE:-report.llm.md}"
RUSTMETRICS_BIN="${RUSTMETRICS_BIN:-rustmetrics}"
DIFF_BASE="${DIFF_BASE:-}"
AGENT_FIX_CMD="${AGENT_FIX_CMD:-}"

report_token="$(printf '%q' "$REPORT_FILE")"

case "$MAX_ITERATIONS" in
  ''|0|*[!0-9]*)
    echo "agent-loop.sh: MAX_ITERATIONS must be a positive integer (got '$MAX_ITERATIONS')" >&2
    printf 'rustmetrics_loop status=invalid_budget attempt=0 max_iterations=0 exit_code=2 report=%s\n' "$report_token"
    exit 2
    ;;
esac

emit_status() {
  printf 'rustmetrics_loop status=%s attempt=%s max_iterations=%s exit_code=%s report=%s\n' \
    "$1" "$attempt" "$MAX_ITERATIONS" "$2" "$report_token"
}

cmd_args=("$CRATE_ROOT" "--format" "agent" "--output" "$REPORT_FILE")
if [ -n "$DIFF_BASE" ]; then
  cmd_args+=("--diff-base" "$DIFF_BASE")
fi

attempt=1
while [ "$attempt" -le "$MAX_ITERATIONS" ]; do
  rc=0
  "$RUSTMETRICS_BIN" "${cmd_args[@]}" "$@" 1>&2 || rc=$?
  case "$rc" in
    0)
      echo "agent-loop.sh: PASS on attempt $attempt" >&2
      emit_status pass 0
      exit 0
      ;;
    1)
      if [ "$attempt" -lt "$MAX_ITERATIONS" ]; then
        echo "agent-loop.sh: violations on attempt $attempt/$MAX_ITERATIONS; report at $REPORT_FILE" >&2
        if [ -n "$AGENT_FIX_CMD" ]; then
          fix_rc=0
          RUSTMETRICS_REPORT="$REPORT_FILE" bash -c "$AGENT_FIX_CMD" _ "$REPORT_FILE" 1>&2 || fix_rc=$?
          if [ "$fix_rc" -ne 0 ]; then
            echo "agent-loop.sh: AGENT_FIX_CMD failed with exit $fix_rc" >&2
            emit_status fix_failed "$fix_rc"
            exit "$fix_rc"
          fi
        fi
      else
        echo "agent-loop.sh: iteration budget exhausted after $MAX_ITERATIONS attempts" >&2
        emit_status exhausted 1
        exit 1
      fi
      ;;
    2)
      echo "agent-loop.sh: config/CLI error (exit 2); not retrying or editing source" >&2
      emit_status config_error 2
      exit 2
      ;;
    3)
      echo "agent-loop.sh: tool/environment error (exit 3); fix environment before re-running" >&2
      emit_status tool_error 3
      exit 3
      ;;
    4)
      echo "agent-loop.sh: timeout (exit 4); raise timeout_secs or reduce scope" >&2
      emit_status timeout 4
      exit 4
      ;;
    *)
      echo "agent-loop.sh: unexpected exit code $rc; failing fast" >&2
      emit_status unexpected_exit "$rc"
      exit "$rc"
      ;;
  esac
  attempt=$((attempt + 1))
done

emit_status exhausted 1
exit 1
