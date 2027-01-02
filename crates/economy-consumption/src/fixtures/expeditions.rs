//! The places and plans of the trade cases: a trip between two places, a farm with workers, and the clock of March 768.

use crate::fixtures::{settle_the_rest, spare, want};
use crate::{EconomyState, Rules};
use ck_economy::fixtures::expeditions::{farm_workers, kind, only_workers, state_of, wood};
use ck_economy::fixtures::{
    CLERGY, PEASANT, THIRD, add_building, good, herd_rules, place, prepare_test_people,
    seed_planning_cells, set_price, sync_levels,
};
use ck_economy::{
    OpeningPeasantReservations, SupperState, TradeCounters, Vehicle, Waters, contracts,
};
use std::collections::BTreeMap;

/// A home place whose peasant holds the cargo (10 barley) and the supplies (8 oats) of a trip to a destination whose monks want the
/// barley and have fish to spare, and an ox-cart of the peasant's. Everything else at both places is at its target, so nothing else
/// is swapped.
pub fn two_places(rules: &mut Rules) -> EconomyState {
    let mut home = place(rules, 3);
    "home".clone_into(&mut home.id);
    let mut dest = place(rules, 3);
    "dest".clone_into(&mut dest.id);
    for place in [&mut home, &mut dest] {
        for id in ["oats", "barley", "white_fish"] {
            set_price(rules, place, id, 1);
        }
        settle_the_rest(rules, place, &[]);
    }
    home.pops[PEASANT].stock[good(rules, "barley")] += 10;
    home.pops[PEASANT].stock[good(rules, "oats")] += 8;
    want(rules, &mut dest, CLERGY, "barley", 10);
    dest.pops[CLERGY].stock[good(rules, "white_fish")] += 10;
    // Keep the resident's payment order funded at base values as the visiting cargo trades at local prices.
    spare(rules, &mut dest, CLERGY, "herbs", 1000);
    // Give dest a shared place market pool (units=1, levels=0 matching empty method_levels so save/load
    // roundtrips cleanly, and unowned so dest's pop employment is untouched).
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.market_capacity_ml_per_unit = 10_000_000;
    farm.market_capacity_g_per_unit = 10_000_000;
    let pool_building = add_building(rules, &mut dest, "farm", 1);
    dest.buildings[pool_building].levels = 0;
    home.trade.vehicles.push(
        Vehicle::given(rules, (1, kind(rules, "ox_cart") as usize, PEASANT), |_| {
            true
        })
        .unwrap(),
    );
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![home, dest],
        trade: TradeCounters {
            vehicles: 1,
            jobs: 0,
            expeditions: 0,
        },
    };
    seed_planning_cells(&mut state);
    state
}

/// A place where the only hand at home works on a farm, and every pop has the wood for a hand-cart.
pub fn one_hand_at_home() -> (Rules, EconomyState) {
    let mut rules = herd_rules();
    // Keep the active job and grain output, without non-cattle herd outputs
    // whose production seasons this trade fixture does not provide.
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods[0];
    method.annual_output.retain(|good, _| good == "oats");
    method.made_by.retain(|good, _| good == "oats");
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood"]);
    only_workers(&mut place, PEASANT, 1);
    let farm = farm_workers(&rules, &mut place, PEASANT, 1);
    // The saved job must belong to an active method for the cell-aware roster.
    place.buildings[farm].method_levels[0] = 1;
    sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].levels = 1;
    // The peasants' store is empty, so it has room for the wage whatever the day's eating and payday leave of its people.
    place.pops[PEASANT].stock.fill(0);
    for pop in [PEASANT, CLERGY, THIRD] {
        place.pops[pop].stock[wood(&rules)] = 2;
    }
    for pop in [CLERGY, THIRD] {
        spare(&rules, &mut place, pop, "oats", 5);
    }
    prepare_test_people(&mut place);
    let state = state_of(place);
    (rules, state)
}
