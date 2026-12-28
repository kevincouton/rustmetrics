fn main() {
    let email = greenfield_demo::normalize_email("  Dev@Example.com ");
    let pct = greenfield_demo::discount_percent(20_000, 24);
    let total = greenfield_demo::price_after_discount(20_000, pct);
    println!("{email} {total}");
}
