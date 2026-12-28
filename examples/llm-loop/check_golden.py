#!/usr/bin/env python3
"""Verify normalized golden + contract invariants for llm-loop `--format agent --no-coverage`.

Usage: check_golden.py <actual_raw_report> <golden_file>

Set UPDATE_GOLDEN=1 to regenerate <golden_file> from <actual_raw_report> after checking
structural invariants (use when an upstream #40 formatting change is intentionally adopted).
"""
from __future__ import annotations

import difflib
import os
import pathlib
import re
import sys


def normalize(text: str) -> str:
    lines: list[str] = []
    for line in text.splitlines():
        if line.startswith("Scope:"):
            line = re.sub(r"base_diff:\s*\S+", "base_diff: <base>", line)
            line = re.sub(r"Scope:\s*[^|]+", "Scope: . ", line)
        line = line.replace("./Cargo.toml", "Cargo.toml")
        # Auto-derived rerun command embeds absolute crate_root; normalize only that path token.
        line = re.sub(r"^(\d+\.\s+Run:\s+rustmetrics\s+)\S*/examples/llm-loop\b", r"\1.", line)
        line = re.sub(r"rustmetrics\s+v?\d+\.\d+\.\d+", "rustmetrics <version>", line)
        lines.append(line.rstrip())
    return "\n".join(lines).strip() + "\n"


def check_contract(text: str) -> None:
    errors: list[str] = []
    if "# RUSTMETRICS RESULT" not in text or "FAIL" not in text:
        errors.append("missing FAIL result header")
    for needle in (
        "oversized_report",
        "138",
        "src/bad.rs",
        "unused_cache_key",
        "itoa",
        "llm-loop-demo",
        "function_size",
        "dead_code",
        "unused_deps",
        "#[allow(dead_code)]",
        "--format agent",
    ):
        if needle not in text:
            errors.append(f"missing expected finding/contract text: {needle!r}")
    if "100" not in text:
        errors.append("missing max_function_lines limit (100) in report")

    # Passing functions must never be listed as size bullets (only over-limit functions).
    size_bullets = [ln for ln in text.splitlines() if "->" in ln and "lines" in ln]
    if not size_bullets:
        errors.append("no function-size bullet lines with line counts found")
    for bullet in size_bullets:
        if "oversized_report" not in bullet:
            errors.append(f"non-violating function listed in size bullets: {bullet}")

    # No source code bodies by default (opt-in snippets stay OFF).
    for source_leak in (
        "step_15.wrapping_add",
        "wrapping_mul(31)",
        "let tag_a = format!",
        "pub fn oversized_report(",
    ):
        if source_leak in text:
            errors.append(f"source body leaked without --include-snippets: {source_leak!r}")

    lowered = text.lower()
    if "never" not in lowered or "threshold" not in lowered:
        errors.append("missing anti-gaming threshold instruction")
    if "re-verify" not in lowered and "re-run" not in lowered and "re_run" not in lowered:
        errors.append("missing re-verify / re-run loop instructions")

    if errors:
        for err in errors:
            print(f"contract check failed: {err}", file=sys.stderr)
        raise SystemExit(2)


def main() -> int:
    if len(sys.argv) != 3:
        print("usage: check_golden.py <actual_raw_report> <golden_file>", file=sys.stderr)
        return 2
    actual_path = pathlib.Path(sys.argv[1])
    golden_path = pathlib.Path(sys.argv[2])
    raw = actual_path.read_text(encoding="utf-8")
    check_contract(raw)
    normalized = normalize(raw)

    if os.environ.get("UPDATE_GOLDEN") == "1":
        golden_path.write_text(normalized, encoding="utf-8")
        print(f"updated golden {golden_path} from normalized actual output")
        return 0

    expected = normalize(golden_path.read_text(encoding="utf-8"))
    if normalized != expected:
        diff = "\n".join(
            difflib.unified_diff(
                expected.splitlines(),
                normalized.splitlines(),
                fromfile="expected-golden",
                tofile="actual-normalized",
                lineterm="",
            )
        )
        print(diff, file=sys.stderr)
        print(
            "golden mismatch: review the diff above; if this matches an intentional upstream "
            "#40 formatting change, run UPDATE_GOLDEN=1 bash examples/run-all.sh and commit "
            "the regenerated examples/llm-loop/expected-first-run.agent.md.",
            file=sys.stderr,
        )
        return 1
    print("llm-loop golden and contract checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
