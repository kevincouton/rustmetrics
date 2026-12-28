use brownfield_ratchet_demo::{inventory_status, promo_discount, shipping_fee};

#[test]
fn basic_zone_1_shipping() {
    assert_eq!(shipping_fee(800, 1), 400);
    assert_eq!(shipping_fee(2_000, 1), 700);
    assert_eq!(shipping_fee(800, 2), 750);
}

#[test]
fn basic_welcome_promo_and_inventory_critical() {
    assert_eq!(promo_discount(2_000, "WELCOME10"), 200);
    assert_eq!(promo_discount(1_000, "UNKNOWN"), 0);
    assert_eq!(inventory_status(4, 2), "critical");
}
