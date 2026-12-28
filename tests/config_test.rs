use rustmetrics::config::Config;

#[test]
fn test_load_default_config() {
    let cfg = Config::load(None).unwrap();
    assert!(cfg.providers.coverage.enabled);
    assert!(cfg.providers.dead_code.enabled);
    assert!(cfg.providers.function_size.enabled);
    assert_eq!(cfg.thresholds.min_line_coverage, Some(0.80));
    assert_eq!(cfg.thresholds.max_function_lines, Some(100));
}

#[test]
fn test_load_config_from_path() {
    let toml = r#"
[providers]
coverage = { enabled = false }

[thresholds]
max_function_lines = 50
"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rustmetrics.toml");
    std::fs::write(&path, toml).unwrap();

    let cfg = Config::load(Some(&path)).unwrap();
    assert!(!cfg.providers.coverage.enabled);
    assert_eq!(cfg.thresholds.max_function_lines, Some(50));
}

#[test]
fn test_default_config_values() {
    let cfg = Config::default();
    assert!(cfg.providers.coverage.enabled);
    assert_eq!(cfg.providers.coverage.command, "cargo-llvm-cov");
    assert!(cfg.providers.dead_code.enabled);
    assert_eq!(cfg.providers.dead_code.rustflags, "-W dead_code");
    assert!(cfg.providers.function_size.enabled);
    assert_eq!(cfg.thresholds.min_line_coverage, Some(0.80));
    assert_eq!(cfg.thresholds.max_function_lines, Some(100));
    assert_eq!(cfg.thresholds.max_dead_code_items, Some(0));
}

#[test]
fn test_partial_provider_table_preserves_string_defaults() {
    let toml = r#"
[providers.coverage]
enabled = true

[providers.dead_code]
enabled = true
"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rustmetrics.toml");
    std::fs::write(&path, toml).unwrap();

    let cfg = Config::load(Some(&path)).unwrap();
    assert!(cfg.providers.coverage.enabled);
    assert_eq!(cfg.providers.coverage.command, "cargo-llvm-cov");
    assert!(cfg.providers.dead_code.enabled);
    assert_eq!(cfg.providers.dead_code.rustflags, "-W dead_code");
}

#[test]
fn test_load_diff_and_unused_deps_config() {
    let toml = r#"
diff_base = "origin/main"

[providers.unused_deps]
enabled = true
command = "cargo-machete"

[thresholds]
min_diff_coverage = 0.75
max_unused_deps = 0
"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rustmetrics.toml");
    std::fs::write(&path, toml).unwrap();

    let cfg = Config::load(Some(&path)).unwrap();
    assert_eq!(cfg.diff_base.as_deref(), Some("origin/main"));
    assert!(cfg.providers.unused_deps.enabled);
    assert_eq!(cfg.providers.unused_deps.command, "cargo-machete");
    assert_eq!(cfg.thresholds.min_diff_coverage, Some(0.75));
    assert_eq!(cfg.thresholds.max_unused_deps, Some(0));
}
