pub fn sum(values: &[u32]) -> u32 {
    values.iter().sum()
}

pub fn mean(values: &[u32]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    Some(f64::from(sum(values)) / values.len() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_and_means() {
        assert_eq!(sum(&[1, 2, 3]), 6);
        assert_eq!(mean(&[2, 4]), Some(3.0));
        assert_eq!(mean(&[]), None);
    }
}
