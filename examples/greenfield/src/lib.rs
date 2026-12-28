//! Small, well-tested utility crate used as the `greenfield` rustmetrics scenario.

/// Normalizes an email address by trimming whitespace and lowercasing ASCII letters.
pub fn normalize_email(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// Returns true when a tag is non-empty, lowercase and hyphen-separated.
pub fn is_valid_tag(tag: &str) -> bool {
    if tag.is_empty() || tag.starts_with('-') || tag.ends_with('-') {
        return false;
    }
    tag.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !tag.contains("--")
}

/// Tiered discount percentage (0, 5, 10 or 15) from order subtotal and customer tenure in months.
pub fn discount_percent(subtotal_cents: u32, tenure_months: u32) -> u32 {
    match (subtotal_cents >= 10_000, tenure_months >= 12, tenure_months >= 36) {
        (true, true, true) => 15,
        (true, true, false) => 10,
        (false, true, _) => 5,
        _ => 0,
    }
}

/// Applies a percentage discount in basis points-free integer math, rounding down.
pub fn price_after_discount(subtotal_cents: u32, discount_pct: u32) -> u32 {
    let pct = discount_pct.min(100);
    subtotal_cents - (subtotal_cents * pct / 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_normalization_trims_and_lowercases() {
        assert_eq!(normalize_email("  Alice@Example.COM \n"), "alice@example.com");
        assert_eq!(normalize_email(""), "");
    }

    #[test]
    fn tag_validation_covers_boundaries() {
        assert!(is_valid_tag("rust-2026"));
        assert!(!is_valid_tag(""));
        assert!(!is_valid_tag("-rust"));
        assert!(!is_valid_tag("rust-"));
        assert!(!is_valid_tag("Rust"));
        assert!(!is_valid_tag("rust--ci"));
        assert!(!is_valid_tag("rust_ci"));
    }

    #[test]
    fn discount_tiers_and_price_math() {
        assert_eq!(discount_percent(20_000, 40), 15);
        assert_eq!(discount_percent(20_000, 20), 10);
        assert_eq!(discount_percent(5_000, 20), 5);
        assert_eq!(discount_percent(5_000, 2), 0);
        assert_eq!(price_after_discount(1_001, 10), 901);
        assert_eq!(price_after_discount(1_000, 150), 0);
    }
}
