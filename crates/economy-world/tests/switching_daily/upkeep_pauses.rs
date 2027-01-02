//! What the upkeep of a building costs, beside the pauses and the moves of its levels.

use super::look_support::test_look_in_year;
use ck_economy::{FarmlandQuality, Rules};
use ck_economy_herds_upkeep::building_condition::forecast_annual_maintenance_cost;
use ck_economy_production::fixtures::capacity_review::capacity_review_fixture;
use ck_economy_switching::internal::monthly_pause;
use ck_economy_switching::switching::Fraction;
use ck_economy_world::fixtures::level_farms::test_offers;
use ck_economy_world::fixtures::{stock_fixture_upkeep, without_byproducts};
use std::collections::BTreeMap;

#[test]
fn ck499_structural_charges_stay_out_of_pause_and_capacity_decisions() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    without_byproducts(&mut rules);
    stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    def.methods[0].annual_output.insert("oats".into(), 100);
    def.methods[1].size_units = 2;
    def.methods[1].annual_output.insert("oats".into(), 59);
    test_offers(def, &mut place.buildings[0]);
    let mut costly = rules.clone();
    costly
        .building_costs
        .get_mut("farm")
        .unwrap()
        .get_mut(place.buildings[0].form.key())
        .unwrap()
        .straw += 1_000_000;
    let cost = |rules: &Rules| {
        let def = rules
            .buildings
            .iter()
            .find(|kind| kind.id == "farm")
            .unwrap();
        forecast_annual_maintenance_cost(rules, def, &place.buildings[0], &prices).unwrap()
    };
    assert!(cost(&costly) > cost(&rules));
    let orders = BTreeMap::from([("oats".into(), 100_000)]);
    let base = test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &orders).unwrap();
    let expensive =
        test_look_in_year(&costly, &place, &land, 0, 5, Some(768), &prices, &orders).unwrap();
    let base_move = base.moves.iter().rfind(|entry| entry.method == 1).unwrap();
    let costly_move = expensive
        .moves
        .iter()
        .rfind(|entry| entry.method == 1)
        .unwrap();
    assert_eq!(base_move.staying, Fraction::integer(100));
    assert_eq!(base_move.switching, Fraction::integer(118));
    assert!(base_move.surplus.negative);
    // The margin is a fifth of what the level earns once its tools of 1 are paid (CK-784).
    assert_eq!(base_move.surplus.magnitude, Fraction::ratio(9, 5));
    assert!(base.answer.is_none());
    assert_eq!(base_move.staying, costly_move.staying);
    assert_eq!(base_move.switching, costly_move.switching);
    assert_eq!(base_move.surplus, costly_move.surplus);
    assert_eq!(
        base_move.plan.as_ref().unwrap().grounds,
        costly_move.plan.as_ref().unwrap().grounds
    );
    let mut ordinary_pause = place.clone();
    let mut costly_pause = place;
    monthly_pause(
        &rules,
        &mut ordinary_pause,
        5,
        &FarmlandQuality::uniform(1000),
    )
    .unwrap();
    monthly_pause(
        &costly,
        &mut costly_pause,
        5,
        &FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(!ordinary_pause.buildings[0].level_records[0].paused);
    assert_eq!(
        ordinary_pause.buildings[0].level_records[0].paused,
        costly_pause.buildings[0].level_records[0].paused
    );
}
