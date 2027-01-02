//! Moves into wood and turf cutting on free ground beyond the place's land (CK-734).

use std::collections::{BTreeMap, BTreeSet};

use crate::ore_claims::free_ground::{self, CutGround, OutsideReach, WHOLE_CELL_PM};
use crate::ore_claims::{OreClaim, OreReach, SavedOreClaim};
use crate::{
    BuildingType, LandCounts, LevelRecord, Method, Rules,
    ground_capacity::{Usage, cells_of},
};

/// The cells of the place's own ground a forest or bog level uses: all of its cells, or a claim's own part.
pub(crate) fn own_cells(method: &Method, record: &LevelRecord) -> u64 {
    record.ore_claim.as_ref().map_or(cells_of(method), |claim| {
        claim.local_pm / u64::from(WHOLE_CELL_PM)
    })
}

/// Whether crops and herds share one budget with wood and turf, as they do wherever the rules keep herds.
#[must_use]
pub fn joint_budget(rules: &Rules) -> bool {
    rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
        .any(|method| method.herding.is_some())
}

/// Whether the place's own ground of a kind has room for `cells` more beside what its levels use.
#[must_use]
pub fn own_ground_fits(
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
#[must_use]
pub fn cutting_reach<'a>(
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
#[must_use]
pub fn own_ground_across(rules: &Rules, land: &LandCounts, method: &Method) -> bool {
    rules
        .outside_ground
        .reach_of(method)
        .zip(land.ore_reach.as_ref())
        .is_some_and(|((ground, _), place)| {
            crate::ore_claims::across_water::own_across(place, ground)
        })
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
pub(crate) fn planned_cuts(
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
    let across = crate::ore_claims::across_water::own_across(place, ground);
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
pub(crate) fn planned_claims(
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
#[must_use]
pub fn saved_cuts(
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
///
/// # Errors
/// Returns an error if the place does not fit the rules, or a total overflows.
pub fn overdrawn_ground(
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

/// The claims of a move into `count` levels once its sources have given their ground back, as `planned_claims`.
#[must_use]
pub fn claims_after(
    rules: &Rules,
    def: &BuildingType,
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
    release_saved_sources(def, sources, &mut released);
    planned_claims(rules, land, &released, sources, target, count)
}

/// What a new level keeps of the claim planned for it, and its factor. A wood or turf level wholly on own ground keeps
/// no claim and makes the whole.
#[must_use]
pub fn level_claim(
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

/// The ore that so many new levels would claim, once the given ones are gone: none where the ore in reach is too little.
#[must_use]
pub fn planned_ore_claims(
    land: &LandCounts,
    released_usage: &Usage,
    sources: &[&LevelRecord],
    count: usize,
) -> Option<Vec<OreClaim>> {
    let reach = land.ore_reach.as_ref()?;
    let candidates = reach.grid.nearby(reach.site)?;
    let total = land.material_pm.get("iron_ore").copied().unwrap_or(0);
    let used = released_usage
        .materials
        .get("iron_ore")
        .copied()
        .unwrap_or(0);
    let mut held: BTreeSet<usize> = reach
        .holders
        .cells
        .keys()
        .filter_map(|cell| usize::try_from(*cell).ok())
        .collect();
    for source in sources {
        if let Some(claim) = &source.ore_claim {
            for &cell in &claim.cells {
                held.remove(&usize::try_from(cell).ok()?);
            }
        }
    }
    crate::ore_claims::plan_claims(total.saturating_sub(used), &candidates, &held, count)
}

/// Take the ground and the cuts of the given levels out of the usage.
pub fn release_saved_sources(def: &BuildingType, sources: &[&LevelRecord], usage: &mut Usage) {
    for source in sources {
        let method = &def.methods[source.method as usize];
        if method.herding.is_some() || method.resource == "usable_land" {
            if let Some(ground) = &source.ground {
                let cost = if method.herding.is_some() {
                    u64::from(method.herding_land_size.unwrap_or(0))
                } else {
                    u64::from(def.land_per_level)
                } * 1000;
                let used = usage.by_ground.entry(ground.clone()).or_default();
                *used = used.saturating_sub(cost);
            }
        } else if ["forest", "bog"].contains(&method.resource.as_str()) {
            let used = usage.cells.entry(method.resource.clone()).or_default();
            *used = used.saturating_sub(own_cells(method, source));
        } else if crate::land_claims::MATERIALS.contains(&method.resource.as_str()) {
            let used = usage.materials.entry(method.resource.clone()).or_default();
            if method.id == "bog_ore_digging" {
                let local = source
                    .ore_claim
                    .as_ref()
                    .map_or(cells_of(method) * 1000, |claim| claim.local_pm);
                *used = used.saturating_sub(local);
            } else {
                let mut claim = crate::land_claims::MaterialClaims {
                    total: 0,
                    used: *used,
                };
                claim.release(cells_of(method));
                *used = claim.used;
            }
        }
    }
}
