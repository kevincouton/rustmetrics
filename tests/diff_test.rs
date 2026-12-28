use rustmetrics::diff::{compute_from_texts, parse_added_lines, parse_lcov, resolve_base_ref};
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
