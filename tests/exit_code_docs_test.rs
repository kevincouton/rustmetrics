use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const EXIT_CODE_LINE: &str = "- Exit codes: 0 = pass; 1 = threshold violations (edit code/tests and re-run); 2 = config/CLI error; 3 = missing/broken external tool; 4 = timeout.";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run_bin(args: &[&str], dir: &Path, extra_env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rustmetrics"));
    cmd.args(args).current_dir(dir);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    rustmetrics::providers::sanitize_nested_coverage_env(&mut cmd);
    cmd.output().expect("spawn rustmetrics binary")
}

fn write_size_fixture(dir: &Path, max_lines: usize) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        "pub fn alpha(x: u32) -> u32 {\n    x\n}\npub fn beta(x: u32) -> u32 {\n    alpha(x) + 1\n}\n",
    )
    .unwrap();
    fs::write(
        dir.join("rustmetrics.toml"),
        format!("[thresholds]\nmax_function_lines = {max_lines}\n"),
    )
    .unwrap();
}

#[test]
fn snippets_share_canonical_contract_and_exit_codes() {
    let root = repo_root();
    let claude = fs::read_to_string(root.join("docs/agents/snippets/CLAUDE.md.snippet")).unwrap();
    let agents = fs::read_to_string(root.join("docs/agents/snippets/AGENTS.md.snippet")).unwrap();
    let cursor =
        fs::read_to_string(root.join("docs/agents/snippets/.cursor/rules/rustmetrics.mdc"))
            .unwrap();
    let docs_readme = fs::read_to_string(root.join("docs/agents/README.md")).unwrap();

    assert_eq!(
        claude, agents,
        "CLAUDE and AGENTS snippets must share identical core contract"
    );
    for content in [&claude, &agents, &cursor] {
        assert!(
            content.contains(EXIT_CODE_LINE),
            "exit code line missing in snippet"
        );
        assert!(content.contains("## Rust quality gate (rustmetrics)"));
        assert!(content.contains("Stop after 3 fix-and-verify iterations"));
    }
    assert!(cursor.starts_with("---\n"));
    assert!(cursor.contains("globs: [\"**/*.rs\"]"));
    assert!(cursor.contains("alwaysApply: false"));
    assert!(
        docs_readme.contains(claude.trim()),
        "README canonical block must match snippet verbatim"
    );
    for row in ["| `0` |", "| `1` |", "| `2` |", "| `3` |", "| `4` |"] {
        assert!(
            docs_readme.contains(row),
            "exit code table row missing: {row}"
        );
    }
}

#[test]
fn real_binary_pass_and_violation_match_documented_exit_codes() {
    let tmp = tempfile::tempdir().unwrap();
    write_size_fixture(tmp.path(), 100);
    let pass = run_bin(&[".", "--no-coverage", "--no-dead-code"], tmp.path(), &[]);
    assert_eq!(
        pass.status.code(),
        Some(0),
        "pass should exit 0: {:?}",
        pass.stderr
    );

    write_size_fixture(tmp.path(), 1);
    let violation = run_bin(&[".", "--no-coverage", "--no-dead-code"], tmp.path(), &[]);
    assert_eq!(violation.status.code(), Some(1), "violation should exit 1");
}

#[test]
fn real_binary_config_and_tool_error_codes_match_standard_taxonomy_when_available() {
    let help = run_bin(&["--help"], &repo_root(), &[]);
    let help_text = String::from_utf8_lossy(&help.stdout);
    let supports_standard_taxonomy = help_text.contains("--exit-code-mode");

    let tmp = tempfile::tempdir().unwrap();
    write_size_fixture(tmp.path(), 100);
    let bad_format = run_bin(
        &[".", "--no-coverage", "--no-dead-code", "--format", "xml"],
        tmp.path(),
        &[],
    );
    assert!(!bad_format.status.success());

    let bad_toml = tmp.path().join("bad.toml");
    fs::write(&bad_toml, "[thresholds\nmin_line_coverage = \"oops\"").unwrap();
    let cfg_err = run_bin(
        &[
            ".",
            "--no-coverage",
            "--no-dead-code",
            "--config",
            bad_toml.to_str().unwrap(),
        ],
        tmp.path(),
        &[],
    );
    assert!(!cfg_err.status.success());

    let empty_bin = tmp.path().join("empty-bin");
    fs::create_dir_all(&empty_bin).unwrap();
    let path_env = empty_bin.to_str().unwrap();
    let tool_err = run_bin(
        &[".", "--no-coverage", "--no-dead-code", "--unused-deps"],
        tmp.path(),
        &[("PATH", path_env)],
    );
    assert!(!tool_err.status.success());

    if supports_standard_taxonomy {
        assert_eq!(
            bad_format.status.code(),
            Some(2),
            "invalid --format -> exit 2"
        );
        assert_eq!(cfg_err.status.code(), Some(2), "invalid TOML -> exit 2");
        assert_eq!(
            tool_err.status.code(),
            Some(3),
            "missing cargo-machete -> exit 3"
        );
    } else {
        // Pre-Wave-A base maps all errors to exit 1; after controller rebases onto Wave A/B
        // the binary advertises --exit-code-mode and the assertions above enforce 2 and 3.
        assert_eq!(bad_format.status.code(), Some(1));
        assert_eq!(cfg_err.status.code(), Some(1));
        assert_eq!(tool_err.status.code(), Some(1));
    }
}
