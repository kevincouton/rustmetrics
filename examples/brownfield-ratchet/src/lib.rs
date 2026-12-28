//! Legacy-style billing/pricing module with partial test coverage (ratchet baseline scenario).

/// Computes shipping fee in cents for a parcel weight and destination zone.
pub fn shipping_fee(weight_grams: u32, zone: u32) -> u32 {
    let base = match zone {
        1 => 400,
        2 => 750,
        3 => 1200,
        _ => 2000,
    };
    if weight_grams > 5_000 {
        base + 900
    } else if weight_grams > 1_000 {
        base + 300
    } else {
        base
    }
}

/// Applies promo codes (each branch represents legacy business rules).
pub fn promo_discount(subtotal: u32, code: &str) -> u32 {
    match code {
        "WELCOME10" => subtotal / 10,
        "HALF50" => subtotal / 2,
        "VIP25" if subtotal >= 5_000 => subtotal / 4,
        "VIP25" => 0,
        "SHIPFREE" => shipping_fee(900, 1),
        _ => 0,
    }
}

/// Classifies inventory pressure from stock on hand and daily demand.
pub fn inventory_status(stock: u32, daily_demand: u32) -> &'static str {
    if daily_demand == 0 {
        return if stock == 0 { "unstocked" } else { "idle" };
    }
    let days_left = stock / daily_demand;
    if days_left < 3 {
        "critical"
    } else if days_left < 14 {
        "reorder"
    } else {
        "healthy"
    }
}
