//! Moves into wood and turf cutting on free ground beyond the place's land (CK-734).

use std::collections::BTreeSet;

use super::{
    BTreeMap, LandCounts, LevelRecord, Method, Rules, Usage, cells_of, planned_ore_claims,
};
use crate::ore_claims::free_ground::{self, CutGround, OutsideReach, WHOLE_CELL_PM};
use crate::ore_claims::{OreClaim, OreReach, SavedOreClaim};

/// The cells of the place's own ground a forest or bog level uses: all of its cells, or a claim's own part.
pub(super) fn own_cells(method: &Method, record: &LevelRecord) -> u64 {
    record.ore_claim.as_ref().map_or(cells_of(method), |claim| {
        claim.local_pm / u64::from(WHOLE_CELL_PM)
    })
}

/// Whether crops and herds share one budget with wood and turf, as they do wherever the rules keep herds.
pub(super) fn joint_budget(rules: &Rules) -> bool {
    rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
        .any(|method| method.herding.is_some())
}

/// Whether the place's own ground of a kind has room for `cells` more beside what its levels use.
pub(super) fn own_ground_fits(
    joint: bool,
    land: &LandCounts,
    usage: &Usage,
    terrain: &str,
    cells: u64,
) -> bool {
    let claim = crate::land_claims::TerrainClaims {
        cells: u64::from(land.land_cells.get(terrain).copied().unwrap_or(0)),
        fertility: land.fertility_pm.get(terrain).copied().unwrap_or(0),
        used_fertility: usage.by_ground.get(terrain).copied().unwrap_or(0),
        extraction_cells: usage.cells.get(terrain).copied().unwrap_or(0),
    };
    if joint {
        claim.can_extract(cells)
    } else {
        claim.extraction_cells.saturating_add(cells) <= claim.cells
    }
}

/// How levels of this method reach beyond this place's land, when they do.
pub(super) fn cutting_reach<'a>(
    rules: &Rules,
    land: &'a LandCounts,
    method: &Method,
) -> Option<(&'a OreReach, CutGround, OutsideReach)> {
    let place = land
        .ore_reach
        .as_ref()
        .filter(|place| place.cuts_beyond())?;
    let (ground, reach) = rules.outside_ground.reach_of(method)?;
    Some((place, ground, reach))
}

/// Whether a move into this method would stand on the place's own ground across the water. No move does until one can
/// take a boat (CK-740).
pub(super) fn own_ground_across(rules: &Rules, land: &LandCounts, method: &Method) -> bool {
    rules
        .outside_ground
        .reach_of(method)
        .zip(land.ore_reach.as_ref())
        .is_some_and(|((ground, _), place)| place.own_across(ground))
}

/// The cells that the sources of a move give back.
fn released_cells(sources: &[&LevelRecord]) -> BTreeSet<u32> {
    sources
        .iter()
        .filter_map(|source| source.ore_claim.as_ref())
        .flat_map(|claim| claim.cells.iter().copied())
        .collect()
}

/// Fill as many of `count` levels as the place's own ground and the free ground in its reach allow, each after the
/// ones before it. `usage` is what the place uses once the sources have given their ground back.
pub(super) fn planned_cuts(
    rules: &Rules,
    land: &LandCounts,
    usage: &Usage,
    sources: &[&LevelRecord],
    target: &Method,
    count: u64,
) -> Option<Vec<OreClaim>> {
    let (place, ground, reach) = cutting_reach(rules, land, target)?;
    let released = released_cells(sources);
    let joint = joint_budget(rules);
    let across = place.own_across(ground);
    let nearest = std::iter::once_with(|| usage.free_cells(place, ground, reach))
        .flatten()
        .copied()
        .filter(|cell| {
            u32::try_from(cell.index).is_ok_and(|index| {
                !place.holders.cells.contains_key(&index) || released.contains(&index)
            })
        });
    Some(free_ground::plan_cuts(
        cells_of(target),
        count,
        |own| !across && own_ground_fits(joint, land, usage, &target.resource, own),
        nearest,
    ))
}

/// The claims a look writes for a move into `count` levels: none for a move that takes no ground beyond the place's
/// land, or `None` when the levels cannot all be filled.
pub(super) fn planned_claims(
    rules: &Rules,
    land: &LandCounts,
    usage: &Usage,
    sources: &[&LevelRecord],
    target: &Method,
    count: usize,
) -> Option<Vec<OreClaim>> {
    if target.id == crate::ore_claims::ORE_METHOD {
        return if land.ore_reach.is_some() {
            planned_ore_claims(land, usage, sources, count)
        } else {
            Some(Vec::new())
        };
    }
    let wanted = u64::try_from(count).ok()?;
    let Some(claims) = planned_cuts(rules, land, usage, sources, target, wanted) else {
        return Some(Vec::new());
    };
    if claims.len() != count {
        return None;
    }
    if claims.iter().all(|claim| claim.cells.is_empty()) {
        return Some(Vec::new());
    }
    Some(claims)
}

/// Rebuild the entries of a saved move when all of them can still be taken: every free cell is free ground for the
/// place and held by nobody but the move's own sources, and the own cells together fit the place's budget.
pub(super) fn saved_cuts(
    rules: &Rules,
    land: &LandCounts,
    usage: &Usage,
    sources: &[&LevelRecord],
    target: &Method,
    grounds: &[Option<String>],
    claims: &[SavedOreClaim],
) -> Option<Vec<OreClaim>> {
    let (place, ground, reach) = cutting_reach(rules, land, target)?;
    if grounds
        .iter()
        .any(|ground| ground.as_deref() != Some(target.resource.as_str()))
    {
        return None;
    }
    let placed = free_ground::check_cut_plan(
        claims,
        grounds.len(),
        cells_of(target),
        place,
        ground,
        reach,
    )
    .ok()?;
    let released = released_cells(sources);
    let free = claims
        .iter()
        .flat_map(|claim| &claim.cells)
        .all(|cell| !place.holders.cells.contains_key(cell) || released.contains(cell));
    let own = claims.iter().try_fold(0_u64, |sum, claim| {
        sum.checked_add(claim.local_pm / u64::from(WHOLE_CELL_PM))
    })?;
    (free && own_ground_fits(joint_budget(rules), land, usage, &target.resource, own))
        .then_some(placed)
}

/// The first kind of ground whose budget the own cells of all the place's levels, paused ones too, do not fit, and the
/// buildings with levels on it.
pub(crate) fn overdrawn_ground(
    rules: &Rules,
    place: &crate::PlaceState,
    land: &LandCounts,
) -> Result<Option<(String, Vec<String>)>, crate::DataError> {
    let usage = Usage::new(rules, place)?;
    let joint = joint_budget(rules);
    let Some(terrain) = usage.cells.iter().find_map(|(terrain, &cells)| {
        (cells > 0 && !own_ground_fits(joint, land, &usage, terrain, 0)).then_some(terrain)
    }) else {
        return Ok(None);
    };
    let mut buildings = BTreeSet::new();
    for building in &place.buildings {
        let own = Usage::of(rules, std::slice::from_ref(building))?;
        let uses = |amounts: &BTreeMap<String, u64>| amounts.get(terrain).is_some_and(|&n| n > 0);
        if uses(&own.cells) || (joint && uses(&own.by_ground)) {
            buildings.insert(building.kind.clone());
        }
    }
    Ok(Some((terrain.clone(), buildings.into_iter().collect())))
}

/// The claims of a move into `count` levels once its sources have given their ground back, as [`planned_claims`].
pub(super) fn claims_after(
    rules: &Rules,
    def: &super::BuildingType,
    land: &LandCounts,
    usage: &Usage,
    sources: &[&LevelRecord],
    target: &Method,
    count: usize,
) -> Option<Vec<OreClaim>> {
    let ore = target.id == crate::ore_claims::ORE_METHOD && land.ore_reach.is_some();
    if !ore && cutting_reach(rules, land, target).is_none() {
        return Some(Vec::new());
    }
    let mut released = usage.clone();
    super::release_saved_sources(def, sources, &mut released);
    planned_claims(rules, land, &released, sources, target, count)
}

/// What a new level keeps of the claim planned for it, and its factor. A wood or turf level wholly on own ground keeps
/// no claim and makes the whole.
pub(super) fn level_claim(
    rules: &Rules,
    method: &Method,
    planned: Option<&OreClaim>,
) -> (Option<SavedOreClaim>, u16) {
    let Some(claim) = planned else {
        return (None, 1000);
    };
    match rules.outside_ground.reach_of(method) {
        Some(_) if claim.cells.is_empty() => (None, 1000),
        Some((_, reach)) => (claim.saved(), claim.factor_pm(reach.half_m)),
        None => (claim.saved(), claim.carry_factor_pm()),
    }
}
