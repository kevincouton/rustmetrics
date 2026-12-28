#!/usr/bin/env python3
"""Validate SEO/AEO structure and local assets of docs/ Pages output (stdlib only)."""
from __future__ import annotations

import html as html_mod
import json
import pathlib
import re
import struct
import unittest
import xml.etree.ElementTree as ET
from html.parser import HTMLParser

ROOT = pathlib.Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"
SITE_URL = "https://kevincouton.github.io/rustmetrics/"


class PageParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self.in_ld = False
        self.ld_chunks: list[str] = []
        self.ld_scripts: list[str] = []
        self.details_count = 0
        self.canonicals: list[str] = []
        self.links: list[str] = []
        self.og_image = ""
        self.ids: list[str] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        a = dict(attrs)
        if a.get("id"):
            self.ids.append(a["id"] or "")
        if tag == "script" and a.get("type") == "application/ld+json":
            self.in_ld = True
            self.ld_chunks = []
        if tag == "details" and "faq-item" in (a.get("class") or ""):
            self.details_count += 1
        if tag == "link" and a.get("rel") == "canonical":
            self.canonicals.append(a.get("href") or "")
        if tag == "meta" and a.get("property") == "og:image":
            self.og_image = a.get("content") or ""
        for key in ("href", "src"):
            if a.get(key):
                self.links.append(a[key] or "")

    def handle_endtag(self, tag: str) -> None:
        if tag == "script" and self.in_ld:
            self.in_ld = False
            self.ld_scripts.append("".join(self.ld_chunks))

    def handle_data(self, data: str) -> None:
        if self.in_ld:
            self.ld_chunks.append(data)


class SiteTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.html = (DOCS / "index.html").read_text()
        cls.parser = PageParser()
        cls.parser.feed(cls.html)

    def test_json_ld_types_unique_ids_and_no_placeholder_leak(self) -> None:
        self.assertTrue(self.parser.ld_scripts, "expected JSON-LD script block")
        data = json.loads(self.parser.ld_scripts[0])
        graph = data["@graph"]
        types = {node["@type"] for node in graph}
        self.assertIn("SoftwareApplication", types)
        self.assertIn("SoftwareSourceCode", types)
        self.assertIn("FAQPage", types)
        ids = [node["@id"] for node in graph if "@id" in node]
        self.assertEqual(len(ids), len(set(ids)), "duplicate JSON-LD @id values")
        self.assertNotIn("__TAG__", self.parser.ld_scripts[0])

    def test_json_ld_faq_matches_visible_items(self) -> None:
        data = json.loads(self.parser.ld_scripts[0])
        faq = next(n for n in data["@graph"] if n["@type"] == "FAQPage")
        self.assertEqual(len(faq["mainEntity"]), self.parser.details_count)
        self.assertGreater(self.parser.details_count, 0)
        for item in faq["mainEntity"]:
            self.assertIn(item["name"], self.html)
            self.assertIn(
                html_mod.escape(item["acceptedAnswer"]["text"], quote=True),
                self.html,
            )

    def test_canonical_sitemap_robots_and_og_consistent(self) -> None:
        self.assertEqual(self.parser.canonicals, [SITE_URL])
        self.assertEqual(self.parser.og_image, f"{SITE_URL}og-image.png")
        root = ET.fromstring((DOCS / "sitemap.xml").read_text())
        ns = {"sm": "http://www.sitemaps.org/schemas/sitemap/0.9"}
        locs = [el.text for el in root.findall(".//sm:loc", ns)]
        self.assertEqual(set(locs), {SITE_URL, f"{SITE_URL}report.html"})
        for loc in locs:
            assert loc is not None
            self.assertTrue(loc.startswith(SITE_URL))
            rel = loc[len(SITE_URL):] or "index.html"
            self.assertTrue((DOCS / rel).is_file(), f"sitemap target missing: {rel}")
        robots = (DOCS / "robots.txt").read_text()
        self.assertIn(f"Sitemap: {SITE_URL}sitemap.xml", robots)

    def test_badge_and_report_json_valid(self) -> None:
        badge = json.loads((DOCS / "badge.json").read_text())
        self.assertEqual(badge["schemaVersion"], 1)
        self.assertIn("label", badge)
        self.assertIn("message", badge)
        self.assertIn("color", badge)
        report = json.loads((DOCS / "report.json").read_text())
        self.assertIn("threshold_violations", report)
        self.assert_report_json_shape_and_paths(report)
        site_data = json.loads((DOCS / "site-data.json").read_text())
        self.assertIn("functions", site_data)
        self.assertGreater(site_data["line_rate"], 0.0)

    def assert_report_json_shape_and_paths(self, report: dict) -> None:
        allowed = {
            "schema_version",
            "crate_root",
            "coverage",
            "dead_code",
            "function_sizes",
            "threshold_violations",
            "diff_coverage",
            "unused_deps",
            "errors",
            "file_coverage",
            "meta",
        }
        required = {
            "crate_root",
            "coverage",
            "dead_code",
            "function_sizes",
            "threshold_violations",
        }
        self.assertTrue(required.issubset(report), f"missing keys: {required - set(report)}")
        self.assertTrue(set(report).issubset(allowed), f"unknown keys: {set(report) - allowed}")
        self.assertEqual(report.get("schema_version", 1), 1)
        crate_root = report["crate_root"]
        self.assertIsInstance(crate_root, str)
        self.assertFalse(crate_root.startswith(("/", "~")))
        self.assertNotIn("/Users/", crate_root)
        paths: list[str] = []
        for key in ("dead_code", "function_sizes", "file_coverage"):
            for item in report.get(key) or []:
                paths.append(item.get("file", ""))
        for dep in report.get("unused_deps") or []:
            paths.append(dep.get("manifest_path", ""))
        for p in paths:
            self.assertIsInstance(p, str)
            self.assertTrue(p, "path field must be non-empty")
            self.assertFalse(p.startswith(("/", "~")), f"absolute path leaked: {p}")
            for bad in ("/Users/", "/var/", "/home/", ":\\", ".."):
                self.assertNotIn(bad, p, f"non-relative path leaked ({bad}): {p}")

    def test_og_image_dimensions(self) -> None:
        # Read the PNG IHDR header directly with stdlib struct (no Pillow needed).
        with open(DOCS / "og-image.png", "rb") as fh:
            header = fh.read(24)
        self.assertEqual(len(header), 24)
        self.assertEqual(header[:8], b"\x89PNG\r\n\x1a\n")
        self.assertEqual(header[12:16], b"IHDR")
        width, height = struct.unpack(">II", header[16:24])
        self.assertEqual((width, height), (1200, 630))

    def test_local_asset_links_exist(self) -> None:
        for link in self.parser.links:
            if link.startswith(("http://", "https://", "#", "mailto:")):
                continue
            clean = link.split("#", 1)[0]
            if not clean:
                continue
            self.assertTrue((DOCS / clean).exists(), f"missing local asset: {link}")

    def test_sarif_helpuri_fragments_resolve_on_index_html(self) -> None:
        sarif_rs = (ROOT / "src" / "reporter" / "sarif.rs").read_text(encoding="utf-8")
        match = re.search(r'RULES_HELP_URI:\s*&str\s*=\s*"([^"]+)"', sarif_rs)
        self.assertIsNotNone(match, "SARIF RULES_HELP_URI constant not found")
        help_uri = match.group(1)
        self.assertTrue(help_uri.startswith(SITE_URL), f"unexpected helpUri: {help_uri}")
        self.assertIn("#", help_uri, "helpUri must carry a fragment anchor")
        fragment = help_uri.split("#", 1)[1]
        self.assertIn(fragment, self.parser.ids, f"helpUri fragment #{fragment} missing on index.html")

        expected_rule_ids = [
            "min_line_coverage",
            "max_dead_code_items",
            "max_function_lines",
            "max_function_statements",
            "min_branch_coverage",
            "min_function_coverage",
            "min_diff_coverage",
            "max_unused_deps",
            "dead_code",
            "unused_deps",
            "provider_error",
            "gate_loosened",
        ]
        for rid in expected_rule_ids:
            self.assertIn(f"rule-{rid}", self.parser.ids, f"missing per-rule anchor rule-{rid}")
            self.assertIn(f"<code>{rid}</code>", self.html, f"rule {rid} missing from rule reference")
        # Rules declared in sarif.rs static metadata all have anchors on the page.
        declared = set(re.findall(r'^\s*id:\s*"([a-z_]+)"', sarif_rs, flags=re.MULTILINE))
        self.assertTrue(declared, "no RULE_DOCS ids parsed from sarif.rs")
        for rid in declared:
            self.assertIn(f"rule-{rid}", self.parser.ids, f"declared rule {rid} lacks Pages anchor")


if __name__ == "__main__":
    unittest.main(verbosity=2)
