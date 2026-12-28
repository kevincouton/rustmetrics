use clap::Parser;
use rustmetrics::{run, Args, RunStatus};

fn base_args(dir: &std::path::Path) -> Args {
    let config_path = dir.join("test-config.toml");
    std::fs::write(
        &config_path,
        "[thresholds]\nmax_function_lines = 1000\nmax_dead_code_items = 100\n",
    )
    .unwrap();
    Args::parse_from([
        "rustmetrics",
        "--no-coverage",
        "--no-dead-code",
        "--config",
        &config_path.to_string_lossy(),
        "tests/fixtures/minimal_crate",
    ])
}

#[test]
fn unknown_format_is_rejected_with_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut args = base_args(dir.path());
    args.format = "xml".to_string();
    let err = run(args).expect_err("unknown format must fail");
    assert!(err.to_string().contains("unsupported format"), "{err}");
}

#[test]
fn output_flag_writes_markdown_to_file() {
    let dir = tempfile::tempdir().unwrap();
    let out_file = dir.path().join("summary.md");
    let mut args = base_args(dir.path());
    args.format = "markdown".to_string();
    args.output = Some(out_file.clone());

    let status = run(args).expect("run succeeds");
    assert_eq!(status, RunStatus::Ok);
    let content = std::fs::read_to_string(out_file).unwrap();
    assert!(content.contains("## rustmetrics report"));
}

use assert_cmd::Command;
use rustmetrics::model::{DeadCodeItem, FileCoverage, FunctionMetric, Report, UnusedDependency};
use rustmetrics::reporter::agent::{AgentOptions, AgentReporter};
use rustmetrics::reporter::html::HtmlReporter;
use rustmetrics::reporter::human::HumanReporter;
use rustmetrics::reporter::markdown::MarkdownReporter;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Output};

#[cfg(unix)]
const ALL_FORMATS: [&str; 9] = [
    "human", "json", "markdown", "md", "html", "sarif", "junit", "agent", "llm",
];

fn bin() -> Command {
    let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
    cmd.env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GITHUB_BASE_REF");
    cmd
}

fn python_has_jsonschema() -> bool {
    StdCommand::new("python3")
        .arg("-c")
        .arg("import jsonschema")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(unix)]
struct Fixture {
    parent: PathBuf,
    crate_root: PathBuf,
    stubbin: PathBuf,
}

#[cfg(unix)]
fn write_exec(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
fn git(dir: &Path, args: &[&str]) {
    let out = StdCommand::new("git")
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
fn fixture_sources() -> String {
    let mut src = String::new();
    for i in 0..6 {
        src.push_str(&format!("pub fn f{i}() -> i32 {{\n    {i}\n}}\n\n"));
    }
    src
}

#[cfg(unix)]
fn fixture_config(root: &Path) -> String {
    let cov = root.join("cov-stub.sh");
    let machete = root.join("machete-stub.sh");
    format!(
        "[providers.coverage]\nenabled = true\ncommand = '{}'\nbranch = true\n\
         [providers.dead_code]\nenabled = true\n\
         [providers.function_size]\nenabled = true\n\
         [providers.unused_deps]\nenabled = true\ncommand = '{}'\n\
         [thresholds]\nmin_line_coverage = 0.8\nmax_function_lines = 500\nmax_dead_code_items = 50\n",
        cov.display(),
        machete.display()
    )
}

#[cfg(unix)]
fn write_fixture(parent: &Path) -> Fixture {
    let root = parent.join("proj");
    std::fs::create_dir_all(root.join("src")).unwrap();
    let stubbin = parent.join("stubbin");
    std::fs::create_dir_all(&stubbin).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(root.join("src/lib.rs"), fixture_sources()).unwrap();
    std::fs::write(root.join("rustmetrics.toml"), fixture_config(&root)).unwrap();

    let machete = format!(
        "#!/bin/sh\necho 'machete progress junk' >&2\ncat <<'EOF'\n\
         {{\"crates\":[{{\"manifest_path\":\"{}/Cargo.toml\",\"package_name\":\"demo\",\"unused\":[\"dep0\",\"dep1\",\"dep2\",\"dep3\"]}}]}}\n\
         EOF\nexit 0\n",
        root.display()
    );
    write_exec(&root.join("machete-stub.sh"), &machete);
    let cargo_stub = "#!/bin/sh\necho 'cargo check progress junk' >&2\n\
         i=0\nwhile [ \"$i\" -lt 5 ]; do\n\
         ln=$((i + 3))\n\
         printf '{\"reason\":\"compiler-message\",\"message\":{\"code\":{\"code\":\"dead_code\"},\"level\":\"warning\",\"message\":\"function `unused_%s` is never used\",\"spans\":[{\"file_name\":\"%s\",\"line_start\":%s,\"column_start\":4}]}}\\n' \"$i\" \"$PWD/src/lib.rs\" \"$ln\"\n\
         i=$((i + 1))\n\
         done\nexit 0\n";
    write_exec(&stubbin.join("cargo"), cargo_stub);

    git(&root, &["init"]);
    git(&root, &["config", "user.email", "b1b@example.com"]);
    git(&root, &["config", "user.name", "B1b"]);
    git(&root, &["add", "Cargo.toml", "src/lib.rs"]);
    git(&root, &["commit", "-m", "base"]);
    let mut lib = std::fs::read_to_string(root.join("src/lib.rs")).unwrap();
    lib.push_str("\n// diff marker comment\n");
    std::fs::write(root.join("src/lib.rs"), lib).unwrap();

    Fixture {
        parent: parent.to_path_buf(),
        crate_root: root,
        stubbin,
    }
}

#[cfg(unix)]
fn write_cov_stub(fx: &Fixture) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let marker = fx.parent.join(format!("cov-marker-{n}.done"));
    let _ = std::fs::remove_file(&marker);
    let script = r#"#!/bin/sh
MARKER='__MARKER__'
if [ ! -f "$MARKER" ]; then
  touch "$MARKER"
  echo "cov progress stub stderr" >&2
  cat <<'JSON_EOF'
{"data":[{"totals":{"lines":{"count":100,"covered":95,"percent":95.0},"branches":{"count":0,"covered":0,"percent":0.0},"functions":{"count":10,"covered":9,"percent":90.0}},"files":[{"filename":"__CRATE__/src/lib.rs","summary":{"lines":{"count":100,"covered":95,"percent":95.0}},"segments":[]}]}],"type":"llvm.coverage.json.export"}
JSON_EOF
  exit 0
fi
echo "lcov progress stub stderr" >&2
echo "TN:"
echo "SF:src/lib.rs"
i=1
while [ "$i" -le 80 ]; do
  echo "DA:$i,1"
  i=$((i + 1))
done
echo "end_of_record"
exit 0
"#
    .replace("__MARKER__", &marker.to_string_lossy())
    .replace("__CRATE__", &fx.crate_root.to_string_lossy());
    write_exec(&fx.crate_root.join("cov-stub.sh"), &script);
}

#[cfg(unix)]
fn fixture_cmd(fx: &Fixture, args: &[&str]) -> Command {
    write_cov_stub(fx);
    let orig_path = std::env::var("PATH").unwrap_or_default();
    let stubbed_path = format!("{}:{}", fx.stubbin.display(), orig_path);
    let mut cmd = bin();
    cmd.current_dir(&fx.parent)
        .arg(&fx.crate_root)
        .args(args)
        .env("PATH", stubbed_path);
    cmd
}

#[cfg(unix)]
fn run_fixture(fx: &Fixture, args: &[&str]) -> Output {
    fixture_cmd(fx, args).output().unwrap()
}

fn assert_clean_exit(out: &Output, ctx: &str) {
    assert_eq!(
        out.status.code(),
        Some(0),
        "{ctx}: expected exit 0\nstderr:\n{}\nstdout:\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
}

fn assert_format_payload(format: &str, text: &str) {
    assert!(!text.starts_with('\u{feff}'), "{format}: BOM prefix");
    match format {
        "json" => {
            let v: Value = serde_json::from_str(text).expect("valid JSON payload");
            assert_eq!(v["schema_version"], 1);
            assert_eq!(v["crate_root"], ".");
        }
        "sarif" => {
            let v: Value = serde_json::from_str(text).expect("valid SARIF JSON");
            assert_eq!(v["version"], "2.1.0");
            assert!(v["runs"].is_array());
        }
        "junit" => {
            assert!(text.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
            assert!(text.trim_end().ends_with("</testsuites>"));
            assert!(text.contains("failures=\"0\""));
            assert!(!text.contains("<error "));
        }
        "html" => {
            assert!(text.starts_with("<!doctype html>"), "html doctype first");
            assert!(text.contains("<html"));
        }
        "human" => {
            assert!(text.starts_with("Crate:"), "human starts with Crate:");
            assert!(text.contains("Coverage"));
        }
        "markdown" | "md" => assert!(text.starts_with("## rustmetrics report")),
        "agent" | "llm" => assert!(text.starts_with("# RUSTMETRICS RESULT: PASS")),
        other => panic!("unexpected format {other}"),
    }
}

const JUNIT_COUNTS_PY: &str = r#"
import json, sys, xml.etree.ElementTree as ET
root = ET.parse(sys.argv[1]).getroot()
suites = list(root.iter("testsuite"))
assert suites, "no testsuite elements"
print(json.dumps({"tests": int(root.attrib["tests"]), "failures": sum(len(s.findall("failure")) for s in suites)}))
"#;

#[cfg(unix)]
#[test]
fn binary_pure_stdout_for_every_format_with_diff_and_unused_deps() {
    let dir = tempfile::tempdir().unwrap();
    let fx = write_fixture(dir.path());
    for format in ALL_FORMATS {
        let out = run_fixture(&fx, &["--diff-base", "HEAD", "--format", format]);
        assert_clean_exit(&out, format);
        let text = String::from_utf8(out.stdout).unwrap();
        assert_format_payload(format, &text);
        if matches!(format, "json" | "sarif" | "junit") {
            assert!(
                !text.contains(&fx.crate_root.to_string_lossy().to_string()),
                "{format} leaked absolute crate_root path"
            );
        }
        if format == "sarif" {
            let sarif: Value = serde_json::from_str(&text).unwrap();
            let mut found_uri = false;
            if let Some(results) = sarif["runs"][0]["results"].as_array() {
                for res in results {
                    if let Some(locs) = res["locations"].as_array() {
                        for loc in locs {
                            if let Some(uri) =
                                loc["physicalLocation"]["artifactLocation"]["uri"].as_str()
                            {
                                found_uri = true;
                                assert!(!uri.starts_with('/'), "SARIF uri must be relative: {uri}");
                            }
                        }
                    }
                }
            }
            assert!(found_uri, "expected SARIF results with relative locations");
        }
        if format == "junit" {
            let tmp = tempfile::tempdir().unwrap();
            let p = tmp.path().join("j.xml");
            std::fs::write(&p, &text).unwrap();
            let py = StdCommand::new("python3")
                .args(["-c", JUNIT_COUNTS_PY])
                .arg(&p)
                .output();
            if let Ok(py) = py {
                assert!(py.status.success(), "ElementTree parse failed");
                let counts: Value = serde_json::from_slice(&py.stdout).unwrap();
                assert_eq!(counts["failures"], 0);
            }
        }
    }

    let json_out = run_fixture(&fx, &["--diff-base", "HEAD", "--format", "json"]);
    let v: Value = serde_json::from_str(&String::from_utf8(json_out.stdout).unwrap()).unwrap();
    assert_eq!(v["dead_code"].as_array().unwrap().len(), 5);
    assert_eq!(v["function_sizes"].as_array().unwrap().len(), 6);
    assert_eq!(v["unused_deps"].as_array().unwrap().len(), 4);
    assert!(v["diff_coverage"].is_object());
    assert!(v["meta"].is_null());
    for item in v["dead_code"].as_array().unwrap() {
        assert!(item["file"].as_str().unwrap().starts_with("src/"));
    }
    for dep in v["unused_deps"].as_array().unwrap() {
        assert_eq!(dep["manifest_path"], "Cargo.toml");
    }
}

#[cfg(unix)]
#[test]
fn binary_output_file_leaves_stdout_empty_and_compact_json_single_line() {
    let dir = tempfile::tempdir().unwrap();
    let fx = write_fixture(dir.path());
    for format in ALL_FORMATS {
        let out_path = dir.path().join(format!("out-{format}.txt"));
        let os_args = [
            "--diff-base",
            "HEAD",
            "--format",
            format,
            "-o",
            out_path.to_str().unwrap(),
        ];
        let out = fixture_cmd(&fx, &os_args).output().unwrap();
        assert_clean_exit(&out, format);
        assert!(
            out.stdout.is_empty(),
            "{format}: stdout must be completely empty with -o"
        );
        let written = std::fs::read_to_string(&out_path).unwrap();
        assert_format_payload(format, &written);
    }

    let compact = run_fixture(&fx, &["--format", "json", "--compact-json"]);
    assert_clean_exit(&compact, "compact-json stdout");
    let text = String::from_utf8(compact.stdout).unwrap();
    let trimmed = text.trim_end_matches('\n');
    assert!(!trimmed.contains('\n'), "compact JSON must be one line");
    let v: Value = serde_json::from_str(trimmed).unwrap();
    assert_eq!(v["schema_version"], 1);
    assert_eq!(v["dead_code"].as_array().unwrap().len(), 5);

    let compact_file = dir.path().join("compact.json");
    let out = fixture_cmd(&fx, &["--format", "json", "--compact-json", "-o"])
        .arg(&compact_file)
        .output()
        .unwrap();
    assert_clean_exit(&out, "compact-json -o");
    assert!(out.stdout.is_empty());
    let file_text = std::fs::read_to_string(&compact_file).unwrap();
    assert!(!file_text.trim_end_matches('\n').contains('\n'));
    assert_eq!(
        serde_json::from_str::<Value>(&file_text).unwrap(),
        serde_json::from_str::<Value>(&text).unwrap()
    );

    let agent_compact = run_fixture(&fx, &["--format", "agent", "--compact-json"]);
    assert_clean_exit(&agent_compact, "agent --compact-json");
    assert!(String::from_utf8(agent_compact.stdout)
        .unwrap()
        .starts_with("# RUSTMETRICS RESULT:"));
}

#[cfg(unix)]
#[test]
fn binary_quiet_suppresses_stderr_and_keeps_errors_when_fatal() {
    let dir = tempfile::tempdir().unwrap();
    let fx = write_fixture(dir.path());
    let default_run = run_fixture(&fx, &["--diff-base", "HEAD", "--format", "json"]);
    assert_clean_exit(&default_run, "default stderr");
    assert!(
        !default_run.stderr.is_empty(),
        "non-quiet default must keep progress on stderr"
    );

    for format in ALL_FORMATS {
        for flag in ["-q", "--quiet"] {
            let out = run_fixture(&fx, &["--diff-base", "HEAD", "--format", format, flag]);
            assert_clean_exit(&out, &format!("{format} {flag}"));
            assert!(
                out.stderr.is_empty(),
                "{format} {flag}: stderr not empty: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_format_payload(format, &String::from_utf8(out.stdout).unwrap());
        }
    }

    let quiet_file = dir.path().join("quiet.json");
    let out = fixture_cmd(&fx, &["--format", "json", "-q", "-o"])
        .arg(&quiet_file)
        .output()
        .unwrap();
    assert_clean_exit(&out, "quiet -o");
    assert!(out.stdout.is_empty() && out.stderr.is_empty());

    let bad_cfg = run_fixture(
        &fx,
        &[
            "-q",
            "--format",
            "json",
            "--config",
            "/nonexistent/b1b-missing.toml",
        ],
    );
    assert_eq!(bad_cfg.status.code(), Some(2));
    assert!(bad_cfg.stdout.is_empty());
    let err_text = String::from_utf8_lossy(&bad_cfg.stderr);
    assert!(
        err_text.contains("error:") && err_text.contains("remediation:"),
        "{err_text}"
    );

    let bad_ref = run_fixture(
        &fx,
        &[
            "--quiet",
            "--format",
            "json",
            "--diff-base",
            "nonexistent-b1b-ref",
        ],
    );
    assert_eq!(bad_ref.status.code(), Some(3));
    assert!(bad_ref.stdout.is_empty());
    assert!(String::from_utf8_lossy(&bad_ref.stderr).contains("error:"));
}

#[cfg(unix)]
#[test]
fn binary_max_rows_caps_human_md_html_and_never_json_sarif_junit_agent() {
    let dir = tempfile::tempdir().unwrap();
    let fx = write_fixture(dir.path());
    for format in ["human", "markdown", "html"] {
        let out = run_fixture(&fx, &["--format", format, "--max-rows", "2"]);
        assert_clean_exit(&out, format);
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            text.contains("showing 2 of 5"),
            "{format} dead cap:\n{text}"
        );
        assert!(text.contains("showing 2 of 6"), "{format} fn cap:\n{text}");
        assert!(text.contains("showing 2 of 4"), "{format} dep cap:\n{text}");
        assert!(text.contains("more items omitted"));
    }

    let json_capped = run_fixture(&fx, &["--format", "json", "--max-rows", "2"]);
    assert_clean_exit(&json_capped, "json --max-rows");
    let v: Value = serde_json::from_str(&String::from_utf8(json_capped.stdout).unwrap()).unwrap();
    assert_eq!(v["dead_code"].as_array().unwrap().len(), 5);
    assert_eq!(v["function_sizes"].as_array().unwrap().len(), 6);
    assert_eq!(v["unused_deps"].as_array().unwrap().len(), 4);
    assert!(v["meta"].is_null());

    let with_meta = run_fixture(&fx, &["--format", "json", "--max-rows", "2", "--meta"]);
    assert_clean_exit(&with_meta, "json --meta");
    let v: Value = serde_json::from_str(&String::from_utf8(with_meta.stdout).unwrap()).unwrap();
    assert_eq!(v["meta"]["rustmetrics_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["meta"]["truncated"], false, "json rows are never capped");
    assert!(v["meta"].get("timings_ms").is_none());

    let timings = run_fixture(
        &fx,
        &["--diff-base", "HEAD", "--format", "json", "--timings"],
    );
    assert_clean_exit(&timings, "json --timings");
    let v: Value = serde_json::from_str(&String::from_utf8(timings.stdout).unwrap()).unwrap();
    for key in [
        "coverage",
        "dead_code",
        "function_size",
        "unused_deps",
        "diff_coverage",
    ] {
        assert!(
            v["meta"]["timings_ms"][key].is_u64(),
            "timings_ms.{key} missing: {}",
            v["meta"]
        );
    }

    for format in ["sarif", "junit"] {
        let out = run_fixture(&fx, &["--format", format, "--max-rows", "2"]);
        assert_clean_exit(&out, format);
        assert_format_payload(format, &String::from_utf8(out.stdout).unwrap());
    }
    let agent_base = run_fixture(&fx, &["--format", "agent"]);
    let agent_capped = run_fixture(&fx, &["--format", "agent", "--max-rows", "2"]);
    assert_eq!(
        agent_base.stdout, agent_capped.stdout,
        "max-rows never caps agent"
    );
}

fn rich_cap_report() -> Report {
    let mut r = Report::new(PathBuf::from("/var/tmp/build-root/demo"));
    for i in 0..105 {
        r.dead_code.push(DeadCodeItem {
            file: PathBuf::from("src/lib.rs"),
            name: format!("dead_{i}"),
            item_kind: "function".into(),
            line: i + 1,
            column: 1,
        });
    }
    for i in 0..30 {
        r.function_sizes.push(FunctionMetric {
            file: PathBuf::from("src/lib.rs"),
            name: format!("func_{i}"),
            line_start: i * 4 + 1,
            line_end: i * 4 + 3,
            line_count: 3,
            statement_count: 1,
        });
    }
    for i in 0..6 {
        r.unused_deps.push(UnusedDependency {
            manifest_path: PathBuf::from("Cargo.toml"),
            package_name: "demo".into(),
            name: format!("dep{i}"),
        });
    }
    for i in 0..4 {
        r.file_coverage.push(FileCoverage {
            file: PathBuf::from(format!("src/f{i}.rs")),
            lines_covered: 10,
            lines_total: 20,
            line_rate: 0.5,
            uncovered_lines: vec![1],
        });
    }
    r
}

#[test]
fn max_rows_renderers_preserve_defaults_and_cap_cleanly() {
    let r = rich_cap_report();
    let md_default = MarkdownReporter.render_with_min_lines(&r, 10);
    assert!(md_default.contains("_Showing first 100 of 105 dead-code items._"));
    assert!(md_default.contains("### Largest functions (top 25)"));
    assert!(md_default.contains("### Lowest coverage files (bottom 10"));
    assert!(!md_default.contains("showing 2 of"));

    let html_default = HtmlReporter.render_with_min_lines(&r, 10);
    assert!(!html_default.contains("__DEAD_CAP_NOTE__"));
    assert!(!html_default.contains("__FUNC_CAP_NOTE__"));
    assert!(!html_default.contains("showing 2 of"));

    let md = MarkdownReporter.render_with_options(&r, 10, Some(2));
    for needle in [
        "showing 2 of 105",
        "showing 2 of 30",
        "showing 2 of 6",
        "showing 2 of 4",
    ] {
        assert!(md.contains(needle), "md missing {needle}:\n{md}");
    }
    let human = HumanReporter.render_with_options(&r, 10, Some(2));
    assert!(human.contains("showing 2 of 105") && human.contains("showing 2 of 6"));
    assert!(human.contains("showing 2 of 6 (4 more items omitted"));

    let html = HtmlReporter.render_with_options(&r, 10, Some(2));
    assert!(!html.contains("__DEAD_CAP_NOTE__") && !html.contains("__FUNC_CAP_NOTE__"));
    assert!(html.contains("showing 2 of 105") && html.contains("showing 2 of 30"));
    assert!(html.contains("showing 2 of 6") && html.contains("showing 2 of 4"));
    let mut rest = html.as_str();
    while let Some(start) = rest.find("<tbody>") {
        let tail = &rest[start + "<tbody>".len()..];
        let end = tail.find("</tbody>").expect("closed tbody");
        assert!(!tail[..end].contains("<p "), "no <p> inside <tbody>");
        rest = &tail[end..];
    }

    let mut agent_opts = AgentOptions {
        max_findings: 1,
        max_findings_explicit: true,
        ..Default::default()
    };
    assert!(AgentReporter::new(agent_opts.clone()).is_truncated(&r));
    agent_opts.max_findings = 500;
    assert!(!AgentReporter::new(agent_opts).is_truncated(&r));
}

#[test]
fn print_schema_cli_early_exit_conflicts_and_structure() {
    let bare = bin().arg("--print-schema").output().unwrap();
    assert_clean_exit(&bare, "bare --print-schema");
    assert!(bare.stderr.is_empty());
    let schema: Value = serde_json::from_slice(&bare.stdout).unwrap();
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"], serde_json::json!(["crate_root"]));
    assert!(schema["$schema"].as_str().unwrap().contains("2020-12"));
    assert_eq!(
        schema["$defs"]["FileCoverage"]["additionalProperties"],
        serde_json::json!(false)
    );
    for (name, def) in schema["$defs"].as_object().unwrap() {
        if def["type"] == "object" {
            assert_eq!(
                def["additionalProperties"],
                serde_json::json!(false),
                "$defs.{name} must set additionalProperties: false"
            );
        }
    }
    let props = schema["properties"].as_object().unwrap();
    for key in [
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
    ] {
        assert!(props.contains_key(key), "schema missing property {key}");
    }
    let meta_req = schema["$defs"]["ReportMeta"]["required"]
        .as_array()
        .unwrap();
    assert_eq!(meta_req.len(), 2);
    assert!(meta_req.contains(&Value::from("rustmetrics_version")));
    assert!(meta_req.contains(&Value::from("truncated")));
    let timings_req = schema["$defs"]["TimingsMs"]["required"]
        .as_array()
        .map(Vec::len)
        .unwrap_or(0);
    assert_eq!(timings_req, 0);

    let report_arg = bin().args(["--print-schema", "report"]).output().unwrap();
    assert_clean_exit(&report_arg, "--print-schema report");
    assert_eq!(
        serde_json::from_slice::<Value>(&report_arg.stdout).unwrap(),
        schema
    );

    let spaced = bin().args(["--print-schema", "config"]).output().unwrap();
    assert_clean_exit(&spaced, "--print-schema config");
    assert!(spaced.stderr.is_empty());
    let cfg_schema = bin().arg("--config-schema").output().unwrap();
    assert_clean_exit(&cfg_schema, "--config-schema");
    assert_eq!(
        serde_json::from_slice::<Value>(&spaced.stdout).unwrap(),
        serde_json::from_slice::<Value>(&cfg_schema.stdout).unwrap()
    );

    for bad_args in [
        vec!["--print-schema", "bogus"],
        vec!["--print-schema", "--check-config"],
        vec!["--print-schema", "--config-schema"],
    ] {
        let out = bin().args(&bad_args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad_args:?}");
        assert!(out.stdout.is_empty());
    }
}

#[cfg(unix)]
#[test]
fn print_schema_spawns_zero_subprocesses_even_in_non_git_dir() {
    let dir = tempfile::tempdir().unwrap();
    let spy_dir = dir.path().join("spybin");
    std::fs::create_dir_all(&spy_dir).unwrap();
    let log = dir.path().join("spy.log");
    for tool in ["cargo", "cargo-llvm-cov", "cargo-machete", "git"] {
        write_exec(
            &spy_dir.join(tool),
            &format!("#!/bin/sh\necho {tool} >> '{}'\nexit 1\n", log.display()),
        );
    }
    let path = format!(
        "{}:{}",
        spy_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = bin()
        .args(["--print-schema", "--config", "/nonexistent/b1b-no.toml"])
        .current_dir(dir.path())
        .env("PATH", path)
        .env("SPY_LOG", &log)
        .output()
        .unwrap();
    assert_clean_exit(&out, "spied --print-schema");
    assert!(out.stderr.is_empty());
    let _: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!log.exists(), "early exit must spawn zero subprocesses");
}

#[test]
fn report_json_roundtrip_defaults_and_docs_fixture_valid() {
    let docs_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/report.json");
    let docs_text = std::fs::read_to_string(docs_path).unwrap();
    let doc_report: Report = serde_json::from_str(&docs_text).unwrap();
    assert_eq!(doc_report.schema_version, 1);
    let reser: Value = serde_json::to_value(&doc_report).unwrap();
    assert_eq!(reser["schema_version"], 1);
    assert_eq!(reser["crate_root"], ".");

    let minimal: Report = serde_json::from_str(r#"{"crate_root":"/abs/anywhere"}"#).unwrap();
    assert_eq!(minimal.schema_version, 1);
    assert!(minimal.dead_code.is_empty() && minimal.coverage.is_none() && minimal.meta.is_none());
    let s: Value = serde_json::to_value(&minimal).unwrap();
    assert_eq!(s["crate_root"], ".");
    assert!(s.get("meta").is_none() && s.get("errors").is_none());
    assert!(s.get("unused_deps").is_none() && s.get("file_coverage").is_none());
    assert_eq!(s["coverage"], Value::Null);
    assert_eq!(s["dead_code"], serde_json::json!([]));

    let mut with_meta = Report::new(PathBuf::from("/abs/root"));
    with_meta.meta = Some(rustmetrics::model::ReportMeta {
        rustmetrics_version: env!("CARGO_PKG_VERSION").to_string(),
        git_commit: None,
        timings_ms: None,
        truncated: true,
        coverage_invocations: None,
    });
    let ser = serde_json::to_string(&with_meta).unwrap();
    let back: Report = serde_json::from_str(&ser).unwrap();
    assert_eq!(
        back.meta.unwrap().rustmetrics_version,
        env!("CARGO_PKG_VERSION")
    );
}

#[test]
fn emitted_schema_validates_docs_and_fresh_json_with_python_jsonschema() {
    if !python_has_jsonschema() {
        eprintln!(
            "python3 jsonschema unavailable — skipping validator run (CI site venv covers it)"
        );
        return;
    }
    let schema_out = bin().arg("--print-schema").output().unwrap();
    assert_clean_exit(&schema_out, "schema for python validation");
    let dir = tempfile::tempdir().unwrap();
    let schema_path = dir.path().join("schema.json");
    std::fs::write(&schema_path, &schema_out.stdout).unwrap();

    let crate_dir = dir.path().join("freshcrate");
    std::fs::create_dir_all(crate_dir.join("src")).unwrap();
    std::fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = \"fresh\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(crate_dir.join("src/lib.rs"), "pub fn ok() -> u8 { 1 }\n").unwrap();
    let fresh = bin()
        .arg(&crate_dir)
        .args(["--no-coverage", "--no-dead-code", "--format", "json"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_clean_exit(&fresh, "fresh json report");
    let fresh_path = dir.path().join("fresh.json");
    std::fs::write(&fresh_path, &fresh.stdout).unwrap();
    let docs_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/report.json");

    let code = r#"
import json, sys, jsonschema
with open(sys.argv[1]) as f: schema = json.load(f)
cls = jsonschema.validators.validator_for(schema)
cls.check_schema(schema)
v = cls(schema)
for p in sys.argv[2:]:
    with open(p) as f: doc = json.load(f)
    v.validate(doc)
print("validated", len(sys.argv) - 2)
"#;
    let out = StdCommand::new("python3")
        .arg("-c")
        .arg(code)
        .arg(&schema_path)
        .arg(docs_path)
        .arg(&fresh_path)
        .output()
        .expect("run python3 jsonschema");
    assert!(
        out.status.success(),
        "jsonschema validation failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
#[test]
fn binary_json_deterministic_across_parent_dirs_and_crate_copies() {
    let base = tempfile::tempdir().unwrap();
    let p1 = base.path().join("parent-one");
    let p2 = base.path().join("parent-two");
    std::fs::create_dir_all(&p1).unwrap();
    std::fs::create_dir_all(&p2).unwrap();
    let fx1 = write_fixture(&p1);
    let fx2 = write_fixture(&p2);

    let run_rel = |fx: &Fixture, extra: &[&str]| -> Output {
        write_cov_stub(fx);
        let orig = std::env::var("PATH").unwrap_or_default();
        let path = format!("{}:{}", fx.stubbin.display(), orig);
        bin()
            .current_dir(&fx.parent)
            .arg("proj")
            .args(extra)
            .env("PATH", path)
            .output()
            .unwrap()
    };

    let rel1 = run_rel(&fx1, &["--format", "json"]);
    let rel2 = run_rel(&fx2, &["--format", "json"]);
    assert_clean_exit(&rel1, "rel1");
    assert_clean_exit(&rel2, "rel2");
    assert_eq!(
        rel1.stdout, rel2.stdout,
        "two parent dirs must give identical bytes"
    );
    let text1 = String::from_utf8(rel1.stdout.clone()).unwrap();
    assert!(
        text1.starts_with("{\n  \"schema_version\": 1,"),
        "schema_version first: {text1:.80}"
    );

    let abs1 = run_fixture(&fx1, &["--format", "json"]);
    let strip1 = run_fixture(&fx1, &["--format", "json", "--strip-root"]);
    assert_eq!(
        abs1.stdout, rel1.stdout,
        "abs vs rel crate_root arg must not affect JSON"
    );
    assert_eq!(
        abs1.stdout, strip1.stdout,
        "--strip-root is idempotent with defaults"
    );

    let meta1 = run_rel(&fx1, &["--format", "json", "--meta"]);
    let meta2 = run_rel(&fx2, &["--format", "json", "--meta"]);
    assert_clean_exit(&meta1, "meta1");
    assert_eq!(
        meta1.stdout, meta2.stdout,
        "--meta without --timings is deterministic"
    );

    let f1 = fx1.parent.join("report-a.json");
    let f2 = fx2.parent.join("report-b.json");
    for (fx, path) in [(&fx1, &f1), (&fx2, &f2)] {
        let out = fixture_cmd(fx, &["--format", "json", "-o"])
            .arg(path)
            .output()
            .unwrap();
        assert_clean_exit(&out, "deterministic -o");
        assert!(out.stdout.is_empty());
    }
    assert_eq!(std::fs::read(&f1).unwrap(), std::fs::read(&f2).unwrap());

    let agent1 = run_fixture(&fx1, &["--format", "agent"]);
    let agent2 = run_fixture(&fx1, &["--format", "agent"]);
    assert_clean_exit(&agent1, "agent1");
    assert_eq!(
        agent1.stdout, agent2.stdout,
        "agent output byte-identical across runs"
    );
}
