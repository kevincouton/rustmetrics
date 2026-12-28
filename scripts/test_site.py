#!/usr/bin/env python3
"""Validate SEO/AEO structure and local assets of docs/ Pages output."""
from __future__ import annotations

import json
import pathlib
import unittest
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
        self.canonical = ""
        self.links: list[str] = []
        self.og_image = ""

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        a = dict(attrs)
        if tag == "script" and a.get("type") == "application/ld+json":
            self.in_ld = True
            self.ld_chunks = []
        if tag == "details" and "faq-item" in (a.get("class") or ""):
            self.details_count += 1
        if tag == "link" and a.get("rel") == "canonical":
            self.canonical = a.get("href") or ""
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

    def test_json_ld_parses_and_faq_matches_visible_items(self) -> None:
        self.assertTrue(self.parser.ld_scripts, "expected JSON-LD script block")
        data = json.loads(self.parser.ld_scripts[0])
        graph = data["@graph"]
        types = {node["@type"] for node in graph}
        self.assertIn("SoftwareApplication", types)
        self.assertIn("FAQPage", types)
        faq = next(n for n in graph if n["@type"] == "FAQPage")
        self.assertEqual(len(faq["mainEntity"]), self.parser.details_count)
        for item in faq["mainEntity"]:
            self.assertIn(item["name"], self.html)
            # Plain-escaped answer text should also be present in visible HTML.
            import html as html_mod
            self.assertIn(html_mod.escape(item["acceptedAnswer"]["text"], quote=True), self.html)

    def test_canonical_sitemap_robots_and_og_consistent(self) -> None:
        self.assertEqual(self.parser.canonical, SITE_URL)
        self.assertEqual(self.parser.og_image, f"{SITE_URL}og-image.png")
        sitemap = (DOCS / "sitemap.xml").read_text()
        self.assertIn(f"<loc>{SITE_URL}</loc>", sitemap)
        self.assertIn(f"<loc>{SITE_URL}report.html</loc>", sitemap)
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
        site_data = json.loads((DOCS / "site-data.json").read_text())
        self.assertIn("functions", site_data)
        self.assertGreater(site_data["line_rate"], 0.0)

    def test_og_image_dimensions(self) -> None:
        from PIL import Image
        img = Image.open(DOCS / "og-image.png")
        self.assertEqual(img.size, (1200, 630))

    def test_local_asset_links_exist(self) -> None:
        for link in self.parser.links:
            if link.startswith(("http://", "https://", "#", "mailto:")):
                continue
            clean = link.split("#", 1)[0]
            if not clean:
                continue
            self.assertTrue((DOCS / clean).exists(), f"missing local asset: {link}")


if __name__ == "__main__":
    unittest.main(verbosity=2)
