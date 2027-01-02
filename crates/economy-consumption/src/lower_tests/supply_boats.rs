//! The boats of levels across the water in the yearly targets (CK-741).

use crate::boat_wear::tests::part;
use crate::fixtures::boat_camp::Camp;
use ck_economy::internal::consumption_tests::cache_counts;
use ck_economy::internal::consumption_tests::supply::building_targets;
use ck_economy::internal::market::supply::plan_order_view_with_reserve;
use ck_economy::internal::opening_replay::supply::reserve;
use ck_economy::supply::{Input, cached_plan};
use ck_sim::exact_ratio::ExactRatio;

/// What the planner in play wants of a wear good in the year, as a purpose of its own.
fn target(camp: &Camp, good: &str) -> Vec<ExactRatio> {
    let place = &camp.state.places[0];
    let good = ck_economy::fixtures::good_at(&camp.rules, good);
    building_targets(&camp.rules, place, 0, &place.prices_milli, "test")
        .unwrap()
        .into_iter()
        .filter(|purpose| matches!(purpose.input, Input::Good(id) if id == good))
        .map(|purpose| purpose.target)
        .collect()
}

#[test]
fn owners_look_for_the_wear_of_boats_in_play_and_the_year_before_does_not() {
    let mut camp = Camp::new("currach", 1, false);
    assert_eq!(target(&camp, "hides"), [part(511, 648)]);
    camp.level(0).paused = true;
    camp.level(0).boat_wear.days = part(5_000, 1);
    assert_eq!(target(&camp, "hides"), [part(511, 648)]);

    let camp = Camp::new("barge", 1, false);
    assert_eq!(target(&camp, "hardwood"), [part(283_897, 63_334)]);
    let (rules, place) = (&camp.rules, &camp.state.places[0]);
    let prices = &place.prices_milli;
    let mut with = place.buildings[0].clone();
    with.stock[ck_economy::fixtures::good_at(rules, "hardwood")] = 3;
    let mut without = with.clone();
    without.level_records[0].boat = None;
    let reserve = |building: &crate::BuildingState| {
        let kept = reserve::thirty_day_reserve(
            rules,
            building,
            768,
            prices,
            &ExactRatio::ONE,
            &building.stock,
        );
        let drawn = reserve::upkeep_purposes(rules, building, 768, prices);
        format!("{:?} {:?}", kept.unwrap(), drawn.unwrap())
    };
    assert_eq!(reserve(&with), reserve(&without));
    // The view for repairs is the other list in play.
    let wants = |building: &crate::BuildingState| {
        plan_order_view_with_reserve(rules, building, building, 768, prices)
            .unwrap()
            .wants
    };
    assert_ne!(wants(&with), wants(&without));
}

#[test]
fn the_cached_plan_knows_a_boat_by_its_way_and_not_by_its_balance() {
    let mut camp = Camp::new("currach", 1, false);
    let plan = |camp: &Camp| {
        let place = &camp.state.places[0];
        cached_plan(&camp.rules, place, 0, &place.prices_milli, "test").unwrap();
        cache_counts(&place.supply_cache).unwrap().0
    };
    assert_eq!((plan(&camp), plan(&camp)), (1, 1));
    camp.level(0).boat_wear.days = part(100, 1);
    assert_eq!(plan(&camp), 1);
    camp.level(0).boat_wear.way = None;
    assert_eq!(plan(&camp), 2);
}
