//! Farms with cattle that are offered and bought.

use crate::swap::run_daily_swaps;
use ck_economy::contracts::ContractBook;
use ck_economy::fixtures::{THIRD, capacity, cattle_farm, herd_rules, place, set_price};
use ck_economy::{
    EconomyState, OpeningPeasantReservations, PlaceState, Rules, SupperState, TradeCounters, Waters,
};
use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};
use std::collections::BTreeMap;

/// One buyer (THIRD, with a day's capacity) of a cow for 24 bushels (cattle 24, oats 1) from the seller herd's owners, who want oats.
#[must_use]
pub fn cattle_case(seller_head: u64, seller_owners: &[(usize, u64)]) -> (Rules, PlaceState, usize) {
    let mut rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "cattle", 24);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats"]);
    spare(&rules, &mut place, THIRD, "oats", 1000);
    for &(pop, _) in seller_owners {
        want(&rules, &mut place, pop, "oats", 100);
        // An offered animal cannot fund its own payment order.
        spare(&rules, &mut place, pop, "honey", 1000);
    }
    capacity(&mut rules, &mut place, THIRD, 100_000_000);
    let seller = cattle_farm(&rules, &mut place, seller_head, seller_owners);
    (rules, place, seller)
}

pub fn exchange(rules: &Rules, place: &mut PlaceState) {
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place.clone()],
        trade: TradeCounters::default(),
    };
    run_daily_swaps(rules, &mut state).unwrap();
    *place = state.places.remove(0);
}
