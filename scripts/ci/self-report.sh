    #!/usr/bin/env bash
    # Self-hosted CI report for rustmetrics (alternative to GitHub Actions).
    # Generates docs/report.json, docs/report.html, docs/badge.json, and refreshes the site.
    #
    # Usage:
    #   scripts/ci/self-report.sh             # generate local artifacts only
    #   scripts/ci/self-report.sh --publish   # commit+push report artifacts and post a commit status
    set -euo pipefail

    ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
    cd "$ROOT"

    PUBLISH=0
    if [ "${1:-}" = "--publish" ]; then
      PUBLISH=1
    fi

    export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
    export PATH="$HOME/.cargo/bin:$PATH"

    BIN="target/release/rustmetrics"
    cargo build --release --locked

    # Run once for JSON (machine source of truth), then render HTML from the same flags.
    set +e
    "$BIN" . --format json --output docs/report.json
    RC_JSON=$?
    set -e
    if ! python3 -c 'import json,sys; d=json.load(open("docs/report.json")); assert "threshold_violations" in d' 2>/dev/null; then
      echo "rustmetrics failed to produce a valid JSON report (exit $RC_JSON)" >&2
      exit 1
    fi

    set +e
    "$BIN" . --format html --output docs/report.html
    set -e

    python3 tools/generate_site.py

    eval "$(RM_JSON_RC="$RC_JSON" python3 - <<'PY'
import json, os
d = json.load(open("docs/report.json"))
cov = d.get("coverage") or {}
pct = 100.0 * float(cov.get("line_rate", 0.0))
v = len(d.get("threshold_violations", []))
dead = len(d.get("dead_code", []))
state = "success" if v == 0 and int(os.environ["RM_JSON_RC"]) == 0 else "failure"
print(f"RM_PCT={pct:.1f}")
print(f"RM_VIOLATIONS={v}")
print(f"RM_DEAD={dead}")
print(f"RM_STATE={state}")
PY
)"
    echo "Self-report: ${RM_PCT}% line coverage, ${RM_DEAD} dead-code items, ${RM_VIOLATIONS} violation(s) -> ${RM_STATE}"

    if [ "$PUBLISH" -eq 1 ]; then
      git add docs/report.json docs/report.html docs/badge.json docs/site-data.json docs/index.html docs/og-image.png docs/sitemap.xml docs/robots.txt
      if ! git diff --cached --quiet; then
        git commit -m "chore(report): refresh rustmetrics self-report and Pages"
      fi
      git push origin HEAD:main
      SHA="$(git rev-parse HEAD)"
      REPO_SLUG="${GITHUB_REPOSITORY:-kevincouton/rustmetrics}"
      gh api "repos/${REPO_SLUG}/statuses/${SHA}"         -f state="${RM_STATE}"         -f target_url="https://kevincouton.github.io/rustmetrics/report.html"         -f context="rustmetrics/self-report"         -f description="${RM_PCT}% line coverage · ${RM_DEAD} dead items · ${RM_VIOLATIONS} violations" >/dev/null
      echo "Posted commit status on ${SHA}"
    fi
