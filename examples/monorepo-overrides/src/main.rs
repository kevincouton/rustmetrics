fn main() {
    let subtotal = core_calc::sum(&[10, 20, 30]);
    let legacy = legacy_adapter::legacy_tax(subtotal);
    println!("total={}", subtotal + legacy);
}

#[cfg(test)]
mod tests {
    #[test]
    fn runs_main() {
        super::main();
    }
}
