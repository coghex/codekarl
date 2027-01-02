//! Homes that eat eels alone, and the farms that hold them (CK-810, CK-925).

use crate::food_lots::PlaceFood;
use crate::{PlaceState, Rules};

/// A place whose homes have all they need of food in their opened stores.
pub fn eaters(rules: &Rules, food: usize, pops: usize) -> PlaceState {
    let mut place = ck_economy::fixtures::place(rules, pops);
    for pop in 0..pops {
        place.pops[pop].kind = "peasant".into();
        lacks(rules, &mut place, pop, food, 0);
    }
    place
}

/// Opens so much food that a home still counts on exactly `kcal` more.
pub fn lacks(rules: &Rules, place: &mut PlaceState, pop: usize, food: usize, kcal: u64) {
    let (target, _) = crate::food_total(rules, place, pop).unwrap();
    place.pops[pop].consumption.pantry_kcal[food] = u64::try_from(target).unwrap() - kcal;
}

pub fn read(rules: &Rules, place: &PlaceState) -> PlaceFood {
    PlaceFood::now(rules, place, &place.prices_milli, None).unwrap()
}
