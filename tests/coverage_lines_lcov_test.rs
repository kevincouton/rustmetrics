//! Real llvm-cov cross-check: `uncovered_lines` must equal LCOV `DA:line,0` lines
//! from the SAME single test-execution pass (verified via an execution counter).

use assert_cmd::Command;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

fn fixture_src() -> &'static str {
    r#"pub fn never_called_helper() -> u32 {
    let a = 41;
    a + 1
}

pub fn apply_closure(x: u32) -> u32 {
    let f = |v: u32| {
        let doubled = v * 2;
        doubled + 1
    };
    f(x)
}

pub fn describe(x: u32) -> String {
    if x > 10
        && x < 100
    {
        format!(
            "mid {}",
            x
        )
    } else {
        String::new()
    }
}

pub fn classify(x: u32) -> &'static str {
    match x {
        0 => "zero",
        1..=9 => "small",
        _ => "large",
    }
}

macro_rules! wrap_sum {
    ($a:expr, $b:expr) => {{
        let sum = $a + $b;
        sum
    }};
}

pub fn macro_user(x: u32) -> u32 {
    wrap_sum!(
        x,
        3
    )
}

pub fn never_called_multi(a: u32) -> u32 {
    let step1 = a.wrapping_mul(3);
    let step2 = step1 ^ 0x55;
    let step3 = step2.wrapping_add(17);
    step3
}

pub fn uses_fallback(x: u32) -> u32 {
    let v = Some(x).unwrap_or_else(|| { never_called_helper() });
    v + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::Path;

    #[test]
    fn exercise_live_paths_and_record_execution() {
        let marker = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/rm_exec_marker.log");
        std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&marker)
            .unwrap();
        writeln!(f, "executed").unwrap();

        assert_eq!(apply_closure(3), 7);
        assert_eq!(describe(20), "mid 20");
        assert_eq!(classify(0), "zero");
        assert_eq!(classify(4), "small");
        assert_eq!(macro_user(4), 7);
        assert_eq!(uses_fallback(5), 6);
    }
}
"#
}

fn write_fixture(dir: &Path) -> PathBuf {
    let crate_dir = dir.join("cov_fixture");
    std::fs::create_dir_all(crate_dir.join("src")).unwrap();
    std::fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = \"cov-lines-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n",
    )
    .unwrap();
    std::fs::write(crate_dir.join("src/lib.rs"), fixture_src()).unwrap();
    std::fs::write(
        crate_dir.join("gate.toml"),
        "[providers.coverage]\nenabled = true\nbranch = false\n\n[thresholds]\nmin_line_coverage = 0.0\n",
    )
    .unwrap();
    crate_dir
}

fn marker_count(crate_dir: &Path) -> usize {
    let p = crate_dir.join("target/rm_exec_marker.log");
    std::fs::read_to_string(p)
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

/// Parses `cargo llvm-cov report --lcov` records into `SF path -> {line: count}`.
fn parse_lcov(text: &str) -> BTreeMap<String, BTreeMap<u64, u64>> {
    let mut out: BTreeMap<String, BTreeMap<u64, u64>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        if let Some(sf) = line.strip_prefix("SF:") {
            current = Some(sf.trim().replace('\\', "/"));
        } else if let Some(da) = line.strip_prefix("DA:") {
            if let Some(path) = &current {
                let mut parts = da.split(',');
                let lineno: u64 = parts.next().and_then(|s| s.trim().parse().ok()).unwrap();
                let count: u64 = parts
                    .next()
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .unwrap_or(0.0) as u64;
                out.entry(path.clone()).or_default().insert(lineno, count);
            }
        } else if line.trim() == "end_of_record" {
            current = None;
        }
    }
    out
}

#[test]
fn uncovered_lines_match_lcov_da_zero_from_single_test_pass() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = write_fixture(dir.path());
    let cfg = crate_dir.join("gate.toml");

    let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
    cmd.arg(&crate_dir)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--no-dead-code",
            "--no-function-size",
            "--format",
            "json",
            "--uncovered-lines",
        ])
        .current_dir(dir.path());
    for key in [
        "RUSTC_WRAPPER",
        "CARGO_LLVM_COV",
        "LLVM_PROFILE_FILE",
        "CARGO_TARGET_DIR",
    ] {
        cmd.env_remove(key);
    }
    let out = cmd.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "rustmetrics failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let count_after_rustmetrics = marker_count(&crate_dir);
    assert!(
        count_after_rustmetrics >= 1,
        "test must have executed and appended marker at least once"
    );

    // Export LCOV from existing profdata — must NOT execute tests again.
    let lcov_path = dir.path().join("cov.lcov");
    let mut lcov_cmd = StdCommand::new("cargo");
    lcov_cmd
        .args(["llvm-cov", "report", "--lcov", "--output-path"])
        .arg(&lcov_path)
        .current_dir(&crate_dir);
    for key in [
        "RUSTC_WRAPPER",
        "CARGO_LLVM_COV",
        "LLVM_PROFILE_FILE",
        "CARGO_TARGET_DIR",
    ] {
        lcov_cmd.env_remove(key);
    }
    let lcov_out = lcov_cmd.output().unwrap();
    assert!(
        lcov_out.status.success(),
        "cargo llvm-cov report --lcov failed: {}",
        String::from_utf8_lossy(&lcov_out.stderr)
    );
    assert_eq!(
        marker_count(&crate_dir),
        count_after_rustmetrics,
        "cargo llvm-cov report must reuse profdata without re-running tests"
    );

    let val: Value = serde_json::from_slice(&out.stdout).unwrap();
    let files = val["file_coverage"].as_array().unwrap();
    assert!(!files.is_empty());

    let lcov_text = std::fs::read_to_string(&lcov_path).unwrap();
    let lcov = parse_lcov(&lcov_text);
    assert!(!lcov.is_empty(), "LCOV must have SF records");

    let mut checked_lib = false;
    for f in files {
        let rel = f["file"].as_str().unwrap().replace('\\', "/");
        let unc: BTreeSet<u64> = f["uncovered_lines"]
            .as_array()
            .map(|arr| arr.iter().map(|v| v.as_u64().unwrap()).collect())
            .unwrap_or_default();
        // Locate matching SF record (absolute canonical or relative path).
        let entry = lcov
            .iter()
            .find(|(sf, _)| {
                let sf_path = Path::new(sf);
                sf.as_str() == rel
                    || sf.ends_with(&format!("/{rel}"))
                    || sf_path == crate_dir.join(&rel)
                    || sf_path.canonicalize().ok().as_ref()
                        == crate_dir.join(&rel).canonicalize().ok().as_ref()
            })
            .map(|(_, m)| m);
        let da =
            entry.unwrap_or_else(|| panic!("no LCOV SF entry for {rel}; keys: {:?}", lcov.keys()));
        let da_zero: BTreeSet<u64> = da
            .iter()
            .filter(|(_, count)| **count == 0)
            .map(|(l, _)| *l)
            .collect();
        let da_pos: BTreeSet<u64> = da
            .iter()
            .filter(|(_, count)| **count > 0)
            .map(|(l, _)| *l)
            .collect();

        assert!(
            unc.is_disjoint(&da_pos),
            "{rel}: uncovered_lines contains lines with DA>0: {:?}",
            unc.intersection(&da_pos).collect::<Vec<_>>()
        );
        assert_eq!(
            unc, da_zero,
            "{rel}: uncovered_lines must equal LCOV DA==0 lines exactly"
        );

        if rel.ends_with("src/lib.rs") {
            checked_lib = true;
            // never_called_multi body interior lines must ALL be uncovered.
            let src_lines: Vec<&str> = fixture_src().lines().collect();
            let start_idx = src_lines
                .iter()
                .position(|l| l.contains("pub fn never_called_multi"))
                .unwrap();
            // Function body spans start_idx+2 .. start_idx+5 (1-indexed start_idx+3..start_idx+6).
            for lineno in (start_idx + 3) as u64..=(start_idx + 5) as u64 {
                assert!(
                    unc.contains(&lineno),
                    "multi-line uncovered region interior line {lineno} missing from {unc:?}"
                );
            }
            // uses_fallback line has BOTH count>0 and a 0-count closure sub-region:
            // the line itself is executed so must NOT be listed uncovered.
            let fb_idx = src_lines
                .iter()
                .position(|l| l.contains("unwrap_or_else(|| { never_called_helper() })"))
                .unwrap() as u64
                + 1;
            assert!(
                !unc.contains(&fb_idx),
                "executed line {fb_idx} with 0-count sub-expression listed uncovered: {unc:?}"
            );
        }
    }
    assert!(
        checked_lib,
        "fixture src/lib.rs must appear in file_coverage"
    );
}

#[test]
fn bare_rerun_command_with_following_positional_crate_root() {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = dir.path().join("sub crate");
    std::fs::create_dir_all(crate_dir.join("src")).unwrap();
    std::fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = \"bare-rerun-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n",
    )
    .unwrap();
    std::fs::write(
        crate_dir.join("src/lib.rs"),
        "pub fn ok(x: u32) -> u32 { x + 1 }\n",
    )
    .unwrap();
    std::fs::write(
        crate_dir.join("gate.toml"),
        "[thresholds]\nmin_line_coverage = 0.0\nmax_function_lines = 100\n",
    )
    .unwrap();

    let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
    cmd.current_dir(dir.path())
        .arg("--format")
        .arg("agent")
        .arg("--no-coverage")
        .arg("--no-dead-code")
        .arg("--config")
        .arg(crate_dir.join("gate.toml"))
        .arg("--rerun-command")
        .arg(&crate_dir)
        .env_remove("RUSTC_WRAPPER")
        .env_remove("CARGO_LLVM_COV");
    let out = cmd.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "bare --rerun-command must not swallow crate root: stderr={} stdout={}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    // Path contains a space so shell_quote wraps it in single quotes.
    let expected = format!(
        "2. Run: rustmetrics '{}' --format agent",
        crate_dir.display()
    );
    assert!(
        stdout.contains(&expected),
        "expected {expected:?} in:\n{stdout}"
    );
}
