use rustmetrics::providers::dead_code::DeadCodeProvider;
use rustmetrics::providers::MetricProvider;
use rustmetrics::ProviderOutput;

#[test]
fn all_targets_dedups_and_ignores_cfg_test_helpers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src/bin")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"rm_dead_fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/lib.rs"),
        concat!(
            "pub fn public_api() -> u32 { 1 }\n",
            "#[cfg(test)]\n",
            "fn helper_behind_cfg_test() -> u32 { 2 }\n",
            "fn truly_unused() -> u32 { 3 }\n",
            "#[cfg(test)]\n",
            "mod tests {\n",
            "    #[test]\n",
            "    fn works() { assert_eq!(super::helper_behind_cfg_test(), 2); }\n",
            "}\n",
        ),
    )
    .unwrap();
    std::fs::write(
        root.join("src/bin/tool.rs"),
        "fn main() { println!(\"{}\", rm_dead_fixture::public_api()); }\n",
    )
    .unwrap();

    let provider = DeadCodeProvider::new("-W dead_code".to_string());
    let out = provider.collect(root).expect("cargo check should succeed");
    let ProviderOutput::DeadCode(items) = out else {
        panic!("expected dead code output");
    };

    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["truly_unused"],
        "unexpected dead code items: {names:?}"
    );
}
