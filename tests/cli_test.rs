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

#[test]
fn test_config_diagnostic_flags_and_strict_config_option() {
    let defaults = Args::parse_from(["rustmetrics"]);
    assert_eq!(defaults.strict_config, None);
    assert!(!defaults.check_config);
    assert!(!defaults.print_effective_config);
    assert!(!defaults.config_schema);

    let flags = Args::parse_from(["rustmetrics", "--check-config", "--strict-config=false"]);
    assert!(flags.check_config);
    assert_eq!(flags.strict_config, Some(false));

    let bare_strict = Args::parse_from(["rustmetrics", "--strict-config"]);
    assert_eq!(bare_strict.strict_config, Some(true));
}

#[test]
fn test_exit_code_mode_flag_parsing() {
    use rustmetrics::config::ExitCodeMode;
    let defaults = Args::parse_from(["rustmetrics"]);
    assert_eq!(defaults.exit_code_mode, None);

    let standard = Args::parse_from(["rustmetrics", "--exit-code-mode", "standard"]);
    assert_eq!(standard.exit_code_mode, Some(ExitCodeMode::Standard));

    let legacy = Args::parse_from(["rustmetrics", "--exit-code-mode", "legacy"]);
    assert_eq!(legacy.exit_code_mode, Some(ExitCodeMode::Legacy));
}
