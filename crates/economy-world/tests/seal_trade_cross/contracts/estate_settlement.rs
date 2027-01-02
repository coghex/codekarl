//! Estate collection, lock ownership, and release.

use crate::TradeOrders as _;
use crate::contracts::{ContractBook, release_settled_estates};

#[test]
fn a_released_estate_passes_its_free_vehicles_to_one_living_pop() {
    let rules = crate::fixtures::rules();
    for (church, labourers, receiver) in [(true, 1, 1), (false, 1, 2), (false, 0, 0)] {
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
        }
        if church {
            let house = crate::swap_tests::add_building(&rules, &mut place, "monastery", 1);
            crate::swap_tests::own(&mut place, house, 1, 1);
        }
        place.pops[2].workers = labourers;
        place.pops[2].dependents = 0;
        for number in [1, 2] {
            place
                .trade
                .vehicles
                .push(crate::trade_data::Vehicle::given(&rules, (number, 0, 0), |_| true).unwrap());
        }
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let mut state = crate::fixtures::world(vec![place]);
        crate::validate_trade_state_at(&rules, &state, 0).unwrap();
        release_settled_estates(&rules, &mut state, &mut book).unwrap();
        crate::validate_trade_state_at(&rules, &state, 0).unwrap();
        let owners: Vec<_> = state.places[0]
            .trade
            .vehicles
            .iter()
            .map(|vehicle| vehicle.pop)
            .collect();
        assert_eq!(owners, [receiver; 2]);
    }
}

#[test]
fn a_released_estate_keeps_the_vehicles_that_a_remaining_job_names() {
    use crate::expedition_tests::the_plan;
    use ck_economy_consumption::fixtures::expeditions::two_places;
    let mut rules = crate::fixtures::rules();
    let mut state = two_places(&mut rules);
    for number in [2, 3] {
        let mut vehicle = state.places[0].trade.vehicles[0].clone();
        vehicle.number = number;
        state.places[0].trade.vehicles.push(vehicle);
    }
    state.trade.vehicles = 3;
    for (index, pop) in state
        .places
        .iter_mut()
        .flat_map(|place| &mut place.pops)
        .enumerate()
    {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    // The first job is given up with its goods; the second still waits, so its vehicle is not free.
    for number in [1, 3] {
        let mut plan = the_plan(&rules, 6, 5);
        plan.vehicles = vec![number];
        state.order_trade(&rules, 0, 0, plan, 100).unwrap();
    }
    let place = &mut state.places[0];
    place.trade.jobs[0].given_up = Some(200);
    place.trade.vehicles[0].free = true;
    let trader = &mut place.pops[0];
    trader.workers = 1;
    trader.dependents = 0;
    trader.cells = crate::population::Population::default();
    trader.cells.men.adults = 1;
    let trade = place.trade.clone();
    crate::validate_trade_state_at(&rules, &state, 200).unwrap();

    let man = crate::population::PersonCell {
        sex: crate::population::Sex::Man,
        stage: crate::population::Stage::Adult,
        childhood_mark: false,
    };
    state
        .remove_character_head_named("home", 0, man, "age")
        .unwrap();
    assert_eq!(state.places[0].trade, trade);
    let mut book = std::mem::take(&mut state.contracts);
    assert_eq!(book.estates.len(), 1);
    release_settled_estates(&rules, &mut state, &mut book).unwrap();
    crate::validate_trade_state_at(&rules, &state, 200).unwrap();
    let place = &state.places[0];
    assert_eq!(place.trade.jobs, trade.jobs);
    let owners: Vec<_> = place
        .trade
        .vehicles
        .iter()
        .map(|vehicle| vehicle.pop)
        .collect();
    assert_eq!(owners, [0, 2, 0]);
}
