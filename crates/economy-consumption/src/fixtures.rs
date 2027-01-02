//! The fixture places and rules of the economy's own tests (CK-391, CK-433), shared with the application's tests of what reads them: a
//! place of up to three pops with the shipped prices and a diet that gives each a target for oats, barley, fish and honey, helpers that
//! set a pop's spare or lack against its real target, and the trade world of a trader and a destination. Hidden from the documentation:
//! it is for tests, the economy's own and the application's.

#![expect(
    missing_docs,
    clippy::must_use_candidate,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

pub mod boat_camp;
pub mod bone_boiling;
pub mod dairy;
pub mod evening_keeping;
pub mod expeditions;
pub mod food_homes;
pub mod food_lots;
pub mod fresh_food;
pub mod fuel_homes;
pub mod fuel_stacks;
pub mod hearths;
pub mod home_stores;
pub mod manure_days;
pub mod mends;
pub mod mill_days;
pub mod nobles;
pub mod open_feed;
pub mod soap_boilers;
pub mod supply_support;
pub mod teams;
pub mod workers_farm;

use crate::food_targets::live_pop_target_units;
use crate::{Employment, PlaceState, Rules};
use ck_economy::fixtures::CLERGY;
use ck_economy::fixtures::PEASANT;
use ck_economy::fixtures::good;
use ck_economy::fixtures::place;
use ck_economy::fixtures::set_price;
use ck_economy::{Vehicle, fuel};
use ck_economy_production::fixtures::building_wants;

pub fn target(rules: &Rules, place: &PlaceState, pop: usize, id: &str) -> u64 {
    u64::try_from(live_pop_target_units(rules, place, pop, good(rules, id)).unwrap()).unwrap()
}

/// Sets a pop's store so it holds `spare` above its target of a good.
pub fn spare(rules: &Rules, place: &mut PlaceState, pop: usize, id: &str, units: u64) {
    place.pops[pop].stock[good(rules, id)] = target(rules, place, pop, id) + units;
}

/// Sets a pop's store so it lacks `units` of its target of a good.
pub fn want(rules: &Rules, place: &mut PlaceState, pop: usize, id: &str, units: u64) {
    let goal = target(rules, place, pop, id);
    assert!(
        goal >= units,
        "{id}: target {goal} is below the want {units}"
    );
    place.pops[pop].stock[good(rules, id)] = goal - units;
}

/// Puts every good a case did not set at each pop's target, so it is neither spare nor wanted.
pub fn settle_the_rest(rules: &Rules, place: &mut PlaceState, set: &[&str]) {
    let fuel_is_set = rules
        .goods
        .iter()
        .any(|item| item.category_supplied("fuel", 1) > 0 && set.contains(&item.id.as_str()));
    for pop in 0..place.pops.len() {
        place.pops[pop].clothing_state.balance_tenths =
            ck_economy::internal::consumption::food_rules::daily_need(&place.pops[pop].cells)
                .unwrap()
                * 365;
        for item in &rules.goods {
            if !set.contains(&item.id.as_str()) {
                place.pops[pop].stock[good(rules, &item.id)] = target(rules, place, pop, &item.id);
            }
        }
        if !fuel_is_set {
            let heat = fuel::fuel_year_target(rules, place, &place.pops[pop]).unwrap();
            let (index, supply) = rules
                .goods
                .iter()
                .enumerate()
                .map(|(i, good)| (i, good.category_supplied("fuel", 1)))
                .max_by_key(|(_, supply)| *supply)
                .unwrap();
            if supply > 0 {
                place.pops[pop].stock[index] = u64::try_from(heat / supply).unwrap();
                place.pops[pop].consumption.hearth_milli = u64::try_from(heat % supply).unwrap();
            }
        }
    }
}

/// A home place whose peasant wants `fish` fish and holds `barley` barley spare, nothing else lacking. Its prices are one.
pub fn home_place(rules: &Rules, id: &str, fish: u64, barley: u64) -> PlaceState {
    home_place_for_good(rules, id, "white_fish", fish, barley)
}

/// A trade home using a specified wanted good, with barley to offer.
pub fn home_place_for_good(
    rules: &Rules,
    id: &str,
    good_id: &str,
    wanted: u64,
    barley: u64,
) -> PlaceState {
    let mut home = place(rules, 3);
    // The peasant has a free vehicle of the first kind the case's rules hold (the ox-cart in the common rules).
    if !rules.vehicles.is_empty() {
        home.trade
            .vehicles
            .push(Vehicle::given(rules, (1, 0, PEASANT), |_| true).unwrap());
    }
    id.clone_into(&mut home.id);
    for item in ["oats", "barley"] {
        set_price(rules, &mut home, item, 1);
    }
    // Home is short of fish and dearer for it than the destination, so a trip that brings fish for barley gains.
    set_price(rules, &mut home, good_id, 4);
    settle_the_rest(rules, &mut home, &[]);
    want(rules, &mut home, PEASANT, good_id, wanted);
    spare(rules, &mut home, PEASANT, "barley", barley);
    home
}

/// A destination whose monks have `fish` fish to spare and want `barley` barley.
pub fn dest_place(rules: &Rules, id: &str, fish: u64, barley: u64) -> PlaceState {
    dest_place_for_good(rules, id, "white_fish", fish, barley)
}

/// A trade destination offering a specified good and wanting barley.
pub fn dest_place_for_good(
    rules: &Rules,
    id: &str,
    good_id: &str,
    offered: u64,
    barley: u64,
) -> PlaceState {
    let mut dest = place(rules, 3);
    id.clone_into(&mut dest.id);
    for item in ["oats", "barley", good_id] {
        set_price(rules, &mut dest, item, 1);
    }
    settle_the_rest(rules, &mut dest, &[]);
    spare(rules, &mut dest, CLERGY, good_id, offered);
    want(rules, &mut dest, CLERGY, "barley", barley);
    dest
}

/// A smithy of one level with a full year of everything it wants, owned by this household (CK-802).
#[cfg(any(test, feature = "test-fixtures"))]
pub fn full_smithy(rules: &Rules, place: &mut PlaceState, pop: usize) -> usize {
    let mut smithy =
        ck_economy::craft_workshop(rules, place.pops.len(), "smithy", 1, Some("isles".into()))
            .unwrap();
    smithy.opening_owner = Some(u32::try_from(pop).unwrap());
    place.buildings.push(smithy);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    let shop = place.buildings.len() - 1;
    for _ in 0..8 {
        let wants = building_wants(rules, place, shop).wants;
        for (held, want) in place.buildings[shop].stock.iter_mut().zip(wants) {
            *held += want;
        }
    }
    shop
}
