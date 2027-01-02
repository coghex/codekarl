//! Opened feed that goes along with what is moved.

use crate::core_errors::DataError;
use crate::rules_data::Rules;
use crate::state_records::herds::{Holder, OpenFeed, OpenHere, fail};
use std::collections::BTreeMap;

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
#[inline]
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

/// A day's loss of the opened feed of a building, whoever it belongs to.
///
/// # Errors
/// Returns an error for a good without a valid loss or an overflow.
pub fn spoil_all(
    feeds: &mut OpenHere,
    rate: impl Fn(usize) -> Result<u32, DataError>,
) -> Result<(), DataError> {
    for feed in feeds.values_mut() {
        feed.spoil(&rate)?;
    }
    feeds.retain(|_, feed| !feed.is_empty());
    Ok(())
}

/// Whether the opened feed of a building can have been left by feedings at a place with `pops` homes: less than a unit of each good, of an
/// owner or in an account of a storehouse.
#[must_use]
pub fn valid_in(rules: &Rules, pops: usize, building: &crate::BuildingState) -> bool {
    let accounts = building.storehouse_accounts.as_ref();
    let accounts = accounts.map_or(0, |accounts| accounts.pops.len());
    building
        .recipe_state
        .open_feed
        .iter()
        .all(|(holder, feed)| {
            let here = match holder {
                Holder::Share(_) => pops,
                Holder::Account(_) => accounts.min(pops),
            };
            (holder.pop() as usize) < here
                && !feed.is_empty()
                && feed.valid(rules, |unit| unit.checked_sub(1))
        })
}

/// What the owners of a building have left of `free` units of a good, divided by their `shares` as if no animal had eaten of it.
///
/// # Errors
/// Returns an error for an owner that is not among the shares, or shares that do not add up.
pub fn left_of(
    fed: Option<&BTreeMap<u32, u64>>,
    free: u128,
    shares: &[u64],
) -> Result<Vec<u128>, &'static str> {
    let Some(fed) = fed else {
        return crate::ownership_shares::wide_shares(free, shares);
    };
    let all = fed.values().map(|&units| u128::from(units)).sum::<u128>() + free;
    let mut parts = crate::ownership_shares::wide_shares(all, shares)?;
    let mut lack = 0;
    for (&pop, &units) in fed {
        let part = parts.get_mut(pop as usize).ok_or("unknown owner")?;
        lack += u128::from(units).saturating_sub(*part);
        *part = part.saturating_sub(units.into());
    }
    // Where less is free than when the animals were fed, what an owner had too much of comes out of the largest parts.
    while lack > 0 {
        let most = parts.iter_mut().max().filter(|part| **part > 0);
        let most = most.ok_or("more was fed than there was")?;
        let units = lack.min(*most);
        *most -= units;
        lack -= units;
    }
    Ok(parts)
}
