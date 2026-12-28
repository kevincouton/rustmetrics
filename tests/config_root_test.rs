use rustmetrics::config::Config;

#[test]
fn load_for_root_prefers_crate_root_over_cwd() {
    let crate_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        crate_dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmin_line_coverage = 0.42\n",
    )
    .unwrap();

    let cfg = Config::load_for_root(None, crate_dir.path()).unwrap();
    assert_eq!(cfg.thresholds.min_line_coverage, Some(0.42));
    // Partial [thresholds] tables keep other defaults.
    assert_eq!(cfg.thresholds.max_function_lines, Some(100));
    assert_eq!(cfg.thresholds.min_branch_coverage, None);
    assert_eq!(cfg.thresholds.min_function_coverage, None);
    assert_eq!(cfg.thresholds.max_function_statements, None);
}

#[test]
fn load_for_root_dot_config_wins_over_toml_in_same_root() {
    let crate_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        crate_dir.path().join(".rustmetrics.toml"),
        "[thresholds]\nmax_function_lines = 33\n",
    )
    .unwrap();
    std::fs::write(
        crate_dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmax_function_lines = 99\n",
    )
    .unwrap();

    let cfg = Config::load_for_root(None, crate_dir.path()).unwrap();
    assert_eq!(cfg.thresholds.max_function_lines, Some(33));
}

#[test]
fn explicit_config_path_wins_over_crate_root() {
    let crate_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        crate_dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmax_function_lines = 33\n",
    )
    .unwrap();
    let explicit = crate_dir.path().join("custom.toml");
    std::fs::write(&explicit, "[thresholds]\nmax_function_lines = 77\n").unwrap();

    let cfg = Config::load_for_root(Some(&explicit), crate_dir.path()).unwrap();
    assert_eq!(cfg.thresholds.max_function_lines, Some(77));
}

#[test]
fn new_optional_thresholds_parse_from_toml() {
    let crate_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        crate_dir.path().join("rustmetrics.toml"),
        "[thresholds]\nmin_branch_coverage = 0.7\nmin_function_coverage = 0.9\nmax_function_statements = 45\n",
    )
    .unwrap();

    let cfg = Config::load_for_root(None, crate_dir.path()).unwrap();
    assert_eq!(cfg.thresholds.min_branch_coverage, Some(0.7));
    assert_eq!(cfg.thresholds.min_function_coverage, Some(0.9));
    assert_eq!(cfg.thresholds.max_function_statements, Some(45));
}
