#[test]
fn license_apache_is_unmodified_canonical_text() {
    let text = include_str!("../LICENSE-APACHE");
    for marker in [
        "Apache License\n                           Version 2.0, January 2004",
        "or a Contribution incorporated within the Work constitutes direct",
        "as modifying the License.",
        "you may not use this file except in compliance with the License.",
        "only if You agree to indemnify,",
    ] {
        assert!(
            text.contains(marker),
            "LICENSE-APACHE missing canonical marker: {marker}"
        );
    }
    // Regression guard: never reintroduce paraphrased liability/indemnity clauses.
    assert!(!text.contains("not required to agree to indemnification"));
    assert!(!text.contains("unless You have permission to do so"));
}

#[test]
fn license_mit_and_cargo_metadata_match() {
    let mit = include_str!("../LICENSE-MIT");
    assert!(mit.contains("Permission is hereby granted, free of charge"));
    assert!(mit.contains("THE SOFTWARE IS PROVIDED \"AS IS\""));
    let manifest = include_str!("../Cargo.toml");
    assert!(manifest.contains("license = \"MIT OR Apache-2.0\""));
}
