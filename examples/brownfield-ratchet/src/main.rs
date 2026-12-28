fn main() {
    let fee = brownfield_ratchet_demo::shipping_fee(800, 1);
    let promo = brownfield_ratchet_demo::promo_discount(1_000, "WELCOME10");
    println!("fee={fee} promo={promo}");
}
