//! What a job takes of a home's fuel comes off its comfort first.

use ck_sim::{Canonical as _, Reader};

use crate::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use crate::{
    DataError, EconomyState, PlaceState, Rules, contracts, fuel, trade, validate_fuel_state,
};

/// Takes `units` of a good from a pop that holds nothing for others.
fn pay_from(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    trade::pay_from_with_locks(
        rules,
        place,
        pop,
        good,
        units,
        &contracts::PlaceEstateLocks::default(),
    )
    .map(|_| ())
}

#[test]
fn partial_job_fuel_debit_spends_the_700_heat_comfort_balance() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let peat = good_at(&rules, "peat");
    let place = &mut state.places[0];
    let pop = &mut place.pops[0];
    pop.stock.fill(0);
    pop.stock[peat] = 1;
    pop.consumption.hearth_milli = 1000;
    pop.consumption.comfort_milli = 700;
    pay_from(&rules, place, 0, peat, 1).unwrap();
    let pop = &place.pops[0];
    assert_eq!(
        fuel::fuel_holding(&rules, &pop.stock, pop.consumption.hearth_milli).unwrap(),
        1000
    );
    assert_eq!(pop.consumption.comfort_milli, 0);
}

#[test]
fn job_fuel_debit_spends_comfort_first_and_remains_loadable() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let wood = good_at(&rules, "hardwood");
    let place = &mut state.places[0];
    let pop = &mut place.pops[0];
    pop.stock.fill(0);
    pop.stock[wood] = 1;
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 700;
    pay_from(&rules, place, 0, wood, 1).unwrap();
    assert_eq!(place.pops[0].stock[wood], 0);
    assert_eq!(place.pops[0].consumption.comfort_milli, 0);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    let loaded = EconomyState::decode(&mut input).unwrap();
    input.finish().unwrap();
    validate_fuel_state(&rules, &loaded).unwrap();
}
