#!/usr/bin/env python3
"""Validate SARIF files against the official OASIS SARIF 2.1.0 JSON Schema.

Schema file is vendored at scripts/sarif-2.1.0.schema.json with a pinned SHA-256.
Full validation uses Python `jsonschema` (Draft-04 per official SARIF 2.1.0 schema)
when installed; `--require-jsonschema` fails closed if `jsonschema` is unavailable.
Even without `jsonschema`, a stdlib structural conformance check always runs so the
script never silently exits 0 on malformed SARIF.
"""
from __future__ import annotations

import hashlib
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SCHEMA_PATH = ROOT / "scripts" / "sarif-2.1.0.schema.json"
SCHEMA_SHA256 = "c3b4bb2d6093897483348925aaa73af03b3e3f4bd4ca38cef26dcb4212a2682e"
FP_HEX = re.compile(r"^[0-9a-f]{16}$")


def structural_check(doc: object, label: str) -> list[str]:
    errs: list[str] = []
    if not isinstance(doc, dict):
        return [f"{label}: root must be an object"]
    if doc.get("version") != "2.1.0":
        errs.append(f"{label}: version must be '2.1.0'")
    if not isinstance(doc.get("$schema"), str):
        errs.append(f"{label}: missing $schema URL")
    runs = doc.get("runs")
    if not isinstance(runs, list) or not runs:
        return errs + [f"{label}: runs must be a non-empty array"]
    for r_idx, run in enumerate(runs):
        driver = (run.get("tool") or {}).get("driver") or {}
        rules = driver.get("rules")
        if not isinstance(driver.get("name"), str) or not isinstance(rules, list):
            errs.append(f"{label}: run {r_idx} missing tool.driver name/rules")
            continue
        rule_ids = [r.get("id") for r in rules]
        if len(rule_ids) != len(set(rule_ids)):
            errs.append(f"{label}: duplicate tool.driver.rules[].id")
        for r in rules:
            if not str(r.get("helpUri", "")).startswith("https://kevincouton.github.io/rustmetrics/#"):
                errs.append(f"{label}: rule {r.get('id')} missing valid helpUri")
        for res in run.get("results", []):
            rid = res.get("ruleId")
            if rid not in rule_ids:
                errs.append(f"{label}: result ruleId {rid!r} missing from driver.rules")
            level = res.get("level")
            if level not in ("error", "warning", "note"):
                errs.append(f"{label}: invalid result level {level!r}")
            fps = res.get("partialFingerprints", {})
            for k, v in fps.items():
                if not isinstance(v, str) or not FP_HEX.match(v):
                    errs.append(f"{label}: bad partialFingerprints[{k!r}]={v!r}")
            for loc in res.get("locations", []):
                phys = loc.get("physicalLocation", {})
                uri = phys.get("artifactLocation", {}).get("uri", "")
                if not uri or uri.startswith(("/", "file:", "\\")) or "\\" in uri or "://" in uri:
                    errs.append(f"{label}: non-relative or non-POSIX uri {uri!r}")
                reg = phys.get("region", {})
                if reg.get("startLine", 0) < 1 or reg.get("startColumn", 0) < 1:
                    errs.append(f"{label}: region startLine/startColumn must be >= 1")
    return errs


def main() -> int:
    args = [a for a in sys.argv[1:] if a != "--require-jsonschema"]
    require_js = "--require-jsonschema" in sys.argv[1:]
    if not args:
        print("usage: validate_sarif.py [--require-jsonschema] FILE.sarif [FILE2.sarif ...]", file=sys.stderr)
        return 2

    raw_schema = SCHEMA_PATH.read_bytes()
    digest = hashlib.sha256(raw_schema).hexdigest()
    if digest != SCHEMA_SHA256:
        print(f"schema sha256 mismatch: expected {SCHEMA_SHA256}, got {digest}", file=sys.stderr)
        return 2
    schema = json.loads(raw_schema)

    try:
        import jsonschema  # type: ignore
    except ImportError:
        jsonschema = None  # type: ignore[assignment]

    if require_js and jsonschema is None:
        print("python `jsonschema` package is required but not installed", file=sys.stderr)
        return 2

    validator = None
    if jsonschema is not None:
        jsonschema.Draft4Validator.check_schema(schema)
        validator = jsonschema.Draft4Validator(schema, format_checker=jsonschema.FormatChecker())

    failed = False
    for arg in args:
        doc = json.loads(pathlib.Path(arg).read_text(encoding="utf-8"))
        errs = structural_check(doc, arg)
        if validator is not None:
            errs.extend(
                f"{arg}: schema error at {'/'.join(str(p) for p in e.absolute_path)}: {e.message}"
                for e in validator.iter_errors(doc)
            )
        if errs:
            failed = True
            for e in errs[:30]:
                print(e, file=sys.stderr)
        else:
            mode = "SCHEMA_VALIDATED_FULL" if validator is not None else "STRUCTURAL_ONLY"
            print(f"{mode} {arg}")

    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
