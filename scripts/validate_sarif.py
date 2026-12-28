#!/usr/bin/env python3
"""Validate SARIF files against the official OASIS SARIF 2.1.0 JSON Schema.

Schema file is vendored at scripts/sarif-2.1.0.schema.json with a pinned SHA-256.
Full validation uses Python `jsonschema` (Draft-04 per official SARIF 2.1.0 schema)
when installed; `--require-jsonschema` fails closed (exit 2) if `jsonschema` is
unavailable. Even without `jsonschema`, a stdlib structural conformance check
always runs so the script never silently exits 0 on malformed SARIF.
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


def is_int_ge1(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value >= 1


def has_parent_segment(uri: str) -> bool:
    return uri == ".." or uri.startswith("../") or "/../" in uri or uri.endswith("/..")


def check_rule_index(res: dict, rules: list, rid: object, label: str) -> str | None:
    if "ruleIndex" not in res:
        return None
    ri = res["ruleIndex"]
    if not isinstance(ri, int) or isinstance(ri, bool):
        return f"{label}: ruleIndex {ri!r} must be an integer"
    if ri < 0 or ri >= len(rules):
        return f"{label}: ruleIndex {ri} out of range for {len(rules)} rules"
    if not isinstance(rules[ri], dict) or rules[ri].get("id") != rid:
        return f"{label}: ruleIndex {ri} does not match ruleId {rid!r}"
    return None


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
        if not isinstance(run, dict):
            errs.append(f"{label}: run {r_idx} must be an object")
            continue
        tool = run.get("tool")
        driver = tool.get("driver") if isinstance(tool, dict) else None
        if not isinstance(driver, dict):
            driver = {}
        rules = driver.get("rules")
        if not isinstance(driver.get("name"), str) or not isinstance(rules, list):
            errs.append(f"{label}: run {r_idx} missing tool.driver name/rules")
            continue
        rule_ids = [r.get("id") if isinstance(r, dict) else None for r in rules]
        if len(rule_ids) != len(set(rule_ids)):
            errs.append(f"{label}: duplicate tool.driver.rules[].id")
        for r in rules:
            if not isinstance(r, dict) or not str(r.get("helpUri", "")).startswith(
                "https://kevincouton.github.io/rustmetrics/#"
            ):
                errs.append(f"{label}: rule {r.get('id') if isinstance(r, dict) else r!r} missing valid helpUri")
        results = run.get("results", [])
        if not isinstance(results, list):
            errs.append(f"{label}: run {r_idx} results must be an array")
            continue
        for res in results:
            if not isinstance(res, dict):
                errs.append(f"{label}: result entry must be an object")
                continue
            rid = res.get("ruleId")
            if rid not in rule_ids:
                errs.append(f"{label}: result ruleId {rid!r} missing from driver.rules")
            ri_err = check_rule_index(res, rules, rid, label)
            if ri_err:
                errs.append(ri_err)
            if res.get("level") not in ("error", "warning", "note"):
                errs.append(f"{label}: invalid result level {res.get('level')!r}")
            fps = res.get("partialFingerprints", {})
            if not isinstance(fps, dict):
                errs.append(f"{label}: partialFingerprints must be an object")
            else:
                for k, v in fps.items():
                    if not isinstance(v, str) or not FP_HEX.match(v):
                        errs.append(f"{label}: bad partialFingerprints[{k!r}]={v!r}")
            locs = res.get("locations", [])
            if not isinstance(locs, list):
                errs.append(f"{label}: locations must be an array")
                continue
            for loc in locs:
                phys = loc.get("physicalLocation") if isinstance(loc, dict) else None
                al = phys.get("artifactLocation") if isinstance(phys, dict) else None
                uri = al.get("uri", "") if isinstance(al, dict) else ""
                if (
                    not isinstance(uri, str)
                    or not uri
                    or uri.startswith(("/", "file:", "\\"))
                    or "\\" in uri
                    or "://" in uri
                    or " " in uri
                    or has_parent_segment(uri)
                ):
                    errs.append(f"{label}: non-relative or non-POSIX uri {uri!r}")
                    continue
                reg = phys.get("region", {}) if isinstance(phys, dict) else {}
                if not isinstance(reg, dict) or not (
                    is_int_ge1(reg.get("startLine", 0))
                    and is_int_ge1(reg.get("startColumn", 0))
                ):
                    errs.append(f"{label}: region startLine/startColumn must be integers >= 1")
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
        try:
            doc = json.loads(pathlib.Path(arg).read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            failed = True
            print(f"{arg}: unreadable or invalid JSON: {exc}", file=sys.stderr)
            continue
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
