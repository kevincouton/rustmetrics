use clap::Parser;
use rustmetrics::cli::Args;

#[test]
fn test_parse_defaults() {
    let args = Args::parse_from(["rustmetrics"]);
    assert_eq!(args.crate_root, std::path::PathBuf::from("."));
    assert_eq!(args.format, "human");
    assert!(args.config.is_none());
    assert!(!args.no_coverage);
    assert!(!args.unused_deps);
    assert!(!args.no_unused_deps);
    assert!(args.diff_base.is_none());
}

#[test]
fn test_parse_options() {
    let args = Args::parse_from([
        "rustmetrics",
        "--format",
        "json",
        "--config",
        "myconfig.toml",
        "--no-dead-code",
        "/tmp/my-crate",
    ]);
    assert_eq!(args.format, "json");
    assert_eq!(args.config, Some(std::path::PathBuf::from("myconfig.toml")));
    assert!(args.no_dead_code);
    assert_eq!(args.crate_root, std::path::PathBuf::from("/tmp/my-crate"));
}

#[test]
fn test_crate_root_accessor() {
    let args = Args::parse_from(["rustmetrics", "/tmp/my-crate"]);
    assert_eq!(args.crate_root(), std::path::PathBuf::from("/tmp/my-crate"));
}

#[test]
fn test_parse_output_flag() {
    let args = Args::parse_from(["rustmetrics", "--output", "report.html", "--format", "html"]);
    assert_eq!(args.output, Some(std::path::PathBuf::from("report.html")));
}

#[test]
fn test_parse_unused_deps_and_diff_flags() {
    let args = Args::parse_from([
        "rustmetrics",
        "--unused-deps",
        "--diff-base",
        "origin/develop",
    ]);
    assert!(args.unused_deps);
    assert!(!args.no_unused_deps);
    assert_eq!(args.diff_base.as_deref(), Some("origin/develop"));

    let args2 = Args::parse_from(["rustmetrics", "--no-unused-deps"]);
    assert!(args2.no_unused_deps);
}
