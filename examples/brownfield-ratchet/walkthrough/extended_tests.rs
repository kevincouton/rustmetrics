use brownfield_ratchet_demo::{inventory_status, promo_discount, shipping_fee};

#[test]
fn extended_shipping_zones_and_weights() {
    assert_eq!(shipping_fee(800, 2), 750);
    assert_eq!(shipping_fee(800, 3), 1200);
    assert_eq!(shipping_fee(800, 9), 2000);
    assert_eq!(shipping_fee(6_000, 2), 1_650);
}

#[test]
fn extended_promo_branches() {
    assert_eq!(promo_discount(1_000, "HALF50"), 500);
    assert_eq!(promo_discount(6_000, "VIP25"), 1_500);
    assert_eq!(promo_discount(1_000, "VIP25"), 0);
    assert_eq!(promo_discount(1_000, "SHIPFREE"), 400);
    assert_eq!(promo_discount(1_000, "UNKNOWN"), 0);
}

#[test]
fn extended_inventory_branches() {
    assert_eq!(inventory_status(0, 0), "unstocked");
    assert_eq!(inventory_status(10, 0), "idle");
    assert_eq!(inventory_status(20, 2), "reorder");
    assert_eq!(inventory_status(100, 2), "healthy");
}
