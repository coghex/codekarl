//! Tests for tallow in a household: light and its class (CK-728), the comfort set-aside, the hearth's order and the start's forecast
//! (CK-724).

use crate::fuel;
use ck_economy::fixtures::{good_at, shipped_rules};

#[test]
fn ck724_tallow_is_the_last_fuel_at_the_rules_prices() {
    let rules = shipped_rules();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let ranking = fuel::fuel_ranking(&rules, &prices, false).unwrap();
    assert!(ranking.len() > 1);
    assert_eq!(ranking.last(), Some(&good_at(&rules, "tallow")));
}
