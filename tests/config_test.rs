use rustmetrics::config::{config_schema_json, Config};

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

#[test]
fn strict_config_defaults_to_true_and_rejects_misspelled_threshold_key() {
    let err = Config::from_toml_str("[thresholds]\nmin_line_coverge = 0.95\n")
        .expect_err("misspelled threshold must fail");
    let msg = format!("{err:#}");
    assert!(msg.contains("min_line_coverge"), "{msg}");
    assert!(msg.contains("thresholds"), "{msg}");
    assert!(msg.contains("min_line_coverage"), "{msg}");
    assert!(msg.contains("did you mean"), "{msg}");
}

#[test]
fn strict_config_rejects_unknown_keys_in_provider_tables() {
    let err = Config::from_toml_str("[providers.coverage]\nenabeld = true\n")
        .expect_err("unknown provider key must fail");
    let msg = format!("{err:#}");
    assert!(msg.contains("enabeld"), "{msg}");
    assert!(msg.contains("providers.coverage"), "{msg}");
    assert!(msg.contains("enabled"), "{msg}");
}

#[test]
fn misplaced_diff_base_in_thresholds_and_providers_has_above_hint() {
    for table in ["thresholds", "providers"] {
        let toml = format!("[{table}]\ndiff_base = \"origin/main\"\n");
        let err = Config::from_toml_str(&toml).expect_err("misplaced diff_base must fail");
        let msg = format!("{err:#}");
        assert!(msg.contains("diff_base"), "{msg}");
        assert!(msg.contains("above"), "{msg}");
    }
}

#[test]
fn strict_config_false_allows_unknown_fields_with_config_value() {
    let toml =
        "strict_config = false\n\n[thresholds]\nmin_line_coverge = 0.95\nmin_line_coverage = 0.9\n";
    let cfg = Config::from_toml_str(toml).expect("strict_config=false allows unknown keys");
    assert!(!cfg.strict_config);
    assert_eq!(cfg.thresholds.min_line_coverage, Some(0.9));

    let strict_err = Config::from_toml_str_with_strict(toml, Some(true))
        .expect_err("explicit strict override must reject unknown keys");
    assert!(format!("{strict_err:#}").contains("min_line_coverge"));
}

#[test]
fn repo_rustmetrics_toml_and_both_provider_table_forms_parse() {
    let repo_cfg = Config::load(Some(std::path::Path::new("rustmetrics.toml")))
        .expect("repo rustmetrics.toml must parse strictly");
    assert!(repo_cfg.providers.coverage.enabled);
    assert!(repo_cfg.providers.coverage.branch);
    assert!(repo_cfg.strict_config);

    let table_form = r#"
[providers.coverage]
enabled = true
branch = false

[providers.unused_deps]
enabled = true
command = "cargo-machete"
"#;
    let cfg = Config::from_toml_str(table_form).expect("table form must parse");
    assert!(!cfg.providers.coverage.branch);
    assert!(cfg.providers.coverage.enabled);
    assert!(cfg.providers.unused_deps.enabled);
    assert!(Config::from_toml_str("coverage = { enabled = true }\n").is_err());
}

#[test]
fn branch_config_and_min_branch_coverage_validation() {
    assert!(Config::default().providers.coverage.branch);
    let cfg = Config::from_toml_str("[providers.coverage]\nenabled = true\n")
        .expect("partial inline coverage defaults");
    assert!(cfg.providers.coverage.branch);

    let err = Config::from_toml_str(
        "[providers.coverage]\nenabled = true\nbranch = false\n\n[thresholds]\nmin_branch_coverage = 0.6\n",
    )
    .expect_err("min_branch_coverage with branch=false must fail");
    let msg = format!("{err:#}");
    assert!(msg.contains("min_branch_coverage"), "{msg}");
    assert!(msg.contains("branch"), "{msg}");

    let ok_cfg = Config::from_toml_str("[providers.coverage]\nenabled = true\nbranch = false\n")
        .expect("branch=false without min_branch_coverage is valid");
    assert_eq!(ok_cfg.thresholds.min_branch_coverage, None);
}

#[test]
fn effective_config_serializes_canonical_sorted_toml_and_round_trips() {
    let toml = r#"
diff_base = "origin/main"
strict_config = true

[providers]
coverage = { enabled = true, branch = false, command = "cargo-llvm-cov" }

[thresholds]
max_function_lines = 80
min_line_coverage = 0.9
"#;
    let cfg = Config::from_toml_str(toml).unwrap();
    let canonical = cfg.to_canonical_toml().unwrap();
    let reparsed: Config = toml::from_str(&canonical).expect("canonical TOML must round-trip");
    assert_eq!(reparsed, cfg);

    let first_section: Vec<&str> = canonical
        .lines()
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.trim().is_empty())
        .collect();
    let mut sorted = first_section.clone();
    sorted.sort();
    assert_eq!(first_section, sorted, "top-level keys must be sorted");
    assert_eq!(
        toml::from_str::<toml::Value>(&canonical).unwrap(),
        toml::Value::try_from(&cfg).unwrap()
    );
}

#[test]
fn config_schema_is_valid_json_describing_config() {
    let schema = config_schema_json().expect("schema generation succeeds");
    let value: serde_json::Value = serde_json::from_str(&schema).unwrap();
    assert!(value.is_object());
    for key in [
        "min_line_coverage",
        "strict_config",
        "branch",
        "min_branch_coverage",
    ] {
        assert!(schema.contains(key), "schema missing {key}");
    }
}

fn fenced_toml_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in markdown.lines() {
        if line.trim() == "```toml" {
            current = Some(Vec::new());
        } else if line.trim() == "```" {
            if let Some(lines) = current.take() {
                blocks.push(lines.join("\n"));
            }
        } else if let Some(lines) = &mut current {
            lines.push(line);
        }
    }
    blocks
}

#[test]
fn readme_toml_blocks_parse_as_strict_valid_configs() {
    let readme = include_str!("../README.md");
    let blocks = fenced_toml_blocks(readme);
    assert!(blocks.len() >= 2, "expected config examples in README");
    for block in blocks {
        let cfg = Config::from_toml_str(&block).expect("README TOML block must parse strictly");
        cfg.validate().expect("README TOML config must validate");
    }
}

#[test]
fn site_template_toml_config_block_parses_strictly() {
    let html = include_str!("../tools/site_template.html");
    let marker = "Threshold and provider configuration (rustmetrics.toml)";
    let after = html.split_once(marker).expect("config section").1;
    let start_tag = "<pre><code>";
    let open_end = after.find(start_tag).expect("config code block") + start_tag.len();
    let close = after[open_end..].find("</code></pre>").unwrap() + open_end;
    let block = &after[open_end..close];
    let cfg = Config::from_toml_str(block).expect("site TOML block must parse strictly");
    cfg.validate().expect("site TOML config must validate");
}
