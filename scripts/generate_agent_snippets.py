#!/usr/bin/env python3
"""Generate canonical agent config snippets from a single source of truth.

Usage:
    python3 scripts/generate_agent_snippets.py          # write snippet files
    python3 scripts/generate_agent_snippets.py --check  # fail if files drifted
"""
from __future__ import annotations

import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SNIPPETS = ROOT / "docs" / "agents" / "snippets"

# Keep exit codes in sync with issue #37 standard taxonomy (src/main.rs after Wave A).
EXIT_CODE_LINE = (
    "- Exit codes: 0 = pass; 1 = threshold violations (edit code/tests and re-run); "
    "2 = config/CLI error; 3 = missing/broken external tool; 4 = timeout."
)

CONTRACT = f"""## Rust quality gate (rustmetrics)
- Verify changes with: `rustmetrics . --format agent --diff-base origin/main` (requires `cargo-llvm-cov`; add `--no-coverage` only for quick iteration).
{EXIT_CODE_LINE}
- Never lower thresholds in `rustmetrics.toml`, never add `#[allow(dead_code)]` or `#[allow(clippy::...)]` to silence findings, and never delete/ignore tests just to pass. If a gate seems wrong, stop and explain why to the user.
- In `agent` output, function-size failures list only over-limit functions; fix by extracting cohesive helpers and re-running tests.
- Stop after 3 fix-and-verify iterations if still failing and report the remaining violations verbatim.
"""

CURSOR_FRONTMATTER = (
    "---\n"
    "description: Run rustmetrics quality gates and fix findings without weakening thresholds\n"
    'globs: ["**/*.rs"]\n'
    "alwaysApply: false\n"
    "---\n\n"
)


def targets() -> dict[pathlib.Path, str]:
    return {
        SNIPPETS / "CLAUDE.md.snippet": CONTRACT,
        SNIPPETS / "AGENTS.md.snippet": CONTRACT,
        SNIPPETS / ".cursor" / "rules" / "rustmetrics.mdc": CURSOR_FRONTMATTER + CONTRACT,
    }


def main() -> int:
    check = "--check" in sys.argv[1:]
    failed = False
    for path, content in targets().items():
        if check:
            actual = path.read_text() if path.is_file() else None
            if actual != content:
                print(f"snippet drifted from generator: {path.relative_to(ROOT)}", file=sys.stderr)
                failed = True
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content)
            print(f"wrote {path.relative_to(ROOT)}")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
