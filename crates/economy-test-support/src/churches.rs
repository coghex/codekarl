//! Homes of chosen sizes, buildings that they own, and a church of monks with tallow.

use ck_economy::fixtures::{add_building, good, place};
use ck_economy::{PlaceState, Rules, StorageIdentity, population::Population};

/// Gives a home this many workers and dependents, whose ages are not known.
pub fn people(place: &mut PlaceState, pop: usize, workers: u64, dependents: u64) {
    let local = &mut place.pops[pop];
    local.workers = workers;
    local.dependents = dependents;
    local.cells = Population::default();
}

/// A place of so many homes of one worker.
#[must_use]
pub fn homes(rules: &Rules, count: usize) -> PlaceState {
    let mut place = place(rules, count);
    for p in 0..count {
        people(&mut place, p, 1, 0);
    }
    place
}

/// Builds one building of a kind that a home owns, and returns its number.
///
/// # Panics
/// Where the home has a number too high for a saved owner.
#[expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]
pub fn owned(rules: &Rules, place: &mut PlaceState, kind: &str, pop: usize) -> usize {
    let b = add_building(rules, place, kind, 1);
    place.buildings[b].heir = Some(u32::try_from(pop).unwrap());
    if matches!(kind, "barn" | "granary") {
        place.buildings[b].storage = Some(StorageIdentity {
            owner_type: "peasant".into(),
        });
    }
    b
}

/// This many monks with a monastery that holds this much tallow, on days without cold.
#[must_use]
pub fn church(rules: &Rules, monks: u64, tallow: u64) -> (PlaceState, usize) {
    let mut place = homes(rules, 1);
    people(&mut place, 0, monks, 0);
    place.pops[0].kind = "clergy".into();
    place.pops[0].stock.fill(0);
    place.dh_months.fill(0);
    let b = owned(rules, &mut place, "monastery", 0);
    place.buildings[b].stock[good(rules, "tallow")] = tallow;
    (place, b)
}
