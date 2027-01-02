//! Movement assets.

use std::collections::BTreeSet;

use super::DataError;
use super::PlaceState;
use super::daily_production;
use super::daily_production::JobDays;
use super::missing_data;
use super::resolve_owner_shares_for;
use super::scaled_share;
pub use crate::state_records::moves::PlannedLevels;
pub use crate::state_records::moves::PlannedMove;
pub use crate::state_records::moves::PlannedSource;

/// Moves the wages owed to those who leave a pop along with them.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn transfer_wage_claims(
    place: &mut PlaceState,
    source: usize,
    destination: Option<usize>,
    moved: u64,
    size: u64,
) -> Result<(), DataError> {
    let source_slot = u32::try_from(source)
        .map_err(|_| missing_data("movement.claim".into(), "source slot exceeds u32"))?;
    let destination_slot = destination
        .map(u32::try_from)
        .transpose()
        .map_err(|_| missing_data("movement.claim".into(), "destination slot exceeds u32"))?;
    let mut ownership = place.buildings.clone();
    for index in 0..place.buildings.len() {
        let building = &place.buildings[index];
        if !building.wage_arrears.contains_key(&source_slot)
            && !building.wage_current.contains_key(&source_slot)
        {
            continue;
        }
        let destination_owns = if let Some(pop) = destination {
            resolve_owner_shares_for(&place.pops, &mut ownership, index)?
                .get(pop)
                .copied()
                .unwrap_or(0)
                > 0
        } else {
            false
        };
        let building = &mut place.buildings[index];
        let mut claims_moved = 0_u64;
        for claims in [&mut building.wage_arrears, &mut building.wage_current] {
            let Some(amount) = claims.get(&source_slot).copied() else {
                continue;
            };
            let share = scaled_share(amount, moved, size)?;
            claims_moved = claims_moved
                .checked_add(share)
                .ok_or_else(|| missing_data("movement.claim".into(), "claims overflow"))?;
            if share == amount {
                claims.remove(&source_slot);
            } else {
                claims.insert(source_slot, amount - share);
            }
            if let Some(slot) = destination_slot.filter(|_| !destination_owns && share > 0) {
                let entry = claims.entry(slot).or_default();
                *entry = entry.checked_add(share).ok_or_else(|| {
                    missing_data("movement.claim".into(), "destination claim overflow")
                })?;
            }
        }
        // What the home has drawn of its pay goes with its claims (CK-796).
        let heir = destination_slot.filter(|_| !destination_owns);
        let worked = &place.trade.worked_days_millionths;
        crate::workers_part::claims_moved(
            building,
            worked,
            index,
            (source_slot, heir),
            claims_moved,
        )
        .ok_or_else(|| missing_data("movement.claim".into(), "worth drawn overflow"))?;
    }
    Ok(())
}

fn days_fail() -> DataError {
    missing_data(
        "movement.worked_days".into(),
        "invalid slot or arithmetic of worked days",
    )
}

/// Takes the days worked this month by the pop in a slot off the place's books.
fn take_worked_days(place: &mut PlaceState, slot: u32) -> JobDays {
    let worked = &mut place.trade.worked_days_millionths;
    let (days, others) = std::mem::take(worked)
        .into_iter()
        .partition(|((_, pop, _), _)| *pop == slot);
    *worked = others;
    days
}

/// Everyone is about to leave a pop to work elsewhere. The days they worked this month end, as at a death, and so does the worth they drew
/// against them, by the measure of a saved claim that leaves the place. The rest of that worth is left to go with their saved claims.
///
/// # Errors
/// Returns an error for a pop or a building that does not exist, or if a sum overflows.
pub fn end_worked_days(place: &mut PlaceState, pop: usize) -> Result<(), DataError> {
    let slot = u32::try_from(pop).map_err(|_| days_fail())?;
    let days = take_worked_days(place, slot);
    let buildings: BTreeSet<u32> = days.keys().map(|(building, _, _)| *building).collect();
    for building in buildings {
        let index = usize::try_from(building).map_err(|_| days_fail())?;
        let building = place.buildings.get_mut(index).ok_or_else(days_fail)?;
        if !building.workers_part.drawn.contains_key(&slot) {
            continue;
        }
        let month_days = building.workers_part.month_days.into();
        let offers = &building.wage_offers;
        let earned = daily_production::worked_pay(&days, offers, index, pop, month_days)
            .ok_or_else(days_fail)?;
        let left = &place.trade.worked_days_millionths;
        crate::workers_part::claims_moved(building, left, index, (slot, None), earned)
            .ok_or_else(days_fail)?;
    }
    Ok(())
}

/// The last person of a pop goes to `destination`, or to another place if there is none. The days they worked and all the worth they drew
/// go where [`transfer_wage_claims`], which comes next, takes their claims.
pub(super) fn transfer_last_work(
    place: &mut PlaceState,
    source: usize,
    destination: Option<usize>,
) -> Result<(), DataError> {
    let slot = u32::try_from(source).map_err(|_| days_fail())?;
    let days = take_worked_days(place, slot);
    let mut ownership = place.buildings.clone();
    for index in 0..place.buildings.len() {
        let building = u32::try_from(index).map_err(|_| days_fail())?;
        let mut rows = days.iter().filter(|(row, _)| row.0 == building).peekable();
        let drawn = place.buildings[index].workers_part.drawn.remove(&slot);
        let (Some(pop), true) = (destination, drawn.is_some() || rows.peek().is_some()) else {
            continue;
        };
        if resolve_owner_shares_for(&place.pops, &mut ownership, index)?.get(pop) != Some(&0) {
            continue;
        }
        let heir = u32::try_from(pop).map_err(|_| days_fail())?;
        if let Some(drawn) = drawn {
            let total = place.buildings[index].workers_part.drawn.entry(heir);
            let total = total.or_default();
            *total = total.checked_add(drawn).ok_or_else(days_fail)?;
        }
        for ((_, _, job), &amount) in rows {
            let worked = &mut place.trade.worked_days_millionths;
            let total = worked.entry((building, heir, job.clone())).or_default();
            // The load check takes no longer row.
            *total = total
                .checked_add(amount)
                .filter(|&total| total <= crate::trade_data::MOST_DAYS_AWAY * 1_000_000)
                .ok_or_else(days_fail)?;
        }
    }
    Ok(())
}
