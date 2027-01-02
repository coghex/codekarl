//! Free forest and bog beyond a place's own land, for levels that cut wood or turf (CK-734).
//!
//! A level fills its cells from the place's own ground first and then from the nearest unowned cells
//! on the same piece of land. The farther a cell, the less the level makes of it.

use std::collections::BTreeSet;

use super::{OreClaim, OreReach, OutsideCell, SavedOreClaim, distance_beyond};
pub use crate::state_records::land::CutGround;
pub use crate::state_records::land::CutMap;
pub use crate::state_records::land::OutsideGround;
pub use crate::state_records::land::OutsideReach;
pub use crate::state_records::land::WHOLE_CELL_PM;

/// The cells of land that no place owns within `limit_m` of the edge of this place's land and reached without a boat, each with its
/// distance from the place in metres.
#[must_use]
pub fn free_land_at(reach: &OreReach, limit_m: u32) -> Vec<(usize, u32)> {
    let Some(piece) = reach.piece else {
        return Vec::new();
    };
    let (grid, site) = (&reach.grid, reach.site);
    let limit = u128::from(site.catchment_metres) + u128::from(limit_m);
    let mut cells = Vec::new();
    grid.scan(site, u128::from(limit_m), |index, x, y| {
        if grid.unowned_land[index] && grid.cut.pieces.get(index) == Some(&piece) {
            let (dx, dy) = (x - i64::from(site.x), y - i64::from(site.y));
            let metres = distance_beyond(dx, dy, site.row_scale, 0, limit);
            cells.extend(metres.map(|metres| (index, metres)));
        }
    });
    cells
}

/// Plan up to `count` levels of `need` cells each: own whole cells while `own_fits` holds for all the plan's
/// own cells together, then the next of `nearest`. Stops before the first level that cannot be filled.
#[must_use]
pub fn plan_cuts(
    need: u64,
    count: u64,
    own_fits: impl Fn(u64) -> bool,
    mut nearest: impl Iterator<Item = OutsideCell>,
) -> Vec<OreClaim> {
    let mut claims = Vec::new();
    let mut own_taken = 0_u64;
    for _ in 0..count {
        let own = (1..=need)
            .rev()
            .find(|&own| own_fits(own_taken.saturating_add(own)))
            .unwrap_or(0);
        let Ok(missing) = usize::try_from(need - own) else {
            break;
        };
        // `take(0)` asks the iterator for nothing, so a level on own ground never searches the map.
        let mut cells: Vec<_> = nearest.by_ref().take(missing).collect();
        if cells.len() < missing {
            break;
        }
        cells.sort_unstable_by_key(|cell| cell.index);
        own_taken = own_taken.saturating_add(own);
        claims.push(OreClaim {
            local_pm: own * u64::from(WHOLE_CELL_PM),
            cells,
        });
    }
    claims
}

/// Rebuild one written claim of a move's level of `need` cells, or name the rule it breaks. A move takes no ground across
/// the water.
///
/// # Errors
/// Returns the failed rule.
pub fn check_cut(
    claim: &SavedOreClaim,
    need: u64,
    place: &OreReach,
    ground: CutGround,
    reach: OutsideReach,
) -> Result<OreClaim, &'static str> {
    if check_amounts(claim, need)? > 0 && crate::ore_claims::across_water::own_across(place, ground)
    {
        return Err("a move onto own ground across the water");
    }
    let cells = claim
        .cells
        .iter()
        .map(|&index| place.free_cell(usize::try_from(index).ok()?, ground, reach))
        .collect::<Option<Vec<_>>>()
        .ok_or("outside cell is not free ground for the place")?;
    Ok(OreClaim {
        local_pm: claim.local_pm,
        cells,
    })
}

/// The own cells of a written claim that makes exactly a level of `need` cells, or the rule it breaks.
pub(super) fn check_amounts(claim: &SavedOreClaim, need: u64) -> Result<u64, &'static str> {
    let whole = u64::from(WHOLE_CELL_PM);
    if !claim.cells.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err("outside cells are not sorted and unique");
    }
    if !claim.local_pm.is_multiple_of(whole) {
        return Err("own amount is not in whole cells");
    }
    let own = claim.local_pm / whole;
    let outside = u64::try_from(claim.cells.len()).map_err(|_| "claim overflows")?;
    if own.checked_add(outside) != Some(need) {
        return Err("claim does not make exactly the level's cells");
    }
    Ok(own)
}

/// Rebuild the entries of a pending move into `count` levels, or name the rule they break.
/// It does not ask who holds the cells: the 1st of the month settles that.
///
/// # Errors
/// Returns the failed rule.
pub fn check_cut_plan(
    claims: &[SavedOreClaim],
    count: usize,
    need: u64,
    place: &OreReach,
    ground: CutGround,
    reach: OutsideReach,
) -> Result<Vec<OreClaim>, &'static str> {
    if claims.len() != count {
        return Err("claim count does not match destinations");
    }
    if claims.iter().all(|claim| claim.cells.is_empty()) {
        return Err("no destination of the plan takes a free cell");
    }
    let mut seen = BTreeSet::new();
    if !claims
        .iter()
        .flat_map(|claim| &claim.cells)
        .all(|cell| seen.insert(*cell))
    {
        return Err("repeated cell in plan");
    }
    claims
        .iter()
        .map(|claim| check_cut(claim, need, place, ground, reach))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
