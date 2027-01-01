//! Whole days: dairy spoilage.

use super::*;

#[test]
fn daily_butter_output_uses_upkeep_after_the_recipe() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let cow = good_at(&rules, "cow_milk");
    let salt = good_at(&rules, "sea_salt");
    let butter = good_at(&rules, "butter");
    let buttermilk = good_at(&rules, "buttermilk");
    let building = &mut state.places[0].buildings[0];
    building.levels = 1;
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method] = 1;
    building.stock.fill(0);
    building.stock[cow] = 300;
    building.stock[salt] = 8;
    building
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    building.employment[0].workers = 1;
    building.employment[0].jobs = BTreeMap::from([("peasant_labour".into(), 1)]);
    state.places[0].pops[0].employment[0] = building.employment[0].clone();
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 6,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        (ledger.produced[butter], ledger.produced[buttermilk]),
        (0, 0)
    );
    // The dairy works in the evening (CK-792).
    let keeping = &ledger.supper_segments[2];
    let (made, opened) = (
        &keeping.entered["production"],
        &keeping.left["inputs opened"],
    );
    assert_eq!((made[butter], made[buttermilk]), (10, 20));
    assert_eq!((opened[cow], opened[salt]), (32, 1));
}
