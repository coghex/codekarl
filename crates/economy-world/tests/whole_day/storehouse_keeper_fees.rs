//! Tests for storehouse fees.

use ck_economy::fixtures::add_fixture_maintenance_goods;
use ck_economy::fixtures::tiny_rules;
use ck_economy::fixtures::tiny_start_data;
use ck_economy::internal::consumption::total_stored_goods;
use ck_economy::{EconomyState, LandCounts, PlaceProductionLedger, ProductionLedger, Rules};
use ck_economy_consumption::internal::testing::{charge_storehouse_fees, pay_storehouse_fee};
use ck_economy_opening::{StartLocation, starting_state};
use std::collections::BTreeMap;

fn tiny_storehouse_payday_state() -> (Rules, EconomyState) {
    tiny_storehouse_payday_state_with_maintenance(false)
}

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
fn storehouse_fee_records_only_new_fee_value_per_paid_head_even_with_old_carry_and_overflow() {
    let (mut rules, mut state) = tiny_storehouse_payday_state();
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
    rules.goods[0].pop_limit_milli = 0;
    place.prices_milli[0] = 3001;
    for employment in &mut place.buildings[farm_index].employment {
        employment.workers = 0;
    }
    place.pops[0].employment[farm_index].workers = 0;
    let storehouse = &mut place.buildings[storehouse_index];
    storehouse.employment[0].workers = 2;
    place.pops[0].employment[storehouse_index].workers = 2;
    storehouse.fee_pending[0] = 5;
    storehouse.stock[0] = 100;
    storehouse.storehouse_accounts.as_mut().unwrap().pops[0][0] = 100;
    let opening_pop_food = place.pops[0].stock[0];

    let mut ledger = ProductionLedger {
        lost: vec![0; rules.goods.len()],
        unpaid_wages: vec![0; rules.goods.len()],
        places: vec![PlaceProductionLedger::new("fort", rules.goods.len(), 3)],
        ..ProductionLedger::default()
    };
    ledger.places[0].stock_after = total_stored_goods(&rules, &state.places[0]).unwrap();
    ledger.stock_after = ledger.places[0].stock_after.clone();
    charge_storehouse_fees(&rules, &mut state, 0, 768, &mut ledger).unwrap();
    let place = &state.places[0];
    let storehouse = &place.buildings[storehouse_index];
    assert_eq!(storehouse.wage_history[0], 1500);
    assert_eq!(storehouse.paid_history[0], 2);
    assert_eq!(storehouse.paid_years[0], 768);
    assert_eq!(
        storehouse.fee_pending[0], 0,
        "the five old carried units were released with this month's one fee unit"
    );
    assert_eq!(
        place.pops[0].stock[0], opening_pop_food,
        "the recipient's zero cap overflows all six units"
    );
    assert_eq!(
        ledger.lost[0], 6,
        "all five released carry units and this month's one fee unit overflow"
    );
    assert_eq!(ledger.places[0].lost[0], 6);
    assert_eq!(ledger.unpaid_wages[0], 0);
    assert_eq!(place.counters.current.losses, 6);
    assert_eq!(place.counters.last.losses, 0);
}

#[test]
fn a_storehouse_without_paid_heads_keeps_its_posted_wage_entry() {
    let (rules, mut state) = tiny_storehouse_payday_state();
    let place = &mut state.places[0];
    let storehouse_index = place
        .buildings
        .iter()
        .position(|building| building.kind == "storehouse")
        .unwrap();
    let storehouse = &mut place.buildings[storehouse_index];
    storehouse.wage_history[0] = 777;
    storehouse.stock[0] = 100;
    storehouse.storehouse_accounts.as_mut().unwrap().pops[0][0] = 100;
    storehouse.levels = 0;
    storehouse.employment[0].workers = 0;
    place.pops[0].employment[storehouse_index].workers = 0;

    let place = &mut state.places[0];
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    pay_storehouse_fee(
        &rules,
        &place.id,
        &place.prices_milli,
        0,
        768,
        &mut place.pops,
        &mut place.buildings,
        storehouse_index,
        &mut place.counters,
        &mut ledger,
    )
    .unwrap();
    let storehouse = &place.buildings[storehouse_index];
    assert_eq!(storehouse.wage_history[0], 777);
    assert_eq!(storehouse.fee_pending[0], 1);
}
