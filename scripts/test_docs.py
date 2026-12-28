#!/usr/bin/env python3
"""Validate CI YAML examples, hook configs, issue templates, snippets, and links.

Requires PyYAML (`yaml.safe_load`) plus Python stdlib (`tomllib` needs 3.11+).
Intentionally run as a CI step (`python3 scripts/test_docs.py`), not inside
`cargo test`, so `cargo test` on macOS needs neither PyYAML nor pip installs.
"""
from __future__ import annotations

import pathlib
import re
import subprocess
import sys
import tomllib

import yaml

ROOT = pathlib.Path(__file__).resolve().parent.parent
FAQ_QUESTION = (
    "How do I make Claude Code / Codex / Cursor fix coverage and dead-code "
    "failures automatically without weakening gates?"
)
VALID_FORM_TYPES = {"markdown", "input", "textarea", "dropdown", "checkboxes"}
ID_RE = re.compile(r"^[A-Za-z][A-Za-z0-9_-]*$")


def extract_yaml_blocks(text: str) -> list[str]:
    return re.findall(r"```yaml\s*\n(.*?)```", text, flags=re.S)


def check_ci_yaml_blocks() -> None:
    ci_dir = ROOT / "docs" / "ci"
    docs = sorted(ci_dir.glob("*.md"))
    expected = {
        "github-actions.md",
        "gitlab-ci.md",
        "azure-pipelines.md",
        "circleci.md",
        "jenkins.md",
        "local-hooks.md",
    }
    assert expected.issubset({p.name for p in docs}), f"missing docs/ci guides: {docs}"
    total = 0
    for doc in docs:
        blocks = extract_yaml_blocks(doc.read_text(encoding="utf-8"))
        if doc.name not in ("local-hooks.md", "jenkins.md"):
            assert blocks, f"{doc.name}: expected at least one ```yaml block"
        if doc.name == "jenkins.md":
            assert "```groovy" in doc.read_text(encoding="utf-8"), "jenkins.md needs groovy pipeline block"
        for idx, block in enumerate(blocks):
            parsed = yaml.safe_load(block)
            assert isinstance(parsed, (dict, list)) and parsed, (
                f"{doc.name} yaml block #{idx} parsed empty or non-collection: {parsed!r}"
            )
        total += len(blocks)
    assert total >= 8, f"expected >= 8 yaml blocks across docs/ci, got {total}"
    print(f"ok: {total} YAML blocks parsed via yaml.safe_load across docs/ci/*.md")

    gh = (ci_dir / "github-actions.md").read_text(encoding="utf-8")
    assert "merge_group:" in gh and "fail-on-violation" in gh
    gl_blocks = extract_yaml_blocks((ci_dir / "gitlab-ci.md").read_text(encoding="utf-8"))
    first_gl = gl_blocks[0]
    assert first_gl.index("git fetch") < first_gl.index("--diff-base"), (
        "gitlab-ci.md before_script must git fetch target branch before --diff-base in script"
    )
    gl = (ci_dir / "gitlab-ci.md").read_text(encoding="utf-8")
    assert "CI_MERGE_REQUEST_TARGET_BRANCH_NAME" in gl and "GIT_DEPTH" in gl
    assert "rustmetrics.tar.gz" not in gl, "gitlab tarball must keep exact asset filename for sidecar"
    assert 'RM_ARCHIVE="rustmetrics-${RM_VERSION}-x86_64-unknown-linux-musl.tar.gz"' in gl
    assert '(cd /tmp && sha256sum -c "${RM_ARCHIVE}.sha256")' in first_gl

    hooks_md = (ci_dir / "local-hooks.md").read_text(encoding="utf-8")
    for block in extract_yaml_blocks(hooks_md):
        parsed = yaml.safe_load(block)
        if isinstance(parsed, dict) and isinstance(parsed.get("repos"), list):
            for entry in parsed["repos"]:
                if isinstance(entry, dict) and "repo" in entry:
                    rev = entry.get("rev")
                    assert isinstance(rev, str) and rev != "v0.2.1", (
                        f"pre-commit rev {rev!r} lacks .pre-commit-hooks.yaml (use >= v0.3.0 or merged SHA)"
                    )
    rev_yaml_pin = re.compile(r"(?m)^\s*rev:\s*['\"]?v0\.2\.1\b")
    for md in docs + [ROOT / "README.md"]:
        assert not rev_yaml_pin.search(md.read_text(encoding="utf-8")), f"{md}: rev v0.2.1 has no manifest"

    jenkins_md = (ci_dir / "jenkins.md").read_text(encoding="utf-8")
    sh_blocks = re.findall(r"(?m)^\s*sh\s*'''(.*?)'''", jenkins_md, flags=re.S)
    assert sh_blocks, "jenkins.md missing sh '''...''' block"
    for script in sh_blocks:
        assert script.startswith("#!/usr/bin/env bash"), f"jenkins sh block missing bash shebang: {script[:40]!r}"
        assert script.index("git fetch") < script.index("--diff-base")
        subprocess.run(["bash", "-n"], input=script, text=True, check=True)


def check_ci_release_pins() -> None:
    ci_dir = ROOT / "docs" / "ci"
    docs = sorted(ci_dir.glob("*.md"))
    for doc in docs:
        text = doc.read_text(encoding="utf-8")
        assert "0.2.1" not in text and "0.2.0" not in text, (
            f"{doc.name}: stale 0.2.0/0.2.1 pin or version string in docs/ci (pin v0.3.0 / 0.3.0)"
        )
        if "--format junit" in text:
            assert "--tag v0.2." not in text and 'VERSION="0.2.' not in text, (
                f"{doc.name}: --format junit must never pair with a 0.2.x binary install"
            )
            assert "v0.3.0" in text or "0.3.0" in text, f"{doc.name}: junit recipe must pin v0.3.0"

    texts = {name: (ci_dir / name).read_text(encoding="utf-8") for name in (
        "gitlab-ci.md", "azure-pipelines.md", "circleci.md", "jenkins.md",
        "local-hooks.md", "github-actions.md",
    )}
    assert 'RM_VERSION="0.3.0"' in texts["gitlab-ci.md"] and "--tag v0.3.0" in texts["gitlab-ci.md"], (
        "gitlab-ci.md tarball and cargo install pins must use 0.3.0 / v0.3.0"
    )
    assert "--tag v0.3.0" in texts["azure-pipelines.md"], "azure-pipelines.md must cargo install --tag v0.3.0"
    assert "--tag v0.3.0" in texts["circleci.md"], "circleci.md must cargo install --tag v0.3.0"
    assert 'VERSION="0.3.0"' in texts["jenkins.md"] and "rustmetrics-0.3.0-" in texts["jenkins.md"], (
        "jenkins.md binary pins must use 0.3.0"
    )
    assert "@v0.3.0" in texts["github-actions.md"] and "@v0.2." not in texts["github-actions.md"], (
        "github-actions.md action pins must use @v0.3.0"
    )
    gh_steps = []
    for block in extract_yaml_blocks(texts["github-actions.md"]):
        parsed = yaml.safe_load(block)
        if not isinstance(parsed, (dict, list)):
            continue
        jobs = (parsed.get("jobs") or {}) if isinstance(parsed, dict) else {}
        job_list = list(jobs.values()) if isinstance(jobs, dict) else []
        steps_lists = [j.get("steps") for j in job_list if isinstance(j, dict) and isinstance(j.get("steps"), list)]
        if isinstance(parsed, dict) and isinstance(parsed.get("steps"), list):
            steps_lists.append(parsed["steps"])
        if isinstance(parsed, list):
            steps_lists.append(parsed)
        for st_list in steps_lists:
            for step in st_list:
                if isinstance(step, dict) and str(step.get("uses", "")).startswith("kevincouton/rustmetrics@"):
                    gh_steps.append(step)
    assert len(gh_steps) >= 3, f"expected >= 3 rustmetrics action steps in github-actions.md, got {len(gh_steps)}"
    for step in gh_steps:
        with_block = step.get("with") or {}
        assert str(with_block.get("version")) in ("v0.3.0", "source"), (
            f"github-actions.md step {step.get('uses')} must pin explicit version v0.3.0 or source, got {with_block.get('version')!r}"
        )
    hooks_text = texts["local-hooks.md"]
    assert "git rev-parse origin/main" not in hooks_text, (
        "local-hooks.md must resolve upstream rustmetrics SHAs via git ls-remote, not local origin/main"
    )
    revs = [
        entry["rev"]
        for block in extract_yaml_blocks(hooks_text)
        if isinstance(yaml.safe_load(block), dict)
        for entry in (yaml.safe_load(block).get("repos") or [])
        if isinstance(entry, dict) and "rev" in entry
    ]
    assert revs and all(rev == "v0.3.0" for rev in revs), f"local-hooks.md pre-commit rev pins: {revs}"
    print("ok: docs/ci release pins consistent at v0.3.0 (junit/agent formats, hooks, no 0.2.0/0.2.1 pins)")


def check_precommit_and_lefthook() -> None:
    hooks = yaml.safe_load((ROOT / ".pre-commit-hooks.yaml").read_text(encoding="utf-8"))
    assert isinstance(hooks, list) and hooks, ".pre-commit-hooks.yaml must be a non-empty list"
    by_id = {h["id"]: h for h in hooks}
    assert {"rustmetrics-fast", "rustmetrics-full"}.issubset(by_id), f"bad hook ids: {list(by_id)}"
    for hook in hooks:
        assert hook.get("pass_filenames") is False, f"{hook['id']} must set pass_filenames: false"
        assert hook.get("language") == "rust", f"{hook['id']} should use language: rust"
        assert isinstance(hook.get("entry"), str) and "rustmetrics" in hook["entry"]
    assert "--no-coverage" in by_id["rustmetrics-fast"]["entry"]

    for rel in ("examples/lefthook.yml", "examples/hooks/lefthook.yml"):
        cfg = yaml.safe_load((ROOT / rel).read_text(encoding="utf-8"))
        assert isinstance(cfg, dict) and "pre-commit" in cfg and "pre-push" in cfg, rel
        for stage in ("pre-commit", "pre-push"):
            commands = cfg[stage].get("commands", {})
            assert commands, f"{rel}: {stage} has no commands"


def check_issue_templates() -> None:
    tpl_dir = ROOT / ".github" / "ISSUE_TEMPLATE"
    config = yaml.safe_load((tpl_dir / "config.yml").read_text(encoding="utf-8"))
    assert isinstance(config, dict) and set(config).issubset({"blank_issues_enabled", "contact_links"})
    assert config.get("blank_issues_enabled") is False and isinstance(config["blank_issues_enabled"], bool)
    links = config.get("contact_links")
    assert isinstance(links, list) and links
    for link in links:
        assert isinstance(link, dict) and set(link).issubset({"name", "url", "about"})
        for key in ("name", "url", "about"):
            assert isinstance(link.get(key), str) and link[key].strip(), f"contact link {key}"
        assert link["url"].startswith("https://"), link["url"]

    bug = yaml.safe_load((tpl_dir / "bug_report.yml").read_text(encoding="utf-8"))
    feature = yaml.safe_load((tpl_dir / "feature_request.yml").read_text(encoding="utf-8"))
    for name, form in (("bug_report.yml", bug), ("feature_request.yml", feature)):
        assert isinstance(form, dict), f"{name}: top level must be mapping"
        assert isinstance(form.get("name"), str) and form["name"]
        assert isinstance(form.get("description"), str) and form["description"]
        body = form.get("body")
        assert isinstance(body, list) and len(body) >= 4, f"{name}: body list missing/short"
        seen_ids: set[str] = set()
        for item in body:
            assert isinstance(item, dict), f"{name}: body item must be mapping, got {item!r}"
            assert item.get("type") in VALID_FORM_TYPES, f"{name}: bad type {item.get('type')}"
            attrs = item.get("attributes")
            assert isinstance(attrs, dict), f"{name}: attributes must be mapping"
            validations = item.get("validations")
            if validations is not None:
                assert isinstance(validations, dict), f"{name}: validations must be mapping"
                if "required" in validations:
                    assert isinstance(validations["required"], bool), f"{name}: validations.required bool"
            if item["type"] == "markdown":
                assert isinstance(attrs.get("value"), str) and attrs["value"], f"{name}: markdown value"
                continue
            item_id = item.get("id", "")
            assert isinstance(item_id, str) and ID_RE.match(item_id), f"{name}: invalid id {item_id!r}"
            assert item_id not in seen_ids, f"{name}: duplicate id {item_id!r}"
            seen_ids.add(item_id)
            assert isinstance(attrs.get("label"), str) and attrs["label"], f"{name} {item_id} label"
            if item["type"] == "dropdown":
                opts = attrs.get("options")
                assert isinstance(opts, list) and opts and all(
                    isinstance(o, str) and o.strip() for o in opts
                ), f"{name} {item_id}: dropdown options must be non-empty strings"
                if "default" in attrs:
                    d = attrs["default"]
                    assert isinstance(d, int) and not isinstance(d, bool) and 0 <= d < len(opts), (
                        f"{name} {item_id}: dropdown default out of bounds: {d!r}"
                    )
            if item["type"] == "checkboxes":
                opts = attrs.get("options")
                assert isinstance(opts, list) and opts, f"{name} {item_id}: checkboxes options"
                for opt in opts:
                    assert isinstance(opt, dict) and isinstance(opt.get("label"), str) and opt["label"]
                    if "required" in opt:
                        assert isinstance(opt["required"], bool)
        if name == "bug_report.yml":
            required_ids = {"version", "os", "install_method", "config", "repro", "expected", "actual"}
            assert required_ids.issubset(seen_ids), f"bug form missing ids: {required_ids - seen_ids}"
        else:
            assert {"problem", "solution"}.issubset(seen_ids), "feature form needs problem/solution"
    print("ok: pre-commit hooks, lefthook configs, and GitHub issue forms validated")


def check_workflow_and_cursor() -> None:
    wf = yaml.safe_load((ROOT / ".github" / "workflows" / "rustmetrics.yml").read_text(encoding="utf-8"))
    jobs = wf.get("jobs")
    assert isinstance(jobs, dict), "rustmetrics.yml jobs missing"
    assert jobs["test"]["name"] == "Format, clippy, and tests"
    assert jobs["test"]["runs-on"] == "ubuntu-latest"
    msrv = jobs.get("msrv")
    assert isinstance(msrv, dict) and msrv.get("runs-on") == "ubuntu-latest"
    msrv_runs = "\n".join(str(s.get("run", "")) for s in msrv.get("steps", []))
    assert "1.90" in msrv_runs and "cargo +1.90 check --workspace --all-targets --locked" in msrv_runs
    test_runs = "\n".join(str(s.get("run", "")) for s in jobs["test"]["steps"])
    for needle in (
        "bash examples/run-all.sh",
        "bash scripts/test_examples_stub.sh",
        "python3 scripts/test_docs.py",
    ):
        assert needle in test_runs, f"test job missing step command: {needle}"
    wf_text = (ROOT / ".github" / "workflows" / "rustmetrics.yml").read_text(encoding="utf-8")
    assert "pip install" not in wf_text and "pyyaml" not in wf_text.lower(), "CI must use preinstalled PyYAML (no unpinned pip)"
    example_steps = [s for s in jobs["test"]["steps"] if "bash examples/run-all.sh" in str(s.get("run", ""))]
    assert example_steps and all(
        str(s.get("env", {}).get("RUSTMETRICS_EXAMPLES_REQUIRE_ALL")) == "1" for s in example_steps
    ), "real examples CI step must set RUSTMETRICS_EXAMPLES_REQUIRE_ALL: '1'"

    mdc = (ROOT / "docs" / "agents" / "snippets" / ".cursor" / "rules" / "rustmetrics.mdc").read_text(
        encoding="utf-8"
    )
    assert mdc.startswith("---\n")
    frontmatter = mdc.split("---\n", 2)[1]
    fm = yaml.safe_load(frontmatter)
    assert isinstance(fm.get("description"), str) and fm["description"]
    assert fm.get("globs") == ["**/*.rs"], f"bad cursor globs: {fm.get('globs')!r}"
    assert fm.get("alwaysApply") is False, f"alwaysApply must be false: {fm.get('alwaysApply')!r}"
    print("ok: workflow jobs (test/msrv names, ubuntu-latest, commands) and Cursor frontmatter")


def check_snippets_and_toml() -> None:
    subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "generate_agent_snippets.py"), "--check"],
        check=True,
    )
    claude = (ROOT / "docs" / "agents" / "snippets" / "CLAUDE.md.snippet").read_text(encoding="utf-8")
    agents = (ROOT / "docs" / "agents" / "snippets" / "AGENTS.md.snippet").read_text(encoding="utf-8")
    assert claude == agents, "CLAUDE.md.snippet and AGENTS.md.snippet must be identical"

    readme = (ROOT / "README.md").read_text(encoding="utf-8")
    for block in re.findall(r"```toml\s*\n(.*?)```", readme, flags=re.S):
        tomllib.loads(block)
    for link in (
        "docs/agents/snippets/CLAUDE.md.snippet",
        "docs/agents/snippets/AGENTS.md.snippet",
        "docs/agents/snippets/.cursor/rules/rustmetrics.mdc",
        "docs/agents/README.md",
        "examples/README.md",
        "examples/agent-loop.sh",
        "examples/pre-commit.sh",
        "examples/pre-push.sh",
        "examples/lefthook.yml",
        ".pre-commit-hooks.yaml",
        "docs/ci/github-actions.md",
        "docs/ci/gitlab-ci.md",
        "docs/ci/azure-pipelines.md",
        "docs/ci/circleci.md",
        "docs/ci/jenkins.md",
        "docs/ci/local-hooks.md",
    ):
        assert link in readme, f"README.md missing link to {link}"
    assert "MSRV is `1.90`" in readme

    cargo_toml = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    assert cargo_toml["package"].get("rust-version") == "1.90", cargo_toml["package"].get("rust-version")
    for name in ("greenfield", "brownfield-ratchet", "monorepo-overrides", "llm-loop"):
        ex_toml = tomllib.loads((ROOT / "examples" / name / "Cargo.toml").read_text(encoding="utf-8"))
        assert "workspace" in ex_toml, f"examples/{name}/Cargo.toml missing [workspace]"
        assert (ROOT / "examples" / name / "src" / "main.rs").is_file(), f"{name} missing src/main.rs"
    print("ok: snippets generator --check, README links/TOML blocks, Cargo MSRV, example manifests")


def check_site_and_shell() -> None:
    html = (ROOT / "docs" / "index.html").read_text(encoding="utf-8")
    assert "<section id=\"agents\">" in html, "docs/index.html missing <section id=\"agents\">"
    for needle in (
        'id="agent-snippet-claude"',
        'data-copy="agent-snippet-claude"',
        'id="agent-snippet-agents"',
        'data-copy="agent-snippet-agents"',
        'id="agent-snippet-cursor"',
        'data-copy="agent-snippet-cursor"',
        "copy-btn",
        "docs/ci/gitlab-ci.md",
        "docs/ci/azure-pipelines.md",
        "docs/ci/circleci.md",
        "docs/ci/jenkins.md",
        "docs/ci/local-hooks.md",
        FAQ_QUESTION,
        "How do I make Claude Code / Codex / Cursor",
    ):
        assert needle in html, f"docs/index.html missing {needle!r}"
    assert "__AGENT_CLAUDE_SNIPPET__" not in html, "unreplaced snippet placeholder in index.html"
    template = (ROOT / "tools" / "site_template.html").read_text(encoding="utf-8")
    for label, markup in (("index.html", html), ("site_template.html", template)):
        assert markup.count("<section") == markup.count("</section>"), (
            f"{label}: unbalanced <section> ({markup.count('<section')}) vs </section> ({markup.count('</section>')})"
        )
        assert "</section>\n\n  </section>" not in markup, f"{label}: duplicate adjacent </section>"

    ignore_lines = [
        ln.strip()
        for ln in (ROOT / ".ignore").read_text(encoding="utf-8").splitlines()
        if ln.strip() and not ln.strip().startswith("#")
    ]
    assert ignore_lines == ["/examples/llm-loop/"], f".ignore must exclude only llm-loop dir: {ignore_lines}"

    for script_dir in ("examples", "scripts"):
        for sh in sorted((ROOT / script_dir).rglob("*.sh")):
            subprocess.run(["bash", "-n", str(sh)], check=True)
    print("ok: generated site #agents section, FAQ, CI links, and bash -n on all .sh scripts")


def main() -> int:
    check_ci_yaml_blocks()
    check_ci_release_pins()
    check_precommit_and_lefthook()
    check_issue_templates()
    check_workflow_and_cursor()
    check_snippets_and_toml()
    check_site_and_shell()
    print("scripts/test_docs.py: ALL CHECKS PASSED")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
