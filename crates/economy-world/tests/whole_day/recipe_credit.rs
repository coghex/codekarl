//! Whole days: recipe credit.

use super::*;

#[test]
fn ck517_daily_mead_production_credits_only_the_recipe_gain() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm_kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|method| method.id == "mead_making")
        .unwrap();
    rules.buildings[farm_kind].methods[method]
        .containers_per_output
        .clear();
    let honey = good_at(&rules, "honey");
    let mead = good_at(&rules, "mead");
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.pops[0].workers = 100;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].employment.truncate(1);
    place.pops[0].consumption.food_history = food_energy::FoodHistory::default();
    place.pops[0].consumption.food_out_history = food_energy::FoodHistory::default();
    let farm = &mut place.buildings[0];
    farm.employment.truncate(1);
    farm.employment[0].workers = 1;
    farm.employment[0].jobs = BTreeMap::from([("peasant_labour".into(), 1)]);
    farm.method_levels.fill(0);
    farm.method_levels[method] = 1;
    farm.levels = 1;
    farm.units = 1;
    farm.stock.fill(0);
    farm.stock[honey] = 3;
    farm.wage_offers.clear();
    sync_levels(&rules, farm);
    place.pops[0].employment[0] = farm.employment[0].clone();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 9,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.produced[mead], 1);
    assert_eq!(
        state.places[0].pops[0]
            .consumption
            .food_history
            .expected_kcal(),
        1360
    );
    assert_eq!(
        state.places[0].pops[0]
            .consumption
            .food_out_history
            .expected_kcal(),
        0
    );
}
