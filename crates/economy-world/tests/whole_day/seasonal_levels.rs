//! Whole days: seasonal levels.

use super::*;

#[test]
fn production_carry_never_enters_a_levels_unpaid_work() {
    let rules = level_rules();
    let mut zero = shipped_production_fixture(&rules);
    farm_with(&rules, &mut zero, vec![level(0, 0, Some("pasture"), 13)]);
    rehydrate_market_prices(&rules, &mut zero).unwrap();
    let mut carry = zero.clone();
    let oats = good_at(&rules, "oats");
    carry.places[0].buildings[0].production_carries[0][oats] = 1;
    let date = Date {
        year: 768,
        month: 10,
        day: 2,
        hour: 12,
    };
    run_daily_economy(&rules, &mut zero, date).unwrap();
    run_daily_economy(&rules, &mut carry, date).unwrap();
    assert_eq!(
        zero.places[0].buildings[0].level_records[0].unpaid_work,
        carry.places[0].buildings[0].level_records[0].unpaid_work
    );
}
