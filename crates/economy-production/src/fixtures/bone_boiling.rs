//! Places and rules that the tests of more than one crate share (from `bone_boiling.rs`).

pub use ck_economy::fixtures::bone_boiling::*;

use crate::fuel::after_homes;
use ck_economy::contracts::ContractBook;
use ck_economy::{PlaceState, Rules, contracts};

/// The morning's answer for the farm's work and look, with what the open estates of `book` lock.
pub fn asked_in_the_morning(rules: &Rules, place: &mut PlaceState, book: &ContractBook) {
    let locks = contracts::PlaceEstateLocks::snapshot(place, book).unwrap();
    let prices = place.prices_milli.clone();
    let asked = after_homes::to_ask(rules, place, &vec![true; place.buildings.len()]);
    after_homes::ask_in_the_morning(rules, place, &asked, &locks, 768, &prices).unwrap();
}

/// What the farm's look of the evening may burn, in thousandths by good.
pub fn for_the_look(rules: &Rules, place: &mut PlaceState, book: &ContractBook) -> Vec<u64> {
    let locks = contracts::PlaceEstateLocks::snapshot(place, book).unwrap();
    let prices = place.prices_milli.clone();
    after_homes::keep_for_the_looks(rules, place, &locks, 768, &prices).unwrap();
    let spare = after_homes::weighed(rules, place, 0, 768, &prices).unwrap();
    let left = spare
        .into_iter()
        .flat_map(|s| s.fuels)
        .map(|(_, held)| held.left);
    left.filter(|&left| left > 0).collect()
}
