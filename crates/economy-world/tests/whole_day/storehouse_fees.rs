//! Whole days: storehouse fees.

use super::*;
use ck_economy::internal::total_stored_goods;

fn tiny_storehouse_payday_state_with_maintenance(maintenance: bool) -> (Rules, EconomyState) {
    let mut rules = tiny_rules();
    if maintenance {
        add_fixture_maintenance_goods(&mut rules);
    }
    rules.seasons.insert(
        "food".to_owned(),
        [0, 1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
    );
    rules.seasons.insert(
        "herd_births".to_owned(),
        [0, 1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
    );
    let data = tiny_start_data();
    let location = StartLocation {
        id: "fort".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (mut state, _) = starting_state(&rules, &data, &[location], 10).unwrap();
    state.places[0]
        .buildings
        .iter_mut()
        .find(|building| building.kind == "farm")
        .unwrap()
        .stock[0] = 11;
    (rules, state)
}

#[test]
fn a_storehouse_fee_wage_overflow_refuses_and_rolls_back_its_history() {
    let (rules, mut state) = tiny_storehouse_payday_state_with_maintenance(true);
    let place = &mut state.places[0];
    let farm_index = place
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .unwrap();
    let storehouse_index = place
        .buildings
        .iter()
        .position(|building| building.kind == "storehouse")
        .unwrap();
    for employment in &mut place.buildings[farm_index].employment {
        employment.workers = 0;
    }
    place.pops[0].employment[farm_index].workers = 0;
    place.prices_milli[0] = 500_000;
    let opening_total = total_stored_goods(&rules, place).unwrap()[0];
    let opening_storehouse = place.buildings[storehouse_index].stock[0];
    let account_amount = u64::MAX - (opening_total - opening_storehouse);
    let storehouse = &mut place.buildings[storehouse_index];
    storehouse.wage_history[0] = 1234;
    storehouse.employment[0].workers = 1;
    storehouse.employment[0].jobs = BTreeMap::from([("keepers".into(), 1)]);
    place.pops[0].employment[storehouse_index].workers = 1;
    storehouse.stock[0] = account_amount;
    storehouse.storehouse_accounts.as_mut().unwrap().pops[0][0] = account_amount;
    prepare_test_people(place);
    let before = state.clone();

    let error = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap_err();
    assert_eq!(error.entry, "places.fort.buildings.storehouse.wage_history");
    assert!(error.problem.contains("exceeds u64"));
    assert_eq!(
        state, before,
        "the refused fee payday commits no history or payment"
    );
}
