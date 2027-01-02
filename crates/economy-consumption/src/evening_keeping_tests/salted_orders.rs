//! What a place wants of salted meat is saved with it, and supper goes by it (CK-835).

use super::*;
use ck_economy::fixtures;
use ck_economy::fixtures::evening_keeping::{farm, rules};

/// The mark of the saved state with the orders in it, as it lies in the bytes.
const MARK: [u8; 4] = 0x434b_3832_u32.to_le_bytes();

/// Two farms with a salter and pork, in a place that wants `orders` pounds and has nine.
fn place(rules: &Rules, orders: u128) -> PlaceState {
    let store = [("pork", 400), ("sea_salt", 100), ("hardwood", 100)];
    let mut place = farm(rules, &[("meat_salting", 1)], 1, &store);
    let second = swap_tests::add_building(rules, &mut place, "farm", 1);
    swap_tests::own(&mut place, second, 0, 1);
    place.buildings[second] = place.buildings[0].clone();
    tests::prepare_test_people(&mut place);
    // The home has salt for its table and its year of wood, so that it leaves the farms' for the barrels.
    for (id, units) in [("sea_salt", 50), ("hardwood", 100_000), ("salted_meat", 9)] {
        place.pops[0].stock[fixtures::good(rules, id)] = units;
    }
    place.salted_meat_orders = orders;
    place
}

/// Everyone lives on oats, and there is room for all that is salted.
fn pork() -> Rules {
    let mut rules = rules("oats", 0);
    let salted = fixtures::good(&rules, "salted_meat");
    rules.goods[salted].stacked_outside = true;
    rules
}

#[test]
fn the_orders_are_part_of_the_saved_state() {
    let rules = pork();
    let bytes = [0, 1428, u128::MAX].map(|orders| {
        let state = fixtures::world(vec![place(&rules, orders)]);
        let bytes = state.to_bytes().unwrap();
        let loaded = EconomyState::from_bytes(&bytes).unwrap();
        assert_eq!(loaded.places[0].salted_meat_orders, orders);
        assert_eq!(loaded.to_bytes().unwrap(), bytes);
        bytes
    });
    // The digest of a trace is taken of these bytes.
    assert!(bytes[0] != bytes[1] && bytes[1] != bytes[2]);
    // A state of the schema before is refused.
    let mut old = bytes[1].clone();
    let at = old.windows(4).position(|part| part == MARK).unwrap();
    old[at] ^= 1;
    EconomyState::from_bytes(&old).unwrap_err();
}
