use rustmetrics::diff::{
    collect, compute_from_texts, format_git_diff_error, parse_added_lines, parse_lcov,
    resolve_base_ref,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn parse_added_lines_handles_multiple_files_and_hunks() {
    let diff = "\
diff --git a/src/a.rs b/src/a.rs
index 111..222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,0 +10,3 @@
+let a = 1;
+let b = 2;
 fn ctx() {}
@@ -20,2 +23,1 @@
-old_removed();
+let c = 3;
diff --git a/src/gone.rs b/src/gone.rs
deleted file mode 100644
--- a/src/gone.rs
+++ /dev/null
@@ -1,2 +0,0 @@
-fn x() {}
-fn y() {}
";
    let added = parse_added_lines(diff);
    assert_eq!(added.len(), 1);
    let expected: BTreeSet<u64> = [10, 11, 23].into_iter().collect();
    assert_eq!(added.get(Path::new("src/a.rs")), Some(&expected));
}

#[test]
fn parse_lcov_reads_da_records_and_stops_at_end_of_record() {
    let lcov = "TN:\nSF:/repo/src/a.rs\nDA:10,1\nDA:11,0\nend_of_record\nSF:/other/b.rs\nDA:3,5\nend_of_record\n";
    let map = parse_lcov(lcov);
    assert_eq!(map.len(), 2);
    assert_eq!(map[&PathBuf::from("/repo/src/a.rs")][&10], 1);
    assert_eq!(map[&PathBuf::from("/repo/src/a.rs")][&11], 0);
    assert_eq!(map[&PathBuf::from("/other/b.rs")][&3], 5);
}

#[test]
fn compute_from_texts_counts_only_instrumented_changed_lines() {
    let diff = "\
--- /dev/null
+++ b/src/new.rs
@@ -0,0 +1,5 @@
+// comment line (not instrumented)
+fn run() -> u32 {
+    1
+}
+// trailing comment
diff --git a/README.md b/README.md
--- a/README.md
+++ b/README.md
@@ -0,0 +1,2 @@
+docs line 1
+docs line 2
";
    let lcov = "TN:\nSF:/work/dir/src/new.rs\nDA:2,1\nDA:3,1\nDA:4,0\nend_of_record\n";
    let dc = compute_from_texts("origin/main", diff, lcov);
    assert_eq!(dc.base_ref, "origin/main");
    assert_eq!(dc.lines_changed, 3);
    assert_eq!(dc.lines_covered, 2);
    assert!((dc.line_rate - 2.0 / 3.0).abs() < 1e-9);
}

#[test]
fn compute_from_texts_empty_diff_is_full_rate() {
    let dc = compute_from_texts("main", "", "");
    assert_eq!(dc.lines_changed, 0);
    assert_eq!(dc.lines_covered, 0);
    assert!((dc.line_rate - 1.0).abs() < f64::EPSILON);
}

#[test]
fn resolve_base_ref_honors_explicit_override_and_falls_back_to_main() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(path)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .unwrap()
    };
    assert!(git(&["init", "-q", "-b", "main"]).status.success());
    std::fs::write(path.join("a.txt"), "hi").unwrap();
    assert!(git(&["add", "a.txt"]).status.success());
    assert!(git(&["commit", "-q", "-m", "init"]).status.success());

    assert_eq!(
        resolve_base_ref(path, Some("origin/develop")),
        "origin/develop"
    );
    assert_eq!(resolve_base_ref(path, None), "main");
}

#[test]
fn git_diff_error_hint_triggers_on_bad_or_unknown_revision() {
    let bad = format_git_diff_error("origin/main", "fatal: bad revision 'origin/main'", true);
    assert!(bad.contains("ref 'origin/main' not found"), "{bad}");
    assert!(
        bad.contains("git fetch --depth=100 'origin' 'main'"),
        "{bad}"
    );
    assert!(bad.contains("git fetch --unshallow"), "{bad}");
    assert!(bad.contains("fetch-depth: 0"), "{bad}");
    assert!(
        bad.contains("+refs/heads/main:refs/remotes/origin/main"),
        "{bad}"
    );

    let unknown = format_git_diff_error(
        "origin/main",
        "fatal: ambiguous argument 'origin/main': unknown revision or path not in the working tree.",
        true,
    );
    assert!(unknown.contains("git fetch"), "{unknown}");
}

#[test]
fn git_diff_error_hint_handles_missing_sha_and_ignores_unrelated_errors() {
    for sha in ["fd49daa7f25719a3ebb79b676cd4b392fca1c00d", "a1b2c3d"] {
        let msg = format_git_diff_error(sha, &format!("fatal: bad object {sha}"), true);
        assert!(msg.contains("git fetch --unshallow"), "{msg}");
        assert!(!msg.contains("refs/heads/"), "{msg}");
    }

    // Both ref_missing AND a specific missing-revision stderr phrase are required.
    let ref_not_missing = format_git_diff_error("main", "fatal: bad revision 'main'", false);
    assert_eq!(
        ref_not_missing,
        "git diff against 'main' failed: fatal: bad revision 'main'"
    );
    let generic_not_found = format_git_diff_error("main", "git: 'diff' is not found", true);
    assert!(
        !generic_not_found.contains("git fetch"),
        "{generic_not_found}"
    );
    let ownership = format_git_diff_error("main", "fatal: detected dubious ownership", true);
    assert!(!ownership.contains("git fetch"), "{ownership}");
    let unrelated = format_git_diff_error("main", "fatal: unable to read tree", false);
    assert_eq!(
        unrelated,
        "git diff against 'main' failed: fatal: unable to read tree"
    );
}

#[test]
fn git_diff_error_hint_ref_names_remotes_tags_and_quoting() {
    for input in [
        "feature/foo",
        "origin/feature/foo",
        "refs/heads/feature/foo",
        "refs/remotes/origin/feature/foo",
    ] {
        let msg = format_git_diff_error(input, "fatal: bad revision", true);
        assert!(
            msg.contains("+refs/heads/feature/foo:refs/remotes/origin/feature/foo"),
            "{msg}"
        );
        assert!(!msg.contains("refs/heads/refs/"), "{msg}");
        assert!(!msg.contains("origin/refs/"), "{msg}");
    }

    for tag in ["v0.2.1", "refs/tags/v0.2.1"] {
        let msg = format_git_diff_error(tag, "fatal: bad revision", true);
        assert!(msg.contains("git fetch --unshallow"), "{msg}");
        assert!(!msg.contains("refs/heads/"), "{msg}");
    }

    let upstream = format_git_diff_error("upstream/main", "fatal: bad revision", true);
    assert!(
        upstream.contains("git fetch --depth=100 'upstream' 'main'"),
        "{upstream}"
    );
    assert!(!upstream.contains("refs/heads/"), "{upstream}");
    assert!(!upstream.contains("origin/upstream"), "{upstream}");

    let upstream_full =
        format_git_diff_error("refs/remotes/upstream/team/main", "fatal: bad object", true);
    assert!(
        upstream_full.contains("'upstream' 'team/main'"),
        "{upstream_full}"
    );
    assert!(!upstream_full.contains("refs/heads/"), "{upstream_full}");
    let upstream_short =
        format_git_diff_error("refs/remotes/upstream/main", "fatal: bad revision", true);
    assert!(
        upstream_short.contains("'upstream' 'main'"),
        "{upstream_short}"
    );

    let evil = "origin/main; touch /tmp/pwn";
    let quoted = format_git_diff_error(evil, "fatal: bad revision", true);
    assert!(quoted.contains("'main; touch /tmp/pwn'"), "{quoted}");
    assert!(!quoted.contains(" origin main; touch"), "{quoted}");
}

fn run_git(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(dir);
    rustmetrics::providers::sanitize_nested_coverage_env(&mut cmd);
    let out = cmd.output().expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

#[test]
fn diff_collect_real_shallow_clone_emits_hint_and_fetch_remediates() {
    let tmp = tempfile::tempdir().unwrap();
    let origin = tmp.path().join("origin");
    std::fs::create_dir_all(&origin).unwrap();
    run_git(&origin, &["init", "-q", "-b", "main"]);
    run_git(&origin, &["config", "user.name", "test"]);
    run_git(&origin, &["config", "user.email", "test@example.com"]);
    std::fs::write(origin.join("lib.rs"), "pub fn a() -> u32 { 1 }\n").unwrap();
    run_git(&origin, &["add", "lib.rs"]);
    run_git(&origin, &["commit", "-qm", "c1"]);
    std::fs::write(origin.join("lib.rs"), "pub fn a() -> u32 { 2 }\n").unwrap();
    run_git(&origin, &["commit", "-qam", "c2"]);
    run_git(&origin, &["branch", "feature"]);

    let shallow = tmp.path().join("shallow");
    let url = format!("file://{}", origin.display());
    run_git(
        tmp.path(),
        &[
            "clone",
            "-q",
            "--depth=1",
            "-b",
            "feature",
            &url,
            shallow.to_str().unwrap(),
        ],
    );

    // Sanity check: real git stderr for a missing ref is `fatal: bad revision 'origin/main'`.
    let raw = Command::new("git")
        .args(["diff", "--unified=0", "origin/main"])
        .current_dir(&shallow)
        .output()
        .unwrap();
    assert!(!raw.status.success());
    let raw_stderr = String::from_utf8_lossy(&raw.stderr);
    assert!(
        raw_stderr.contains("bad revision") || raw_stderr.contains("unknown revision"),
        "unexpected git stderr: {raw_stderr}"
    );

    let err = collect(&shallow, "origin/main", "true")
        .unwrap_err()
        .to_string();
    assert!(err.contains("ref 'origin/main' not found"), "{err}");
    assert!(err.contains("git fetch"), "{err}");

    // Remediation with explicit refspec creates origin/<branch> even on single-branch clones.
    run_git(
        &shallow,
        &[
            "fetch",
            "--depth=50",
            "origin",
            "+refs/heads/main:refs/remotes/origin/main",
        ],
    );
    let dc = collect(&shallow, "origin/main", "true").expect("collect after fetch");
    assert_eq!(dc.base_ref, "origin/main");
}
