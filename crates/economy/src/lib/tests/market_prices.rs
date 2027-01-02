//! Tests for market prices.

use super::*;

#[test]
fn ck462_sparse_market_reload_rebuilds_absent_prices_from_rules() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let oats = fixtures::good(&rules, "oats");
    let wine = fixtures::good(&rules, "wine");
    let key = u32::try_from(oats).unwrap();
    place.market.enter(key, rules.goods[oats].base_price * 1000);
    let entry = place.market.0.get_mut(&key).unwrap();
    entry.price_milli = 110_000;
    entry.month_opening_milli = 105_000;
    entry.drift_carry = 321;
    entry.absent_days = 17;
    place.prices_milli[wine] = 999_999;
    let state = fixtures::world(vec![place]);
    let bytes = state.to_bytes().unwrap();
    let mut loaded = EconomyState::from_bytes(&bytes).unwrap();
    assert!(loaded.places[0].prices_milli.is_empty());
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    let place = &loaded.places[0];
    assert_eq!(
        (
            place.prices_milli[oats],
            place.month_opening_prices_milli[oats],
            place.price_drift_carries[oats]
        ),
        (110_000, 105_000, 321)
    );
    assert_eq!(
        (
            place.prices_milli[wine],
            place.month_opening_prices_milli[wine],
            place.price_drift_carries[wine]
        ),
        (
            rules.goods[wine].base_price * 1000,
            rules.goods[wine].base_price * 1000,
            0
        )
    );
    assert_eq!(place.market.0[&key].absent_days, 17);
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
}

#[test]
fn price_drift_keeps_its_fractional_carry() {
    let mut carry = 0;
    assert_eq!(
        drift_value(100_001, 150_000, 100, 1000, &mut carry, 1, 500_000).unwrap(),
        105_000
    );
    assert_eq!(carry, 900);
    assert_eq!(
        drift_value(105_000, 150_000, 100, 1000, &mut carry, 1, 500_000).unwrap(),
        109_500
    );
    assert_eq!(carry, 900);
}
