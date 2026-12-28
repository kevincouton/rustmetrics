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
out=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--output" ]; then
    shift
    out="$1"
  fi
  shift
done
if [ "$STUB_WRITE_FILE" = "true" ] && [ -n "$out" ]; then
  printf '## stub summary\n' > "$out"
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
