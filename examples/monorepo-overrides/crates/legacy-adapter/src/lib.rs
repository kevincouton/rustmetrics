pub fn legacy_tax(amount: u32) -> u32 {
    amount / 10
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taxes_tens() {
        assert_eq!(legacy_tax(100), 10);
    }
}
