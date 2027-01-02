//! Recipe inputs, named stock debits, and protected reserves.

use std::collections::BTreeMap;

#[test]
fn ck519_consumption_records_named_stock_entries_per_place() {
    let rules = ck_economy::fixtures::rules();
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let oats = ck_economy::fixtures::good(&rules, "oats");
    place.pops[0].stock[oats] = 30;
    ck_economy::fixtures::prepare_test_people(&mut place);
    let mut other = place.clone();
    other.id = "other".into();
    other.pops[0].stock[oats] = 0;
    let prices = vec![place.prices_milli.clone(), other.prices_milli.clone()];
    let mut state = ck_economy::fixtures::world(vec![place, other]);
    let mut segments = Vec::new();
    ck_economy_world::fixtures::meals::daily_consumption::run_daily_consumption_at_prices(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
        &prices,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        Some(&mut segments),
    )
    .unwrap();
    assert_eq!(segments.len(), 2);
    assert!(segments[0].reconciles());
    assert!(segments[0].left["goods opened"][oats] > 0);
    assert!(segments[1].reconciles());
    assert_eq!(segments[1].left["goods opened"][oats], 0);
}
