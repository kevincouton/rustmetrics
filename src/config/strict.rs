use std::collections::BTreeMap;

use toml::Value;

const TOP_LEVEL_KEYS: &[&str] = &[
    "strict_config",
    "diff_base",
    "diff_mode",
    "include_untracked",
    "providers",
    "thresholds",
    "exit_codes",
    "cargo",
    "runner",
    "governance",
    "overrides",
];
pub(crate) const PROVIDER_KEYS: &[&str] =
    &["coverage", "dead_code", "function_size", "unused_deps"];
const COVERAGE_KEYS: &[&str] = &[
    "enabled",
    "command",
    "command_argv",
    "extra_args",
    "timeout_secs",
    "branch",
    "per_file",
    "uncovered_lines",
    "min_lines_for_lowest",
];
const DEAD_CODE_KEYS: &[&str] = &[
    "enabled",
    "rustflags",
    "command_argv",
    "extra_args",
    "timeout_secs",
];
const FUNCTION_SIZE_KEYS: &[&str] = &["enabled"];
const UNUSED_DEPS_KEYS: &[&str] = &[
    "enabled",
    "command",
    "command_argv",
    "extra_args",
    "timeout_secs",
];
const CARGO_KEYS: &[&str] = &["offline", "frozen", "extra_args"];
const EXIT_CODES_KEYS: &[&str] = &["mode"];
const GOVERNANCE_KEYS: &[&str] = &["verify_against", "allow_relax", "protected_keys"];
const RUNNER_KEYS: &[&str] = &[
    "partial_on_error",
    "partial_on_error_fail_open",
    "parallel_providers",
];
pub(crate) const THRESHOLD_KEYS: &[&str] = &[
    "min_line_coverage",
    "max_function_lines",
    "max_dead_code_items",
    "min_branch_coverage",
    "min_function_coverage",
    "max_function_statements",
    "max_unused_deps",
    "min_diff_coverage",
];

/// Keys accepted inside each `[[overrides]]` array-of-tables element.
pub(crate) const OVERRIDE_KEYS: &[&str] = &[
    "match",
    "package",
    "min_line_coverage",
    "max_function_lines",
    "max_dead_code_items",
    "min_branch_coverage",
    "min_function_coverage",
    "max_function_statements",
    "max_unused_deps",
    "min_diff_coverage",
];

const KNOWN_TABLES: &[&str] = &[
    "",
    "providers",
    "providers.coverage",
    "providers.dead_code",
    "providers.function_size",
    "providers.unused_deps",
    "thresholds",
    "exit_codes",
    "cargo",
    "runner",
    "governance",
];

fn keys_for_table(table: &str) -> &'static [&'static str] {
    match table {
        "" => TOP_LEVEL_KEYS,
        "providers" => PROVIDER_KEYS,
        "providers.coverage" => COVERAGE_KEYS,
        "providers.dead_code" => DEAD_CODE_KEYS,
        "providers.function_size" => FUNCTION_SIZE_KEYS,
        "providers.unused_deps" => UNUSED_DEPS_KEYS,
        "exit_codes" => EXIT_CODES_KEYS,
        "runner" => RUNNER_KEYS,
        "governance" => GOVERNANCE_KEYS,
        "thresholds" => THRESHOLD_KEYS,
        "cargo" => CARGO_KEYS,
        _ => &[],
    }
}

pub(super) fn check_tables(root: &Value, strict: bool) -> Result<(), String> {
    let Some(root_table) = root.as_table() else {
        return Ok(());
    };
    let mut tables = BTreeMap::new();
    for path in KNOWN_TABLES {
        if let Some(table) = table_at_path(root_table, path) {
            tables.insert(*path, table);
        }
    }
    check_misplaced_top_level(&tables)?;
    if strict {
        for (path, table) in &tables {
            check_unknown_keys(path, table)?;
        }
        check_overrides_entries(root_table)?;
    }
    Ok(())
}

fn check_overrides_entries(root_table: &toml::Table) -> Result<(), String> {
    let Some(overrides) = root_table.get("overrides") else {
        return Ok(());
    };
    let array = overrides
        .as_array()
        .ok_or_else(|| "`overrides` must be an array of tables (`[[overrides]]`)".to_string())?;
    for (idx, item) in array.iter().enumerate() {
        let table = item.as_table().ok_or_else(|| {
            format!(
                "`[[overrides]]` entry #{} must be a table of threshold overrides",
                idx + 1
            )
        })?;
        for key in table.keys() {
            if !OVERRIDE_KEYS.contains(&key.as_str()) {
                return Err(format!(
                    "unknown key `{key}` in `[[overrides]]` entry #{}{}",
                    idx + 1,
                    suggestion_suffix(key, OVERRIDE_KEYS)
                ));
            }
        }
    }
    Ok(())
}

fn table_at_path<'a>(root: &'a toml::Table, path: &str) -> Option<&'a toml::Table> {
    if path.is_empty() {
        return Some(root);
    }
    let mut current = root;
    for segment in path.split('.') {
        current = current.get(segment)?.as_table()?;
    }
    Some(current)
}

fn check_misplaced_top_level(tables: &BTreeMap<&str, &toml::Table>) -> Result<(), String> {
    for (path, table) in tables {
        if path.is_empty() {
            continue;
        }
        for key in table.keys() {
            if TOP_LEVEL_KEYS.contains(&key.as_str()) {
                return Err(format!(
                    "known top-level key `{key}` found inside `[{path}]`; move `{key}` above `[{path}]`"
                ));
            }
        }
    }
    Ok(())
}

fn check_unknown_keys(path: &str, table: &toml::Table) -> Result<(), String> {
    let allowed = keys_for_table(path);
    for key in table.keys() {
        if !allowed.contains(&key.as_str()) {
            let location = if path.is_empty() {
                "top level".to_string()
            } else {
                format!("`[{path}]`")
            };
            return Err(format!(
                "unknown key `{key}` in {location}{}",
                suggestion_suffix(key, allowed)
            ));
        }
    }
    Ok(())
}

pub(crate) fn suggestion_suffix(bad: &str, allowed: &[&str]) -> String {
    if let Some(best) = closest_key(bad, allowed) {
        format!("; did you mean `{best}`?")
    } else {
        format!("; valid keys: {}", allowed.join(", "))
    }
}

fn closest_key<'a>(bad: &str, allowed: &'a [&str]) -> Option<&'a str> {
    let limit = 3.min(bad.chars().count() / 2);
    allowed
        .iter()
        .map(|candidate| (levenshtein(bad, candidate), *candidate))
        .filter(|(distance, _)| *distance <= limit.max(1))
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let target: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=target.len()).collect();
    let mut curr = vec![0; target.len() + 1];
    for (i, ca) in a.chars().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in target.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[target.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levenshtein_counts_insertions_and_transpositions() {
        assert_eq!(levenshtein("abc", "abc"), 0);
        assert_eq!(levenshtein("abc", "ab"), 1);
        assert_eq!(levenshtein("enabeld", "enabled"), 2);
    }

    #[test]
    fn closest_key_suggests_nearby_keys_only() {
        assert_eq!(
            closest_key("min_line_coverge", THRESHOLD_KEYS),
            Some("min_line_coverage")
        );
        assert_eq!(closest_key("zzzzzzzzzz", THRESHOLD_KEYS), None);
    }

    fn schema_property_keys<T: schemars::JsonSchema>() -> std::collections::BTreeSet<String> {
        let schema = serde_json::to_value(schemars::schema_for!(T)).unwrap();
        let root = if let Some(r) = schema.get("$ref").and_then(|v| v.as_str()) {
            let mut cur = &schema;
            for part in r.trim_start_matches("#/").split('/') {
                cur = &cur[part];
            }
            cur.clone()
        } else {
            schema.clone()
        };
        assert_eq!(
            root.get("additionalProperties"),
            Some(&serde_json::Value::Bool(false)),
            "expected additionalProperties: false for {}",
            std::any::type_name::<T>()
        );
        root["properties"]
            .as_object()
            .expect("schema properties object")
            .keys()
            .cloned()
            .collect()
    }

    #[test]
    fn strict_allowlists_exactly_match_schemars_properties() {
        use crate::config::*;
        use std::collections::BTreeSet;

        let cases: Vec<(&str, BTreeSet<String>)> = vec![
            ("", schema_property_keys::<Config>()),
            ("providers", schema_property_keys::<ProvidersConfig>()),
            (
                "providers.coverage",
                schema_property_keys::<CoverageProviderConfig>(),
            ),
            (
                "providers.dead_code",
                schema_property_keys::<DeadCodeProviderConfig>(),
            ),
            (
                "providers.function_size",
                schema_property_keys::<FunctionSizeProviderConfig>(),
            ),
            (
                "providers.unused_deps",
                schema_property_keys::<UnusedDepsProviderConfig>(),
            ),
            ("thresholds", schema_property_keys::<Thresholds>()),
            ("exit_codes", schema_property_keys::<ExitCodesConfig>()),
            ("cargo", schema_property_keys::<CargoConfig>()),
            ("runner", schema_property_keys::<RunnerConfig>()),
            ("governance", schema_property_keys::<GovernanceConfig>()),
        ];
        for (table, schema_keys) in cases {
            let strict_keys: BTreeSet<String> = keys_for_table(table)
                .iter()
                .map(|s| (*s).to_string())
                .collect();
            assert_eq!(
                strict_keys, schema_keys,
                "table `{table}`: update src/config/strict.rs allowlists alongside struct fields"
            );
            assert!(
                table.is_empty() || KNOWN_TABLES.contains(&table),
                "{table} registered"
            );
        }
        let override_keys: BTreeSet<String> =
            OVERRIDE_KEYS.iter().map(|s| (*s).to_string()).collect();
        assert_eq!(
            override_keys,
            schema_property_keys::<OverrideConfig>(),
            "OVERRIDE_KEYS must match OverrideConfig schemars properties"
        );
        assert!(
            !KNOWN_TABLES.contains(&"overrides"),
            "`overrides` is an array of tables and must not be in KNOWN_TABLES"
        );
    }
}
