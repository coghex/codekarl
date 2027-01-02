//! Exact outside-ore eligibility, ordering and carrying costs, and the one index of cells held beyond places' land.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
use ck_sim::{Canonical, Reader};

pub mod across_water;
pub mod free_ground;
use crate::state_records::land::CLAIM_PM;
pub use crate::state_records::land::MINIMUM_ORE_PM;
pub use crate::state_records::land::OreClaim;
pub use crate::state_records::land::OreGrid;
pub use crate::state_records::land::OreHolder;
pub use crate::state_records::land::OreHolders;
pub use crate::state_records::land::OreReach;
pub use crate::state_records::land::OreSite;
pub use crate::state_records::land::OutsideCell;
use crate::state_records::land::distance_beyond;
use crate::state_records::land::mean_factor_pm;
pub use crate::state_records::land::outside_cell;
pub use crate::state_records::land::restore_claim;
pub use crate::state_records::moves::SavedOreClaim;

/// The method that takes ore, with its own limit, weights and claims that may run over.
pub(crate) const ORE_METHOD: &str = "bog_ore_digging";

/// A pending plan has one complete, eligible claim per destination and no repeated cells.
/// It deliberately does not consult current holders or other plans.
#[must_use]
pub fn valid_pending_claims(
    saved: &[SavedOreClaim],
    destinations: usize,
    eligible: &[OutsideCell],
) -> bool {
    if saved.len() != destinations {
        return false;
    }
    let mut used = BTreeSet::new();
    saved.iter().all(|claim| {
        restore_claim(claim, eligible).is_some()
            && claim.cells.iter().all(|cell| used.insert(*cell))
    })
}

/// Reconstruct global standing holders in scenario order for a look or settlement.
pub(crate) fn standing_holders(
    places: &[crate::PlaceState],
    lands: &BTreeMap<String, crate::LandCounts>,
) -> Option<OreHolders> {
    let mut holders = OreHolders::default();
    for place in places {
        let Some(reach) = lands
            .get(&place.id)
            .and_then(|land| land.ore_reach.as_ref())
        else {
            continue;
        };
        for (building, state) in place.buildings.iter().enumerate() {
            for record in &state.level_records {
                let holder = OreHolder {
                    place: reach.place,
                    building,
                    level: record.number,
                };
                if !holders.hold_record(holder, record) {
                    return None;
                }
            }
        }
    }
    Some(holders)
}

/// Choose the first complete claim; cells held by any level cannot be chosen again.
#[must_use]
pub fn choose_claim(
    local_free_pm: u64,
    candidates: &[OutsideCell],
    held: &BTreeSet<usize>,
) -> Option<OreClaim> {
    let local_pm = local_free_pm.min(CLAIM_PM);
    let mut amount = local_pm;
    let mut free: Vec<_> = candidates
        .iter()
        .copied()
        .filter(|cell| !held.contains(&cell.index))
        .collect();
    free.sort_unstable_by_key(|cell| (cell.carry_metres, Reverse(cell.ore_pm), cell.index));
    let mut cells = Vec::new();
    let mut chosen = BTreeSet::new();
    for cell in free {
        if amount >= CLAIM_PM {
            break;
        }
        if chosen.insert(cell.index) {
            amount += u64::from(cell.ore_pm);
            cells.push(cell);
        }
    }
    if amount < CLAIM_PM {
        return None;
    }
    cells.sort_unstable_by_key(|cell| cell.index);
    Some(OreClaim { local_pm, cells })
}

/// Rebuild the sparse holder map and reject malformed standing and pending claims of ore, wood and turf on load.
///
/// # Errors
/// Identifies the place, building and failed claim rule.
pub fn validate_saved_claims(
    rules: &crate::Rules,
    land_by_place: &BTreeMap<String, crate::LandCounts>,
    state: &crate::EconomyState,
) -> Result<OreHolders, String> {
    let mut holders = OreHolders::default();
    for (place_index, place) in state.places.iter().enumerate() {
        let land = land_by_place.get(&place.id);
        let candidates = match land.and_then(|item| item.ore_reach.as_ref()) {
            Some(reach) => reach
                .grid
                .nearby(reach.site)
                .ok_or_else(|| format!("place {}: invalid ore map", place.id))?,
            None => Vec::new(),
        };
        let local_total = land
            .and_then(|item| item.material_pm.get("iron_ore"))
            .copied()
            .unwrap_or(0);
        let holder_place = land
            .and_then(|item| item.ore_reach.as_ref())
            .map_or(place_index, |reach| reach.place);
        let mut cuts = false;
        for (building_index, building) in place.buildings.iter().enumerate() {
            let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind)
            else {
                continue;
            };
            for record in &building.level_records {
                let name = format!(
                    "place {} building {} level {}",
                    place.id, building.kind, record.number
                );
                let Some(method) = definition.methods.get(record.method as usize) else {
                    continue;
                };
                if method.id != ORE_METHOD {
                    let holder = OreHolder {
                        place: holder_place,
                        building: building_index,
                        level: record.number,
                    };
                    hold_standing_cut(rules, land, method, record, holder, &mut holders)
                        .map_err(|reason| format!("{name}: {reason}"))?;
                    cuts |= cuts_wood_or_turf(method);
                    continue;
                }
                // Only wood and turf are fetched by boat (CK-740), and a level given up frees the boat its record names.
                if record.boat.is_some() {
                    return Err(format!("{name}: a boat on a level that digs ore"));
                }
                let claim = record
                    .ore_claim
                    .as_ref()
                    .ok_or_else(|| format!("{name}: missing ore claim"))?;
                validate_one_claim(claim, &candidates)
                    .map_err(|reason| format!("{name}: {reason}"))?;
                let factor = restore_claim(claim, &candidates)
                    .ok_or_else(|| format!("{name}: invalid ore claim"))?
                    .carry_factor_pm();
                if record.ore_factor_pm != factor {
                    return Err(format!("{name}: ore carry factor does not match claim"));
                }
                if record.weight_pm != factor {
                    return Err(format!("{name}: weight does not match claim"));
                }
                if claim
                    .cells
                    .iter()
                    .any(|cell| holders.cells.contains_key(cell))
                {
                    return Err(format!("{name}: outside cell has two holders"));
                }
                let holder = OreHolder {
                    place: holder_place,
                    building: building_index,
                    level: record.number,
                };
                if !holders.reserve(holder, claim, local_total, &candidates) {
                    return Err(format!(
                        "{name}: local ore claims exceed the place's amount"
                    ));
                }
            }
            if let Some(plan) = &building.planned_move {
                let name = format!("place {} building {} pending move", place.id, building.kind);
                check_pending_claims(rules, land, definition, &candidates, plan)
                    .map_err(|reason| format!("{name}: {reason}"))?;
            }
        }
        if let Some(land) = land
            && cuts
            && let Some((terrain, buildings)) =
                crate::free_ground::overdrawn_ground(rules, place, land)
                    .map_err(|error| format!("place {}: {error}", place.id))?
        {
            return Err(format!(
                "place {} building {}: the levels' own cells exceed the place's {terrain}",
                place.id,
                buildings.join(", ")
            ));
        }
    }
    Ok(holders)
}

/// Check a standing level of any method but ore and hold the free cells it claims.
fn hold_standing_cut(
    rules: &crate::Rules,
    land: Option<&crate::LandCounts>,
    method: &crate::Method,
    record: &crate::LevelRecord,
    holder: OreHolder,
    holders: &mut OreHolders,
) -> Result<(), &'static str> {
    let cut = rules.outside_ground.reach_of(method);
    let place = land.and_then(|land| land.ore_reach.as_ref());
    let need = u64::from(method.cells_per_level.unwrap_or(0));
    let Some(claim) = &record.ore_claim else {
        // A level without a claim stands on own ground, and only the place says whether that takes a boat (CK-740).
        let carriage = match cut.zip(place) {
            Some((cut, place)) => {
                across_water::standing_carriage(place, rules, method, cut, need, &[], record.boat)?
                    .0
            }
            None if record.boat.is_some() => return Err("a boat on a level that cuts nothing"),
            None => across_water::Carriage::FULL,
        };
        return if record.ore_factor_pm != carriage.factor_pm {
            Err(if carriage == across_water::Carriage::FULL {
                "carry factor of a level without a claim is not 1000"
            } else {
                "carry factor does not match own ground across the water"
            })
        } else if record.weight_pm != carriage.weight_pm {
            Err("weight does not match own ground")
        } else {
            Ok(())
        };
    };
    let cut = cut.ok_or("claim on another method")?;
    let place = place.ok_or("outside cell is not free ground for the place")?;
    if claim.cells.is_empty() {
        return Err("claim takes no free cell");
    }
    if record.ground.as_deref() != Some(method.resource.as_str()) {
        return Err("claim on a level of another ground");
    }
    let own = free_ground::check_amounts(claim, need)?;
    let (carriage, _) =
        across_water::standing_carriage(place, rules, method, cut, own, &claim.cells, record.boat)?;
    if record.ore_factor_pm != carriage.factor_pm {
        return Err("carry factor does not match claim");
    }
    if record.weight_pm != carriage.weight_pm {
        return Err("weight does not match claim");
    }
    if holders.hold_cells(holder, &claim.cells) {
        Ok(())
    } else {
        Err("outside cell has two holders")
    }
}

/// The longest way that the boat of a standing level goes to its cells (CK-741).
///
/// # Errors
/// Returns the rule that the level's claim or boat breaks.
pub(crate) fn standing_way(
    rules: &crate::Rules,
    land: Option<&crate::LandCounts>,
    method: &crate::Method,
    record: &crate::LevelRecord,
) -> Result<crate::state_records::work::BoatWay, &'static str> {
    let cut = rules
        .outside_ground
        .reach_of(method)
        .ok_or("a boat on a level that cuts nothing")?;
    let place = land
        .and_then(|land| land.ore_reach.as_ref())
        .ok_or("a boat at a place without water")?;
    let need = u64::from(method.cells_per_level.unwrap_or(0));
    let (own, cells) = match &record.ore_claim {
        Some(claim) => (free_ground::check_amounts(claim, need)?, &claim.cells[..]),
        None => (need, &[][..]),
    };
    across_water::standing_carriage(place, rules, method, cut, own, cells, record.boat)?
        .1
        .ok_or("a boat and nothing across the water")
}

/// Whether the levels of a method cut wood or turf on whole cells of forest or bog.
fn cuts_wood_or_turf(method: &crate::Method) -> bool {
    free_ground::CutGround::named(&method.resource).is_some() && method.cells_per_level.is_some()
}

/// Check the destinations and claims of all the new levels of a pending move. No cell may be planned twice.
fn check_pending_claims(
    rules: &crate::Rules,
    land: Option<&crate::LandCounts>,
    definition: &crate::BuildingType,
    candidates: &[OutsideCell],
    plan: &crate::PlannedMove,
) -> Result<(), &'static str> {
    let feeders = plan
        .feeders
        .iter()
        .map(|levels| (levels.method, &levels.grounds, &levels.ore_claims));
    let mut seen = BTreeSet::new();
    for (method, grounds, claims) in feeders.chain([(plan.target, &plan.grounds, &plan.ore_claims)])
    {
        let Some(target) = definition.methods.get(method as usize) else {
            continue;
        };
        if target.id == ORE_METHOD {
            if claims.len() != grounds.len() {
                return Err("claim count does not match destinations");
            }
            for claim in claims {
                validate_one_claim(claim, candidates)?;
            }
        } else {
            check_pending_cuts(rules, land, target, grounds, claims)?;
        }
        if !claims
            .iter()
            .flat_map(|claim| &claim.cells)
            .all(|cell| seen.insert(*cell))
        {
            return Err("repeated cell in plan");
        }
    }
    Ok(())
}

/// Check the destinations and entries of a pending move into any method but ore.
fn check_pending_cuts(
    rules: &crate::Rules,
    land: Option<&crate::LandCounts>,
    target: &crate::Method,
    grounds: &[Option<String>],
    claims: &[SavedOreClaim],
) -> Result<(), &'static str> {
    if cuts_wood_or_turf(target)
        && grounds
            .iter()
            .any(|ground| ground.as_deref() != Some(target.resource.as_str()))
    {
        return Err("destination on another ground than the method cuts");
    }
    let cut = rules.outside_ground.reach_of(target);
    let place = land.and_then(|land| land.ore_reach.as_ref());
    if claims.is_empty() {
        // No move founds a level across the water, and a missing claim does not make its ground local (CK-740).
        return if cut
            .zip(place)
            .is_some_and(|((ground, _), place)| across_water::own_across(place, ground))
        {
            Err("a move onto own ground across the water")
        } else {
            Ok(())
        };
    }
    let (ground, reach) = cut.ok_or("claims on another method")?;
    let place = place.ok_or("outside cell is not free ground for the place")?;
    let need = u64::from(target.cells_per_level.unwrap_or(0));
    free_ground::check_cut_plan(claims, grounds.len(), need, place, ground, reach).map(|_| ())
}

fn validate_one_claim(
    claim: &SavedOreClaim,
    candidates: &[OutsideCell],
) -> Result<(), &'static str> {
    if !claim.cells.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err("outside cells are not sorted and unique");
    }
    let mut amount = claim.local_pm;
    for &index in &claim.cells {
        let Some(cell) = candidates
            .iter()
            .find(|cell| u32::try_from(cell.index).ok() == Some(index))
        else {
            return Err("outside cell is not eligible");
        };
        amount = amount
            .checked_add(u64::from(cell.ore_pm))
            .ok_or("ore claim overflows")?;
    }
    if amount < CLAIM_PM {
        return Err("ore claim is short");
    }
    Ok(())
}

/// Plan all destination claims against one snapshot, reserving each choice for later destinations.
#[must_use]
pub fn plan_claims(
    mut local_free_pm: u64,
    candidates: &[OutsideCell],
    held: &BTreeSet<usize>,
    count: usize,
) -> Option<Vec<OreClaim>> {
    let mut used = held.clone();
    let mut result = Vec::with_capacity(count);
    for _ in 0..count {
        let claim = choose_claim(local_free_pm, candidates, &used)?;
        local_free_pm = local_free_pm.checked_sub(claim.local_pm)?;
        used.extend(claim.cells.iter().map(|cell| cell.index));
        result.push(claim);
    }
    Some(result)
}

#[cfg(test)]
mod tests;
