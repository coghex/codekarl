//! Manure that dries through a save, and the records a load refuses.

use ck_economy::internal::consumption_tests::drying_parts;
use ck_economy::internal::consumption_tests::herds::{BUNDLE, DRYING_DAYS};
use ck_economy::internal::opening::Drying;
use ck_economy::{EconomyState, Rules, rehydrate_market_prices};
use ck_economy_consumption::fixtures::manure_days::{HERDERS, day, farm, from_october, rules};
use ck_economy_herds_upkeep::internal::consumption_tests;
use ck_economy_production::internal::opening_replay::check_recipe_state;
use ck_economy_world::fixtures::flatten_pasture;
use ck_economy_world::fixtures::manure_rates::without_manure;
use ck_sim::Canonical;

#[test]
fn a_save_in_the_middle_of_the_drying_changes_nothing() {
    let rules = rules();
    let mut state = farm(&rules, HERDERS, &[("cattle", 100)]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut dates = from_october(767);
    for date in dates.by_ref().take(7) {
        day(&rules, &mut state, date, 1000);
    }
    let mut loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(
        loaded.places[0].buildings[0].recipe_state,
        state.places[0].buildings[0].recipe_state
    );
    for date in dates.take(16) {
        let made = day(&rules, &mut state, date, 1000);
        assert_eq!(day(&rules, &mut loaded, date, 1000), made);
    }
    assert_eq!(loaded, state);

    let building = &state.places[0].buildings[0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let check = |rules: &Rules, drying: Drying| {
        let mut building = building.clone();
        building.recipe_state.drying = drying;
        check_recipe_state(rules, definition, &building, "fort")
    };
    let kept = building.recipe_state.drying.clone();
    check(&rules, kept.clone()).unwrap();
    check(&rules, Drying::default()).unwrap();
    let (carry, due) = drying_parts(&kept);
    let full = consumption_tests::drying(BUNDLE, due.to_vec());
    let short = consumption_tests::drying(carry, due[..due.len() - 1].to_vec());
    let huge = consumption_tests::drying(carry, vec![u64::MAX; due.len()]);
    let zero = consumption_tests::drying(0, vec![0; DRYING_DAYS]);
    for drying in [full, short, huge, zero] {
        assert!(check(&rules, drying).is_err());
    }
    let mut without = without_manure();
    flatten_pasture(&mut without);
    let refused = check(&without, kept).unwrap_err();
    assert!(refused.contains("drying"), "{refused}");
}
