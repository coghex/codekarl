//! Opened feed that goes along with what is moved.

use crate::core_errors::DataError;
use crate::rules_data::Rules;
use crate::state_records::herds::{Holder, OpenFeed, fail};

/// Opened feed follows the people who move, as opened food does: `people` of the `size` in the home `from` take their part of `theirs`,
/// what the home had open before anybody left, and of what lies open in its accounts into the home `to`. What they take is taken off
/// `theirs`. What the new home has no room for stays, as whole goods do. This goes before the whole goods, which find only the room that it
/// leaves. A home's part of what its buildings have open stays there, as its part of their stock does.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn follow(
    rules: &Rules,
    places: &mut [crate::PlaceState],
    [from, to]: [(usize, usize); 2],
    theirs: &mut OpenFeed,
    people: u64,
    size: u64,
) -> Result<(), DataError> {
    if size == 0 {
        return Err(fail());
    }
    let key = Holder::Account(u32::try_from(from.1).map_err(|_| fail())?);
    let old = &places[from.0];
    let in_account = |building: &crate::BuildingState| {
        let open = &building.recipe_state.open_feed;
        open.contains_key(&key)
    };
    if old.pops[from.1].consumption.open_feed.is_empty() && !old.buildings.iter().any(in_account) {
        return Ok(());
    }
    let home = &places[to.0].pops[to.1];
    let mut room = crate::HomeSize::of(rules, home)?.free_ml(rules, &home.stock)?;
    let mut new = home.consumption.open_feed.clone();
    let old = &mut places[from.0].pops[from.1].consumption.open_feed;
    old.give(rules, &mut new, theirs, (people, size), &mut room)?;
    for building in &mut places[from.0].buildings {
        let open = &mut building.recipe_state.open_feed;
        if let Some(feed) = open.get_mut(&key) {
            let mut all = feed.clone();
            feed.give(rules, &mut new, &mut all, (people, size), &mut room)?;
            open.retain(|_, feed| !feed.is_empty());
        }
    }
    places[to.0].pops[to.1].consumption.open_feed = new;
    Ok(())
}

/// Whether a pop has opened feed in a building, of its account or as an owner.
pub(crate) fn has_open(building: &crate::BuildingState, pop: usize) -> bool {
    let mut open = building.recipe_state.open_feed.keys();
    open.any(|holder| holder.pop() as usize == pop)
}

/// What a pop with nobody left had open is lost. It had been opened, and so was no stock any more.
pub fn throw_away(place: &mut crate::PlaceState, pop: usize) {
    if let Some(pop) = place.pops.get_mut(pop) {
        pop.consumption.open_feed = OpenFeed::default();
    }
    for building in &mut place.buildings {
        let open = &mut building.recipe_state.open_feed;
        open.retain(|holder, _| holder.pop() as usize != pop);
    }
}
