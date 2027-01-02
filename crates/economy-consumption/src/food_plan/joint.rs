//! What may leave a stock that several homes own (CK-895).
//!
//! Each owner has its part of it only until the stock is divided again, and then what is left is divided anew by the shares. So a unit that
//! one of them gives away takes something from the others too. It may go only if the next division still gives every owner what it needs there.

use super::{GrainPlace, GrainSource, home::fail};
use crate::{
    DataError, PlaceState, Rules,
    food_lots::FoodLots,
    ownership_shares::{may_leave, single_owner_index, wide_shares},
};

/// The owners of every building by their shares, where a building has several. None for one owner and for an abandoned building.
pub(super) fn joint_owners(place: &PlaceState) -> Result<Vec<Option<Vec<u64>>>, DataError> {
    let owners = crate::ownership_shares::owner_shares_readonly_all(place)?;
    let several = |(shares, abandoned): (Vec<u64>, bool)| {
        let joint = !abandoned && single_owner_index(&shares).is_none();
        joint.then_some(shares)
    };
    Ok(owners.into_iter().map(several).collect())
}

fn sum(mut rows: impl Iterator<Item = u64>) -> Result<u64, DataError> {
    rows.try_fold(0, u64::checked_add).ok_or_else(fail)
}

/// What each owner has to keep of its lot in a joint stock, the least that lets the next division give everyone what it needs: its share of the
/// smallest stock in which all of them still find that. What another owner gives away in the meantime does not change it.
fn stays(lots: &[u64], shares: &[u64], needs: &[(usize, u64)]) -> Result<Vec<u64>, DataError> {
    let there = sum(lots.iter().copied())?;
    let wanted = there.checked_sub(sum(needs.iter().map(|row| row.1))?);
    let least = there - may_leave(there, shares, needs, wanted.ok_or_else(fail)?)?;
    let parts = wide_shares(least.into(), shares).map_err(|_| fail())?;
    let mut kept = Vec::with_capacity(lots.len());
    for (&lot, part) in lots.iter().zip(parts) {
        kept.push(lot.min(u64::try_from(part).map_err(|_| fail())?));
    }
    // A share may have a unit more of the smaller stock than of the larger one. Then another owner keeps that one.
    let mut more = least - sum(kept.iter().copied())?;
    for (kept, &lot) in kept.iter_mut().zip(lots) {
        let units = more.min(lot - *kept);
        *kept += units;
        more -= units;
    }
    Ok(kept)
}

/// What a home has to keep of its lot in a joint stock, when its own plan `needs` so many units of it, and how many of those that are for its
/// `last_resort` it may give for food without taking any from what the other owners need. At most one owner can give any: what the others
/// need stays as it is, so whoever needs the largest stock of all decides.
pub(super) fn kept_in(
    rules: &Rules,
    place: &PlaceState,
    lots: &FoodLots,
    (pop, building, good): (usize, usize, usize),
    shares: &[u64],
    (needs, last_resort): (u64, u64),
) -> Result<(u64, u64), DataError> {
    let owners = 0..shares.len();
    let all: Vec<u64> = owners.map(|owner| lots.of(building, owner, good)).collect();
    let mut rows = Vec::new();
    for (owner, &lot) in all.iter().enumerate().filter(|(_, lot)| **lot > 0) {
        if owner == pop {
            continue;
        }
        let source = GrainSource {
            pop: owner,
            at: GrainPlace::Share(building),
            good,
        };
        if let Some(plan) =
            crate::food_plan::home::plan_that_keeps(rules, place, owner, lots, None)?
        {
            let need = lot
                .checked_sub(crate::food_plan::home::free_at(&plan, source)?)
                .ok_or_else(fail)?;
            if need > 0 {
                rows.push((owner, need));
            }
        }
    }
    kept_beside(&all, shares, rows, pop, (needs, last_resort))
}

/// The same with the other owners' `needs`.
fn kept_beside(
    lots: &[u64],
    shares: &[u64],
    mut needs: Vec<(usize, u64)>,
    pop: usize,
    (own, last_resort): (u64, u64),
) -> Result<(u64, u64), DataError> {
    let promised = own.checked_sub(last_resort).ok_or_else(fail)?;
    let row = needs.len();
    needs.push((pop, promised));
    let less = stays(lots, shares, &needs[..row + usize::from(promised > 0)])?;
    needs[row].1 = own;
    let kept = stays(lots, shares, &needs[..row + usize::from(own > 0)])?;
    let all = sum(kept.iter().copied())?.saturating_sub(sum(less.iter().copied())?);
    let (kept, less) = (kept[pop], less[pop]);
    Ok((kept, last_resort.min(kept.saturating_sub(less)).min(all)))
}

#[cfg(test)]
#[path = "joint_tests.rs"]
mod tests;
