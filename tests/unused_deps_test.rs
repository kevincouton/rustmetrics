use rustmetrics::model::UnusedDependency;
use rustmetrics::providers::unused_deps::UnusedDepsProvider;
use rustmetrics::providers::{MetricProvider, ProviderOutput};
use std::path::PathBuf;
use std::process::Command;

#[test]
fn parse_json_extracts_unused_deps_across_crates() {
    let provider = UnusedDepsProvider::new("cargo-machete".to_string());
    let json = r#"{"crates":[{"package_name":"app","manifest_path":"./Cargo.toml","unused":["itoa","once_cell"]},{"package_name":"sub","manifest_path":"crates/sub/Cargo.toml","unused":["regex"]}]}"#;
    let items: Vec<UnusedDependency> = provider.parse_json(json).unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].package_name, "app");
    assert_eq!(items[0].name, "itoa");
    assert_eq!(items[0].manifest_path, PathBuf::from("./Cargo.toml"));
    assert_eq!(items[2].name, "regex");
}

#[test]
fn parse_json_handles_empty_and_invalid_input() {
    let provider = UnusedDepsProvider::new("cargo-machete".to_string());
    assert!(provider.parse_json("{}").unwrap().is_empty());
    assert!(provider.parse_json(r#"{"crates":[]}"#).unwrap().is_empty());
    assert!(provider.parse_json("not json").is_err());
}

#[test]
fn collect_finds_planted_unused_dependency_when_machete_available() {
    let direct_ok = Command::new("cargo-machete")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    let cargo_subcommand_ok = Command::new("cargo")
        .args(["machete", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !direct_ok && !cargo_subcommand_ok {
        eprintln!("skipping: neither cargo-machete nor cargo machete available");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    std::fs::create_dir_all(p.join("src")).unwrap();
    std::fs::write(
        p.join("Cargo.toml"),
        "[package]\nname = \"mtest\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nitoa = \"1\"\n",
    )
    .unwrap();
    std::fs::write(p.join("src/lib.rs"), "pub fn answer() -> u32 { 42 }\n").unwrap();

    let provider = UnusedDepsProvider::new("cargo-machete".to_string());
    let out: ProviderOutput = MetricProvider::collect(&provider, p).unwrap();
    match out {
        ProviderOutput::UnusedDeps(items) => {
            assert!(
                items.iter().any(|d| d.name == "itoa"),
                "expected itoa in {items:?}"
            );
        }
        other => panic!("unexpected output: {other:?}"),
    }
}
