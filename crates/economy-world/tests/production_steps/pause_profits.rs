//! What a month brings a level, and whether it is paused for it.

use ck_economy::fixtures::level_farms::test_offers;
use ck_economy::fractions::Fraction;
use ck_economy::internal::staffed_production::definition;
use ck_economy::{BuildingCost, FarmlandQuality, resolve_owner_shares};
use ck_economy_herds_upkeep::building_condition;
use ck_economy_production::fixtures::camps::camp_without_tools;
use ck_economy_production::fixtures::capacity_review::capacity_review_fixture;
use ck_economy_production::internal::forecast::monthly_forecasts::{
    monthly_forecast_values, monthly_level_profit,
};
use ck_economy_switching::fixtures::camp_pause::{HAND, paused};
use ck_economy_switching::internal::monthly_pause;
use ck_economy_world::fixtures::{good_at, without_byproducts};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::collections::BTreeMap;

#[test]
fn the_bill_for_tools_is_paid_in_full_at_any_distance() {
    // 500 brought home, less a tool of 100 opened from the camp's store, against wages of 450 and of 400.
    for (offer, expected) in [(45, true), (40, false)] {
        let (rules, mut place) = camp_without_tools(HAND, 500);
        let tools = good_at(&rules, "iron_tools");
        place.prices_milli[tools] = 100;
        place.buildings[0].stock[tools] = 1;
        place.buildings[0]
            .wage_offers
            .insert("fellers".into(), offer);
        let quality = FarmlandQuality::uniform(1000);
        let def = definition(&rules, &place.buildings[0]).unwrap();
        assert_eq!(
            monthly_forecast_values(&rules, &place, 0, def, 11, 30, &quality).unwrap(),
            [ExactRatio::from_signed(-100, 1)]
        );
        assert_eq!(paused(&rules, &mut place), expected, "{offer}");
    }
}

#[test]
fn ck499_positive_three_stays_working_despite_five_in_structural_upkeep() {
    use ExactRatio as R;
    let (mut rules, mut place, _, prices) = capacity_review_fixture();
    without_byproducts(&mut rules);
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    rules
        .building_class_values
        .entry("straw".into())
        .or_default()
        .insert("straw".into(), 2000);
    *rules
        .building_costs
        .get_mut("farm")
        .unwrap()
        .get_mut(place.buildings[0].form.key())
        .unwrap() = BuildingCost {
        straw: 1497,
        work_days: 1,
        ..BuildingCost::default()
    };
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 3)]);
    def.methods[0].gear_annual_milli.clear();
    test_offers(def, &mut place.buildings[0]);
    place.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    place.prices_milli.clone_from(&prices);
    let owners = resolve_owner_shares(&mut place, 0).unwrap();
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let annual = building_condition::forecast_annual_maintenance_cost(
        &rules,
        def,
        &place.buildings[0],
        &prices,
    )
    .unwrap();
    assert_eq!(annual / BigInt::from(12), R::from(5));
    let profit = monthly_level_profit(
        &rules,
        &place.pops,
        &prices,
        &place.buildings[0],
        def,
        &place.buildings[0].level_records[0],
        &owners,
        1,
        &FarmlandQuality::uniform(1000),
        &place.waters,
    )
    .unwrap();
    assert!(profit.positive());
    assert_eq!(profit.magnitude, Fraction::integer(3));
    monthly_pause(&rules, &mut place, 1, &FarmlandQuality::uniform(1000)).unwrap();
    assert!(!place.buildings[0].level_records[0].paused);
}
