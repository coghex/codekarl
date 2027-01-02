//! Keeper wages, debt payment order, rewards, and estate settlement.

use ck_economy::contracts::{Credit, PlaceEstateLocks};
use ck_economy::fixtures::noon as date;
use ck_economy_contracts::internal::contracts::pay_keeper_wages_traced;

#[test]
fn comfort_set_aside_stays_within_the_holding_when_a_keeper_wage_takes_the_fuel() {
    let rules = ck_economy::fixtures::rules();
    let peat = ck_economy::fixtures::good(&rules, "peat");
    let mut place = ck_economy::fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    place.pops[0].stock[peat] = 130;
    place.pops[1].id = 2;
    place.prices_milli[peat] = 1_000;
    place.dh_months = vec![60_000; 12];
    ck_economy_consumption::internal::fuel::assign_comfort_with_locks(
        &rules,
        &mut place,
        &PlaceEstateLocks::default(),
    )
    .unwrap();
    // The ten loads the wage leaves hold less heat than the set-aside.
    assert!(place.pops[0].consumption.comfort_milli > 7_000);
    let mut state = ck_economy::fixtures::world(vec![place]);
    state.contracts.credit.insert(1, Credit::new(500).unwrap());
    state.contracts.credit.insert(2, Credit::new(500).unwrap());
    let prices = vec![state.places[0].prices_milli.clone()];
    ck_economy::validate_fuel_state(&rules, &state).unwrap();

    let flows = pay_keeper_wages_traced(
        &rules,
        &mut state,
        date(768, 1, 1),
        &[(1, 2, 120_000)],
        &prices,
    )
    .unwrap();

    assert_eq!((flows[0].0[peat], flows[0].1[peat]), (120, 120));
    assert_eq!(state.places[0].pops[0].stock[peat], 10);
    assert_eq!(state.places[0].pops[1].stock[peat], 120);
    assert!(state.contracts.keeper_debts.is_empty());
    assert_eq!(state.contracts.credit[&1].value(), 500);
    ck_economy::validate_fuel_state(&rules, &state).unwrap();
    let pop = &state.places[0].pops[0];
    let holding =
        ck_economy::fuel::fuel_holding(&rules, &pop.stock, pop.consumption.hearth_milli).unwrap();
    assert!(u128::from(pop.consumption.comfort_milli) <= holding);
}
