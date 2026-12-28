//! Regression guard: execute the real `action.yml` step scripts under GitHub's exact
//! `shell: bash` invocation (`bash --noprofile --norc -eo pipefail`) so a non-zero
//! rustmetrics binary exit can never abort `run-metrics` before writing outputs.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

fn step_script(name: &str) -> String {
    let text = include_str!("../action.yml");
    let lines: Vec<&str> = text.lines().collect();
    let header = format!("    - name: {name}");
    let start = lines
        .iter()
        .position(|l| *l == header)
        .expect("action step present");
    let run_idx = (start + 1..lines.len())
        .take_while(|&i| !lines[i].starts_with("    - name:"))
        .find(|&i| lines[i] == "      run: |")
        .expect("run: | block present");
    let mut script = String::new();
    for line in &lines[run_idx + 1..] {
        if let Some(body) = line.strip_prefix("        ") {
            script.push_str(body);
            script.push('\n');
        } else if line.trim().is_empty() {
            script.push('\n');
        } else {
            break;
        }
    }
    script
}

struct ActionEnv {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
    runner_temp: std::path::PathBuf,
    github_output: std::path::PathBuf,
    summary: std::path::PathBuf,
}

impl ActionEnv {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let runner_temp = root.join("runner-temp");
        let bin_dir = runner_temp.join("rustmetrics-tool/bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();

        let stub = bin_dir.join("rustmetrics");
        std::fs::write(
            &stub,
            r#"#!/bin/sh
for a in "$@"; do
  if [ "$a" = "--help" ]; then
    if [ "${STUB_NO_ANNOTATE_HELP:-false}" = "true" ]; then
      printf 'Usage: rustmetrics [OPTIONS] [CRATE_ROOT]\nOptions:\n      --format <FORMAT>\n'
    else
      printf 'Usage: rustmetrics [OPTIONS] [CRATE_ROOT]\nOptions:\n      --annotate             Emit GitHub annotations\n'
    fi
    exit 0
  fi
done
all_args="$*"
out=""
fmt=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--output" ]; then
    shift
    out="$1"
  fi
  if [ "$1" = "--format" ]; then
    shift
    fmt="$1"
  fi
  shift
done
if [ -n "${STUB_ARGS_LOG:-}" ]; then
  printf '%s\n' "$all_args" >> "$STUB_ARGS_LOG"
fi
if [ "$STUB_WRITE_FILE" = "true" ] && [ -n "$out" ] && [ "$fmt" != "sarif" ]; then
  printf '## stub summary\n' > "$out"
fi
if [ "${STUB_WRITE_SARIF:-false}" = "true" ] && [ "$fmt" = "sarif" ] && [ -n "$out" ]; then
  printf '{"version":"2.1.0","runs":[]}\n' > "$out"
fi
exit "$STUB_RC"
"#,
        )
        .unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

        let github_output = root.join("github-output");
        let summary = root.join("step-summary");
        std::fs::write(&github_output, "").unwrap();
        Self {
            _dir: dir,
            root,
            runner_temp,
            github_output,
            summary,
        }
    }

    fn run_bash_step(&self, script: &str, extra_env: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new("bash");
        cmd.args(["--noprofile", "--norc", "-eo", "pipefail", "-c", script])
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.root.join("home"))
            .env("RUNNER_TEMP", &self.runner_temp)
            .env("GITHUB_OUTPUT", &self.github_output)
            .env("GITHUB_STEP_SUMMARY", &self.summary)
            .env("RM_CRATE_ROOT", ".")
            .env("RM_CONFIG", "")
            .env("RM_DIFF_BASE", "");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.output().expect("run bash step")
    }
}

#[test]
fn composite_run_metrics_and_enforce_behave_under_errexit() {
    let run_metrics = step_script("Run rustmetrics and write Job Summary");
    let enforce = step_script("Enforce thresholds");

    for rc in [0, 1, 2, 3, 4, 42] {
        for fov in ["true", "false"] {
            for cote in ["true", "false"] {
                let env = ActionEnv::new();
                let stub_rc = rc.to_string();
                let out = env.run_bash_step(
                    &run_metrics,
                    &[("STUB_RC", &stub_rc), ("STUB_WRITE_FILE", "true")],
                );
                assert!(
                    out.status.success(),
                    "run-metrics step itself failed for bin rc={rc}: {}",
                    String::from_utf8_lossy(&out.stderr)
                );

                let gh_out = std::fs::read_to_string(&env.github_output).unwrap();
                let expected_out = format!("exit-code={rc}");
                assert!(
                    gh_out.lines().any(|l| l == expected_out),
                    "missing {expected_out} in {gh_out:?}"
                );
                let summary = std::fs::read_to_string(&env.summary).unwrap_or_default();
                assert!(
                    summary.contains("## stub summary"),
                    "summary must be written on rc={rc}: {summary:?}"
                );

                let parsed_rc = gh_out
                    .lines()
                    .find_map(|l| l.strip_prefix("exit-code="))
                    .expect("exit-code line in GITHUB_OUTPUT")
                    .to_string();
                assert_eq!(parsed_rc, rc.to_string());
                let enforce_out = env.run_bash_step(
                    &enforce,
                    &[
                        ("RM_RC", &parsed_rc),
                        ("FAIL_ON_VIOLATION", fov),
                        ("CONTINUE_ON_TOOL_ERROR", cote),
                    ],
                );
                let expected_ok =
                    rc == 0 || (rc == 1 && fov == "false") || (rc != 1 && cote == "true");
                assert_eq!(
                    enforce_out.status.success(),
                    expected_ok,
                    "enforce mismatch for rc={rc} fov={fov} cote={cote}: {}",
                    String::from_utf8_lossy(&enforce_out.stderr)
                );
            }
        }
    }

    // Enforce thresholds must run via `always()` even if a prior step failed or was skipped.
    let action_text = include_str!("../action.yml");
    let enforce_idx = action_text
        .find("    - name: Enforce thresholds")
        .expect("Enforce thresholds step present");
    assert!(
        action_text[enforce_idx..].contains("      if: ${{ always() }}"),
        "Enforce thresholds must have `if: ${{ always() }}` so it runs even after step failure"
    );
}

#[test]
fn run_metrics_without_summary_file_still_writes_exit_code_and_exits_zero() {
    let run_metrics = step_script("Run rustmetrics and write Job Summary");
    for rc in [0, 2, 3] {
        let env = ActionEnv::new();
        let stub_rc = rc.to_string();
        let out = env.run_bash_step(
            &run_metrics,
            &[("STUB_RC", &stub_rc), ("STUB_WRITE_FILE", "false")],
        );
        assert!(out.status.success(), "{rc} must not fail step under -e");
        let gh_out = std::fs::read_to_string(&env.github_output).unwrap();
        assert!(gh_out.lines().any(|l| l == format!("exit-code={rc}")));
        assert!(!env.summary.exists() || std::fs::metadata(&env.summary).unwrap().len() == 0);
    }
}

#[test]
fn enforce_rejects_invalid_or_missing_exit_code_even_under_errexit() {
    let enforce = step_script("Enforce thresholds");
    let bad_values = [
        "",
        "abc",
        "1;exit 0",
        "00",
        "-1",
        "256",
        "99999999999999999999",
    ];
    for bad in bad_values {
        for fov in ["true", "false"] {
            for cote in ["true", "false"] {
                let env = ActionEnv::new();
                let out = env.run_bash_step(
                    &enforce,
                    &[
                        ("RM_RC", bad),
                        ("FAIL_ON_VIOLATION", fov),
                        ("CONTINUE_ON_TOOL_ERROR", cote),
                    ],
                );
                assert_eq!(
                    out.status.code(),
                    Some(1),
                    "invalid RM_RC={bad:?} (fov={fov} cote={cote}) must fail closed: stderr={} stdout={}",
                    String::from_utf8_lossy(&out.stderr),
                    String::from_utf8_lossy(&out.stdout)
                );
                assert!(
                    String::from_utf8_lossy(&out.stderr).contains("::error::"),
                    "::error:: diagnostic expected on stderr for RM_RC={bad:?}"
                );
            }
        }
    }
}

#[test]
fn enforce_fails_closed_when_rm_rc_unset_as_if_step_skipped() {
    let enforce = step_script("Enforce thresholds");
    for fov in ["true", "false"] {
        for cote in ["true", "false"] {
            let env = ActionEnv::new();
            // Simulate skipped/failed `run-metrics`: Enforce runs (`always()`) but RM_RC is absent.
            let out = env.run_bash_step(
                &enforce,
                &[
                    ("FAIL_ON_VIOLATION", fov),
                    ("CONTINUE_ON_TOOL_ERROR", cote),
                    ("RM_RC", ""),
                ],
            );
            assert_ne!(out.status.code(), Some(0), "empty RM_RC must never exit 0");

            // Unset RM_RC entirely inside the shell before running the real script.
            let out_unset = env.run_bash_step(
                &format!("unset RM_RC\n{enforce}"),
                &[
                    ("RM_RC", "placeholder"),
                    ("FAIL_ON_VIOLATION", fov),
                    ("CONTINUE_ON_TOOL_ERROR", cote),
                ],
            );
            assert_eq!(
                out_unset.status.code(),
                Some(1),
                "unset RM_RC must fail closed (fov={fov} cote={cote})"
            );
        }
    }
}

fn all_step_scripts() -> Vec<(String, String)> {
    let text = include_str!("../action.yml");
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        if let Some(name) = line.strip_prefix("    - name: ") {
            if let Some(run_off) = (idx + 1..lines.len())
                .take_while(|&i| !lines[i].starts_with("    - name:"))
                .find(|&i| lines[i] == "      run: |")
            {
                let mut body = String::new();
                for l in &lines[run_off + 1..] {
                    if let Some(rest) = l.strip_prefix("        ") {
                        body.push_str(rest);
                        body.push('\n');
                    } else if l.trim().is_empty() {
                        body.push('\n');
                    } else {
                        break;
                    }
                }
                out.push((name.to_string(), body));
            }
        }
    }
    out
}

fn step_block(name: &str) -> String {
    let text = include_str!("../action.yml");
    let header = format!("    - name: {name}");
    let start = text.find(&header).expect("step present");
    let rest = &text[start + header.len()..];
    let end = rest.find("\n    - name:").unwrap_or(rest.len());
    rest[..end].to_string()
}

#[test]
fn all_action_run_blocks_pass_bash_n_and_have_no_inline_expressions() {
    let scripts = all_step_scripts();
    assert!(
        scripts.len() >= 5,
        "expected at least 6 run steps: {scripts:?}"
    );
    for (name, script) in &scripts {
        assert!(
            !script.contains("${{"),
            "step {name} embeds ${{...}} in run script; pass via env:"
        );
        let out = Command::new("bash")
            .args(["-n", "-c", script])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "bash -n failed for {name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let install_script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scripts/ci/install-action-binary.sh"
    );
    let out = Command::new("bash")
        .args(["-n", install_script])
        .output()
        .unwrap();
    assert!(out.status.success(), "install script bash -n failed");
}

#[test]
fn action_step_conditions_and_pins_hardened() {
    let text = include_str!("../action.yml");
    assert!(
        text.contains("actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2")
    );
    assert!(
        text.contains("github/codeql-action/upload-sarif@ce28f5bb42b7a9f2c824e633a3f6ee835bab6858")
    );
    for line in text.lines() {
        if let Some(rest) = line
            .trim()
            .strip_prefix("- uses:")
            .or_else(|| line.trim().strip_prefix("uses:"))
        {
            let token = rest.split_whitespace().next().unwrap_or("");
            if let Some((_, sha)) = token.split_once('@') {
                assert_eq!(sha.len(), 40, "uses pin must be full 40-hex SHA: {line}");
                assert!(sha.chars().all(|c| c.is_ascii_hexdigit()));
            }
        }
    }
    let upload_if = step_block("Upload SARIF to Code Scanning");
    assert!(upload_if.contains("inputs.upload-sarif == 'true'"));
    assert!(upload_if.contains("steps.generate-sarif.outputs.sarif-present == 'true'"));
    assert!(upload_if.contains(
        "!(github.event_name == 'pull_request' && github.event.pull_request.head.repo.fork)"
    ));
    let fork_notice = step_block("Notice fork SARIF upload skipped");
    assert!(fork_notice.contains(
        "if: ${{ inputs.upload-sarif == 'true' && github.event_name == 'pull_request' && github.event.pull_request.head.repo.fork }}"
    ));
    let artifact = step_block("Upload report artifact");
    assert!(artifact.contains(
        "if: ${{ inputs.upload-report-artifact == 'true' && (success() || failure()) }}"
    ));
    assert!(artifact.contains("if-no-files-found: warn"));
}

fn write_timeout_stub(env: &ActionEnv) -> std::path::PathBuf {
    let dir = env.root.join("timeout-bin");
    std::fs::create_dir_all(&dir).unwrap();
    let stub = dir.join("timeout");
    std::fs::write(
        &stub,
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$TIMEOUT_LOG"
if [ "${STUB_TIMEOUT_MODE:-delegate}" = "exit124" ]; then
  exit 124
fi
shift
exec "$@"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

#[test]
fn run_metrics_timeout_and_invalid_timeout_seconds_fail_closed() {
    let run_metrics = step_script("Run rustmetrics and write Job Summary");
    let enforce = step_script("Enforce thresholds");

    let env = ActionEnv::new();
    let tdir = write_timeout_stub(&env);
    let path = format!("{}:/usr/bin:/bin", tdir.display());
    let tlog = env.root.join("timeout.log");
    let out = env.run_bash_step(
        &run_metrics,
        &[
            ("STUB_RC", "0"),
            ("STUB_WRITE_FILE", "true"),
            ("RM_TIMEOUT_SECONDS", "37"),
            ("PATH", &path),
            ("TIMEOUT_LOG", tlog.to_str().unwrap()),
            ("STUB_TIMEOUT_MODE", "exit124"),
        ],
    );
    assert!(
        out.status.success(),
        "run-metrics must exit 0: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let gh = std::fs::read_to_string(&env.github_output).unwrap();
    assert!(
        gh.lines().any(|l| l == "exit-code=4"),
        "124 must map to 4: {gh}"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("timed out after 37s"));
    let tl = std::fs::read_to_string(&tlog).unwrap();
    assert!(tl.starts_with("37 "), "timeout must receive seconds: {tl}");
    let en = env.run_bash_step(
        &enforce,
        &[
            ("RM_RC", "4"),
            ("FAIL_ON_VIOLATION", "false"),
            ("CONTINUE_ON_TOOL_ERROR", "false"),
        ],
    );
    assert!(!en.status.success(), "timeout exit 4 must fail Enforce");

    for bad in ["0", "-1", "abc", "60;id", "060"] {
        let env = ActionEnv::new();
        let tdir = write_timeout_stub(&env);
        let path = format!("{}:/usr/bin:/bin", tdir.display());
        let alog = env.root.join("args.log");
        let out = env.run_bash_step(
            &run_metrics,
            &[
                ("STUB_RC", "0"),
                ("STUB_WRITE_FILE", "true"),
                ("RM_TIMEOUT_SECONDS", bad),
                ("PATH", &path),
                ("STUB_ARGS_LOG", alog.to_str().unwrap()),
            ],
        );
        assert!(out.status.success());
        let gh = std::fs::read_to_string(&env.github_output).unwrap();
        assert!(
            gh.lines().any(|l| l == "exit-code=2"),
            "invalid {bad} -> 2: {gh}"
        );
        assert!(String::from_utf8_lossy(&out.stderr).contains("::error::"));
        assert!(
            !alog.exists(),
            "binary must not run on invalid timeout {bad}"
        );
    }
}

#[test]
fn run_metrics_extra_args_annotate_and_report_artifacts() {
    let run_metrics = step_script("Run rustmetrics and write Job Summary");
    let env = ActionEnv::new();
    let tdir = write_timeout_stub(&env);
    let path = format!("{}:/usr/bin:/bin", tdir.display());
    let alog = env.root.join("args.log");
    let marker = env.root.join("pwned-marker");
    let inject = format!("$(touch {}) ; touch {}", marker.display(), marker.display());
    let out = env.run_bash_step(
        &run_metrics,
        &[
            ("STUB_RC", "1"),
            ("STUB_WRITE_FILE", "true"),
            ("RM_EXTRA_ARGS", &inject),
            ("RM_ANNOTATE", "true"),
            ("RM_UPLOAD_REPORT_ARTIFACT", "true"),
            ("PATH", &path),
            ("STUB_ARGS_LOG", alog.to_str().unwrap()),
        ],
    );
    assert!(out.status.success());
    assert!(!marker.exists(), "extra-args must never be shell-evaluated");
    let gh = std::fs::read_to_string(&env.github_output).unwrap();
    assert!(gh.lines().any(|l| l == "exit-code=1"));
    assert!(env.runner_temp.join("rustmetrics-report.json").exists());
    assert!(env.runner_temp.join("rustmetrics-report.html").exists());
    let lines: Vec<String> = std::fs::read_to_string(&alog)
        .unwrap()
        .lines()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        lines.len(),
        3,
        "markdown + json + html side runs expected: {lines:?}"
    );
    assert!(
        lines[0].contains("$(touch"),
        "literal token expected: {}",
        lines[0]
    );
    assert!(lines[0].contains("--annotate"));

    let env2 = ActionEnv::new();
    let alog2 = env2.root.join("args2.log");
    let out2 = env2.run_bash_step(
        &run_metrics,
        &[
            ("STUB_RC", "0"),
            ("STUB_WRITE_FILE", "true"),
            (
                "RM_EXTRA_ARGS",
                "--no-coverage  --verify-gates-against origin/main",
            ),
            ("RM_ANNOTATE", "false"),
            ("STUB_ARGS_LOG", alog2.to_str().unwrap()),
        ],
    );
    assert!(out2.status.success());
    let args2 = std::fs::read_to_string(&alog2).unwrap();
    assert!(
        args2.contains("--no-coverage --verify-gates-against origin/main"),
        "{args2}"
    );
    assert!(!args2.contains("--annotate"), "{args2}");
}

#[test]
fn generate_sarif_presence_outputs_and_fork_notice() {
    let sarif_script = step_script("Generate SARIF");
    assert!(
        !sarif_script.contains("test -s"),
        "Generate SARIF must not fail on missing file"
    );
    let env = ActionEnv::new();
    let sarif_rel = env.runner_temp.join("out.sarif");
    let out = env.run_bash_step(
        &sarif_script,
        &[
            ("STUB_RC", "1"),
            ("STUB_WRITE_FILE", "false"),
            ("RM_SARIF", sarif_rel.to_str().unwrap()),
        ],
    );
    assert!(out.status.success());
    let gh = std::fs::read_to_string(&env.github_output).unwrap();
    assert!(gh.lines().any(|l| l == "sarif-present=false"), "{gh}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("::notice::SARIF output missing or empty")
    );

    let env2 = ActionEnv::new();
    let sarif_path = env2.runner_temp.join("out.sarif");
    let out2 = env2.run_bash_step(
        &sarif_script,
        &[
            ("STUB_RC", "1"),
            ("STUB_WRITE_FILE", "false"),
            ("STUB_WRITE_SARIF", "true"),
            ("RM_SARIF", sarif_path.to_str().unwrap()),
        ],
    );
    assert!(out2.status.success());
    assert!(std::fs::metadata(&sarif_path).unwrap().len() > 0);
    let gh2 = std::fs::read_to_string(&env2.github_output).unwrap();
    assert!(gh2.lines().any(|l| l == "sarif-present=true"), "{gh2}");

    let notice = step_script("Notice fork SARIF upload skipped");
    let env3 = ActionEnv::new();
    let out3 = env3.run_bash_step(&notice, &[]);
    assert!(out3.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out3.stdout).trim(),
        "::notice::Skipping SARIF upload to Code Scanning on fork PR due to token permissions"
    );
}

#[test]
fn annotate_probe_skips_unsupported_flag_and_enforce_passes() {
    let run_metrics = step_script("Run rustmetrics and write Job Summary");
    let enforce = step_script("Enforce thresholds");
    let env = ActionEnv::new();
    let alog = env.root.join("args.log");
    let out = env.run_bash_step(
        &run_metrics,
        &[
            ("STUB_RC", "0"),
            ("STUB_WRITE_FILE", "true"),
            ("STUB_NO_ANNOTATE_HELP", "true"),
            ("RM_ANNOTATE", "true"),
            ("STUB_ARGS_LOG", alog.to_str().unwrap()),
        ],
    );
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("::notice::installed rustmetrics binary does not support --annotate (older release); skipping inline annotations"),
        "{stderr}"
    );
    assert!(out.stdout.is_empty(), "run-metrics must keep stdout clean");
    let gh = std::fs::read_to_string(&env.github_output).unwrap();
    let parsed = gh
        .lines()
        .find_map(|l| l.strip_prefix("exit-code="))
        .expect("exit-code written");
    assert_ne!(parsed, "2");
    assert_eq!(parsed, "0", "{gh}");
    let logged = std::fs::read_to_string(&alog).unwrap();
    assert!(
        !logged.contains("--annotate"),
        "--annotate must not be passed: {logged}"
    );

    for fov in ["true", "false"] {
        let en = env.run_bash_step(
            &enforce,
            &[
                ("RM_RC", parsed),
                ("FAIL_ON_VIOLATION", fov),
                ("CONTINUE_ON_TOOL_ERROR", "false"),
            ],
        );
        assert!(en.status.success(), "Enforce must pass for rc=0 fov={fov}");
    }
}

#[test]
fn annotate_probe_passes_flag_when_supported_by_help() {
    let run_metrics = step_script("Run rustmetrics and write Job Summary");
    let env = ActionEnv::new();
    let alog = env.root.join("args.log");
    let out = env.run_bash_step(
        &run_metrics,
        &[
            ("STUB_RC", "0"),
            ("STUB_WRITE_FILE", "true"),
            ("RM_ANNOTATE", "true"),
            ("STUB_ARGS_LOG", alog.to_str().unwrap()),
        ],
    );
    assert!(out.status.success());
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains("skipping inline annotations"),
        "supported binary must not emit skip notice"
    );
    let logged = std::fs::read_to_string(&alog).unwrap();
    assert!(
        logged.contains("--annotate"),
        "--annotate must be passed: {logged}"
    );
}

#[test]
fn annotate_false_never_passes_flag_even_when_supported() {
    let run_metrics = step_script("Run rustmetrics and write Job Summary");
    let env = ActionEnv::new();
    let alog = env.root.join("args.log");
    let out = env.run_bash_step(
        &run_metrics,
        &[
            ("STUB_RC", "0"),
            ("STUB_WRITE_FILE", "true"),
            ("RM_ANNOTATE", "false"),
            ("STUB_ARGS_LOG", alog.to_str().unwrap()),
        ],
    );
    assert!(out.status.success());
    let logged = std::fs::read_to_string(&alog).unwrap();
    assert!(
        !logged.contains("--annotate"),
        "--annotate must not be passed: {logged}"
    );
}
