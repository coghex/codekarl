//! Tests for liquidation.

use crate::fixtures::daily_accounting_fixture;
use crate::{FarmlandQuality, HerdProduct, wage_offers};
use std::collections::BTreeMap;

#[test]
fn business_value_counts_herd_heads_at_base_prices_without_automatic_products() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules
        .goods
        .iter_mut()
        .find(|g| g.id == "food")
        .unwrap()
        .base_price = 100;
    rules
        .goods
        .iter_mut()
        .find(|g| g.id == "cattle")
        .unwrap()
        .base_price = 2_400;
    rules
        .goods
        .iter_mut()
        .find(|g| g.id == "cow_milk")
        .unwrap()
        .base_price = 40;
    rules.herd_species[0].products = vec![HerdProduct {
        good: "cow_milk".into(),
        amount_milli: Some(72_000),
        season: None,
        month: Some(6),
    }];
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.methods[0].annual_output = BTreeMap::from([("food".into(), 600)]);
    let place = &mut state.places[0];
    place.buildings[1].herds = vec![12, 0, 0];
    let value = wage_offers::business_value(
        &rules,
        place,
        &place.buildings[1],
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    let mut without_herd = place.buildings[1].clone();
    without_herd.herds.fill(0);
    let empty_value = wage_offers::business_value(
        &rules,
        place,
        &without_herd,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(value - empty_value, 12 * 2_400_000);
}
