//! Farms with animals, and what lies open of their feed (CK-886, CK-887).

use crate::stored_feed::stores::{Used, reserve};
use crate::{PlaceState, Rules};
use ck_economy::food_plan::GrainPlace;
use ck_economy::stored_feed::Eater;

/// Feeds these groups out of all that lies in the place but its grain, when `left` of their heads are still there.
pub fn serve(
    rules: &Rules,
    place: &mut PlaceState,
    eaters: Vec<Eater>,
    left: impl Fn(&Eater) -> u64,
) -> Used {
    let view = place.clone();
    let free = |at, pop: usize, good: usize| match at {
        GrainPlace::Store => view.pops[pop].stock[good],
        GrainPlace::Share(building) => {
            let building = &view.buildings[building];
            let accounts = building.storehouse_accounts.as_ref();
            accounts.map_or(building.stock[good], |accounts| accounts.communal[good])
        }
        GrainPlace::Account(building) => {
            let accounts = view.buildings[building].storehouse_accounts.as_ref();
            accounts.map_or(0, |accounts| accounts.pops[pop][good])
        }
    };
    let prices = place.prices_milli.clone();
    let feed = reserve(rules, &view, eaters, &prices, &free, false).unwrap();
    let take = |place: &mut PlaceState, building: usize, good: usize, units: u64| {
        place.buildings[building].stock[good] -= units;
        Ok(())
    };
    let feed = feed.expect("there is feed");
    feed.eat(rules, place, |_, eater| left(eater), take)
        .unwrap()
}
