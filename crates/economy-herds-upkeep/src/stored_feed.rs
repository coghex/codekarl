//! Stored feed for the animals that grazing leaves hungry (CK-887).
//!
//! After the day's grass each group may eat straw and husks, then hay, and last the oats that no home needs for its people. Only stock that
//! is free for any use is offered, and only as it lies in the stores when the animals are fed. What is opened and not eaten stays as feed
//! where it lies.

pub(crate) mod ration;

pub use crate::herd_rules::AnimalFeed;
pub use crate::herd_rules::Table;
pub(crate) use crate::ledger_ops::open_feed::left_of;
pub use crate::ledger_ops::open_feed::spoil_all;
pub use crate::ledger_ops::open_feed::valid_in;
pub use crate::state_records::herds::Holder;
pub use crate::state_records::herds::OpenFeed;
pub use crate::state_records::herds::OpenHere;
pub use crate::state_records::herds::{Eater, Home};

/// What each owner of a building has of `free` units of a good there, by their `shares`. What animals ate this noon comes off the part of
/// their owner alone.
///
/// # Errors
/// Names what does not fit.
pub fn parts_of(
    building: &crate::BuildingState,
    good: usize,
    free: u128,
    shares: &[u64],
) -> Result<Vec<u128>, &'static str> {
    let fed = &building.recipe_state.fed_units;
    let fed = u32::try_from(good).ok().and_then(|good| fed.get(&good));
    left_of(fed, free, shares)
}

/// The noon is over: the next day divides what there is anew.
pub fn forget(place: &mut crate::PlaceState) {
    for building in &mut place.buildings {
        building.recipe_state.fed_units.clear();
    }
}
