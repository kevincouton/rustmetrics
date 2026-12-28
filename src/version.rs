use serde::Serialize;

/// Version of the JSON report payload schema produced by rustmetrics.
pub const REPORT_SCHEMA_VERSION: u32 = 1;

/// Build metadata emitted by `--version-json` for support reports and CI pin checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BuildMetadata {
    pub name: &'static str,
    pub version: &'static str,
    pub report_schema_version: u32,
    pub rust_edition: &'static str,
    pub target: &'static str,
    pub features: Vec<&'static str>,
}

/// Returns enabled Cargo feature names known at compile time.
///
/// Cargo.toml currently declares no optional features; when optional features are
/// added, list them here with `cfg!(feature = "...")` so check-cfg stays warning-free.
pub fn enabled_features() -> Vec<&'static str> {
    Vec::new()
}

pub fn build_metadata() -> BuildMetadata {
    BuildMetadata {
        name: env!("CARGO_PKG_NAME"),
        version: env!("CARGO_PKG_VERSION"),
        report_schema_version: REPORT_SCHEMA_VERSION,
        rust_edition: "2021",
        target: env!("RUSTMETRICS_TARGET"),
        features: enabled_features(),
    }
}

/// Compact single-line JSON metadata for `--version-json` (never includes newlines).
pub fn version_json() -> Result<String, serde_json::Error> {
    serde_json::to_string(&build_metadata())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_uses_pkg_version_and_non_empty_target() {
        let meta = build_metadata();
        assert_eq!(meta.name, "rustmetrics");
        assert_eq!(meta.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(meta.report_schema_version, 1);
        assert_eq!(meta.rust_edition, "2021");
        assert!(meta.target.contains('-'), "target triple: {}", meta.target);
        let json = version_json().unwrap();
        assert_eq!(json.lines().count(), 1);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["target"], meta.target);
    }
}
