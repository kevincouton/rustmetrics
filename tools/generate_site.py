#!/usr/bin/env python3
"""Generate interactive GitHub Pages assets from docs/report.json.

Deterministic: identical report.json inputs produce byte-identical outputs so
scripts/ci/self-report.sh only commits when measurements actually change.
"""
from __future__ import annotations

import html
import json
import pathlib
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"
SITE_URL = "https://kevincouton.github.io/rustmetrics/"
REPO_URL = "https://github.com/kevincouton/rustmetrics"

FAQS = [
    (
        "How do I gate Rust PR coverage on a legacy codebase without blocking everyone?",
        "Use a ratchet threshold in rustmetrics.toml: set min_line_coverage to the coverage you measure today (rounded down slightly) and raise it over time as tests improve. For changed lines only, set min_diff_coverage (for example 0.80) and diff_base = \"origin/main\" in rustmetrics.toml, or pass --diff-base origin/main on the CLI. rustmetrics exits with code 1 when either gate falls short.",
    ),
    (
        "Why run rustmetrics when cargo llvm-cov already reports coverage?",
        "cargo llvm-cov measures coverage, but does not enforce a combined policy across line/diff coverage, dead code, function size, and unused dependencies or emit GitHub Job Summaries, self-contained HTML, and SARIF out of the box. rustmetrics orchestrates those tools behind one threshold set and one pass/fail exit code.",
    ),
    (
        "How do I add rustmetrics to GitHub Actions CI?",
        "Use the composite action with uses: kevincouton/rustmetrics@__TAG__ in a workflow step. It downloads a prebuilt binary for the runner platform (Linux musl x86_64/aarch64 or macOS Intel/Apple Silicon, with mandatory .sha256 verification and a cargo install fallback when the asset is missing), installs cargo-llvm-cov when needed, appends a Markdown report to GITHUB_STEP_SUMMARY, and can upload SARIF to Code Scanning with upload-sarif: true and permissions security-events: write. For changed-line PR gates, pass diff-base with the base ref or set min_diff_coverage in rustmetrics.toml.",
    ),
    (
        "Does rustmetrics find unused Cargo dependencies or unused public functions?",
        "Unused Cargo dependencies are supported via the optional cargo-machete provider: pass --unused-deps or set providers.unused_deps.enabled = true and max_unused_deps = 0 (requires the cargo-machete binary on PATH). Unused public functions in library crates are still not flagged, because rustc's dead_code lint treats reachable pub API items as used; rustmetrics reliably catches private items unused even across test targets.",
    ),
    (
        "Can I run rustmetrics without GitHub Actions?",
        "Yes. Download the prebuilt static binary from GitHub Releases (Linux x86_64/aarch64 musl or macOS Intel/Apple Silicon) and run it in any CI system, pre-push hook, or local shell. scripts/ci/self-report.sh --publish builds reports, refreshes GitHub Pages artifacts, and posts a GitHub commit status whose target_url links directly to report.html. This repository runs both GitHub-hosted ubuntu-latest workflows and a nightly systemd timer on the maintainer's server.",
    ),
    (
        "Is rustmetrics on crates.io, and which platforms are supported?",
        "crates.io publication is planned but not live yet, so do not rely on cargo install rustmetrics until the crate page resolves. Today install a prebuilt binary from GitHub Releases (static musl on Linux x86_64/aarch64, native on macOS Intel/Apple Silicon) or build from source with cargo install --locked --git https://github.com/kevincouton/rustmetrics --tag __TAG__ (Linux and macOS). Coverage additionally requires cargo-llvm-cov, and unused-dependency checks require cargo-machete.",
    ),
    (
        "How do I make Claude Code / Codex / Cursor fix coverage and dead-code failures automatically without weakening gates?",
        "Copy the official rustmetrics snippets from docs/agents/snippets (CLAUDE.md.snippet, AGENTS.md.snippet, or .cursor/rules/rustmetrics.mdc) into your agent config, and use examples/agent-loop.sh or an AGENT_FIX_CMD wrapper. The contract instructs the agent to run rustmetrics with --format agent, read the reported coverage, dead-code, function-size, and unused-dependency findings, and edit code and tests to fix them. It explicitly forbids lowering thresholds in rustmetrics.toml, adding #[allow(dead_code)] suppressions, or deleting/ignoring tests, and stops after at most 3 fix-and-verify iterations, reporting remaining violations verbatim. Exit codes separate threshold violations (1, safe to retry after a fix) from config/tool errors (2/3, fail fast) and timeouts (4).",
    ),
]


def esc(text: object) -> str:
    return html.escape(str(text), quote=True)


def rel_path(path_str: str, crate_root_str: str) -> str:
    p = pathlib.PurePosixPath(path_str.replace("\\", "/"))
    root = pathlib.PurePosixPath(crate_root_str)
    if not root.is_absolute():
        try:
            return str(p.relative_to(root))
        except ValueError:
            return str(p)
    parts = p.parts
    # Strip absolute prefix up to repo root for readability.
    for marker in ("src", "tests"):
        if marker in parts:
            idx = parts.index(marker)
            return str(pathlib.PurePosixPath(*parts[idx:]))
    return str(p)


def build_og_image(pct: float, violations: int) -> None:
    from PIL import Image, ImageDraw, ImageFont

    img = Image.new("RGB", (1200, 630), "#0d1117")
    draw = ImageDraw.Draw(img)
    # Accent bar and subtle card.
    draw.rectangle((0, 0, 1200, 12), fill="#f4662b")
    draw.rounded_rectangle((64, 96, 1136, 534), radius=20, fill="#161b22", outline="#30363d", width=2)

    font_path = None
    for candidate in (
        "/usr/share/fonts/google-noto-vf/NotoSans[wght].ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
    ):
        if pathlib.Path(candidate).exists():
            font_path = candidate
            break

    def font(size: int, bold: bool = False):
        if font_path is None:
            return ImageFont.load_default()
        f = ImageFont.truetype(font_path, size)
        if bold:
            try:
                f.set_variation_by_name("Bold")
            except Exception:
                pass
        return f

    draw.text((112, 138), "rustmetrics", font=font(76, True), fill="#f0f6fc")
    draw.text(
        (112, 242),
        "Coverage · dead code · function-size gates for Rust CI",
        font=font(32),
        fill="#c9d1d9",
    )
    status_color = "#3fb950" if violations == 0 else "#f85149"
    draw.rounded_rectangle((112, 332, 690, 420), radius=12, fill="#0d1117", outline="#30363d")
    draw.text(
        (136, 354),
        f"Self-check: {pct:.1f}% line coverage",
        font=font(34, True),
        fill=status_color,
    )
    draw.text((112, 456), "kevincouton.github.io/rustmetrics", font=font(28), fill="#58a6ff")
    img.save(DOCS / "og-image.png", optimize=True)


def main() -> None:
    report = json.loads((DOCS / "report.json").read_text())
    with open(ROOT / "Cargo.toml", "rb") as fh:
        version = tomllib.load(fh)["package"]["version"]
    tag = f"v{version}"

    cov = report.get("coverage") or {}
    line_rate = float(cov.get("line_rate", 0.0))
    branch_rate = cov.get("branch_rate")
    func_rate = cov.get("function_rate")
    pct = line_rate * 100.0
    violations = report.get("threshold_violations", [])
    dead = report.get("dead_code", [])
    funcs = sorted(
        report.get("function_sizes", []),
        key=lambda f: (-int(f["line_count"]), f["name"]),
    )
    crate_root_str = str(report.get("crate_root", "."))
    max_lines = max((int(f["line_count"]) for f in funcs), default=0)
    passed = len(violations) == 0

    # Shields.io endpoint badge.
    badge = {
        "schemaVersion": 1,
        "label": "rustmetrics self-check",
        "message": f"{pct:.1f}% cov · {'pass' if passed else str(len(violations)) + ' fail'}",
        "color": "brightgreen" if passed else "red",
    }
    (DOCS / "badge.json").write_text(json.dumps(badge, indent=2, sort_keys=True) + "\n")

    # JSON data for interactive explorer (all functions, compact tuples via objects).
    compact_funcs = [
        {
            "name": f["name"],
            "file": rel_path(str(f["file"]), crate_root_str),
            "line": int(f["line_start"]),
            "lines": int(f["line_count"]),
            "stmts": int(f["statement_count"]),
        }
        for f in funcs
    ]
    compact_dead = [
        {
            "name": d["name"],
            "kind": d["item_kind"],
            "file": rel_path(str(d["file"]), crate_root_str),
            "line": int(d["line"]),
        }
        for d in dead
    ]
    site_data = {
        "version": version,
        "line_rate": round(line_rate, 6),
        "branch_rate": round(float(branch_rate), 6) if branch_rate is not None else None,
        "function_rate": round(float(func_rate), 6) if func_rate is not None else None,
        "lines_covered": int(cov.get("lines_covered", 0)),
        "lines_total": int(cov.get("lines_total", 0)),
        "dead_count": len(dead),
        "function_count": len(funcs),
        "max_lines": max_lines,
        "violations": violations,
        "functions": compact_funcs,
        "dead_items": compact_dead,
    }
    (DOCS / "site-data.json").write_text(json.dumps(site_data, indent=2, sort_keys=True) + "\n")

    # SEO/AEO files.
    sitemap = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'
        f"  <url><loc>{SITE_URL}</loc><changefreq>weekly</changefreq><priority>1.0</priority></url>\n"
        f"  <url><loc>{SITE_URL}report.html</loc><changefreq>weekly</changefreq><priority>0.8</priority></url>\n"
        "</urlset>\n"
    )
    (DOCS / "sitemap.xml").write_text(sitemap)
    (DOCS / "robots.txt").write_text(f"User-agent: *\nAllow: /\nSitemap: {SITE_URL}sitemap.xml\n")

    build_og_image(pct, len(violations))

    faq_entities = [
        {
            "@type": "Question",
            "name": q,
            "acceptedAnswer": {"@type": "Answer", "text": a.replace("__TAG__", tag)},
        }
        for q, a in FAQS
    ]
    ld_graph = {
        "@context": "https://schema.org",
        "@graph": [
            {
                "@type": "SoftwareApplication",
                "@id": f"{SITE_URL}#software",
                "name": "rustmetrics",
                "applicationCategory": "DeveloperApplication",
                "applicationSubCategory": "Code quality and CI metrics",
                "operatingSystem": "Linux (static musl x86_64/aarch64), macOS (Intel/Apple Silicon), or source builds",
                "softwareVersion": version,
                "description": (
                    "Rust CLI that combines cargo llvm-cov line and diff coverage, rustc dead-code checks, "
                    "tree-sitter function-size metrics, and cargo-machete unused dependency checks "
                    "behind one CI threshold gate, with human, JSON, Markdown, HTML, and SARIF reports."
                ),
                "url": SITE_URL,
                "codeRepository": REPO_URL,
                "downloadUrl": (
                    f"{REPO_URL}/releases/download/{tag}/"
                    f"rustmetrics-{version}-x86_64-unknown-linux-musl.tar.gz"
                ),
                "license": "https://spdx.org/licenses/MIT-OR-Apache-2.0",
                "author": {"@type": "Person", "name": "Kevin Couton", "url": "https://github.com/kevincouton"},
                "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
            },
            {
                "@type": "SoftwareSourceCode",
                "@id": f"{SITE_URL}#source",
                "name": "rustmetrics",
                "codeRepository": REPO_URL,
                "programmingLanguage": {"@type": "ComputerLanguage", "name": "Rust"},
                "license": "https://spdx.org/licenses/MIT-OR-Apache-2.0",
                "targetProduct": {"@id": f"{SITE_URL}#software"},
            },
            {
                "@type": "FAQPage",
                "@id": f"{SITE_URL}#faq",
                "mainEntity": faq_entities,
            },
        ],
    }
    json_ld = json.dumps(ld_graph, indent=2).replace("</", "<\\/")

    faq_html_items = "\n".join(
        f'<details class="faq-item"><summary>{esc(q)}</summary><p>{esc(a.replace("__TAG__", tag))}</p></details>'
        for q, a in FAQS
    )

    initial_func_rows = "\n".join(
        f"<tr><td><code>{esc(f['name'])}</code></td><td><code>{esc(f['file'])}:{f['line']}</code></td>"
        f"<td>{f['lines']}</td><td>{f['stmts']}</td></tr>"
        for f in compact_funcs[:100]
    ) or '<tr><td colspan="4">No functions measured</td></tr>'

    initial_dead_rows = "\n".join(
        f"<tr><td><code>{esc(d['file'])}:{d['line']}</code></td><td>{esc(d['kind'])}</td>"
        f"<td><code>{esc(d['name'])}</code></td></tr>"
        for d in compact_dead[:100]
    ) or '<tr><td colspan="3">None found</td></tr>'

    asset_url = (
        f"{REPO_URL}/releases/download/{tag}/"
        f"rustmetrics-{version}-x86_64-unknown-linux-musl.tar.gz"
    )
    branch_str = f"{branch_rate * 100.0:.1f}%" if branch_rate is not None else "n/a"
    func_str = f"{func_rate * 100.0:.1f}%" if func_rate is not None else "n/a"

    snippets_dir = ROOT / "docs" / "agents" / "snippets"
    claude_snippet = (snippets_dir / "CLAUDE.md.snippet").read_text()
    agents_snippet = (snippets_dir / "AGENTS.md.snippet").read_text()
    cursor_snippet = (snippets_dir / ".cursor" / "rules" / "rustmetrics.mdc").read_text()

    template = (ROOT / "tools" / "site_template.html").read_text()
    replacements = {
        "__AGENT_CLAUDE_SNIPPET__": esc(claude_snippet),
        "__AGENT_AGENTS_SNIPPET__": esc(agents_snippet),
        "__AGENT_CURSOR_SNIPPET__": esc(cursor_snippet),
        "__SITE_URL__": SITE_URL,
        "__VERSION__": version,
        "__TAG__": tag,
        "__ASSET_URL__": asset_url,
        "__JSON_LD__": json_ld,
        "__FAQ_ITEMS__": faq_html_items,
        "__COV_PCT__": f"{pct:.1f}",
        "__LINES_COV__": str(cov.get("lines_covered", 0)),
        "__LINES_TOTAL__": str(cov.get("lines_total", 0)),
        "__BRANCH_PCT__": branch_str,
        "__FUNC_PCT__": func_str,
        "__DEAD_COUNT__": str(len(dead)),
        "__FUNC_COUNT__": str(len(funcs)),
        "__MAX_LINES__": str(max_lines),
        "__STATUS_CLASS__": "pass" if passed else "fail",
        "__STATUS_LABEL__": "PASS" if passed else f"FAIL ({len(violations)} violations)",
        "__STATUS_BADGE_COLOR__": "brightgreen" if passed else "red",
        "__FUNC_ROWS_INITIAL__": initial_func_rows,
        "__DEAD_ROWS_INITIAL__": initial_dead_rows,
    }
    for key, val in replacements.items():
        template = template.replace(key, val)
    (DOCS / "index.html").write_text(template)
    print(f"Site generated from report.json (coverage {pct:.2f}%, {len(violations)} violations)")


if __name__ == "__main__":
    main()
