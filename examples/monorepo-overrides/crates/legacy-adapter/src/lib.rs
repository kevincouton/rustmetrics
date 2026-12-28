pub fn legacy_tax(amount: u32) -> u32 {
    amount / 10
}

/// Intentionally untested legacy tier logic so `legacy-adapter` line coverage sits
/// below root `min_line_coverage = 0.80` and only passes via its `[[overrides]]` floor.
pub fn legacy_bulk_discount(amount: u32, units: u32) -> u32 {
    let base = amount.saturating_mul(units);
    if units >= 10 {
        base - (base / 5)
    } else if units >= 5 {
        base - (base / 10)
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taxes_tens() {
        assert_eq!(legacy_tax(100), 10);
    }
}
