//! Saved moves, source checks and ground and ore claim replay.

use super::{
    BuildingState, BuildingType, DataError, Date, Fraction, LandCounts, LevelRecord, Method,
    MoveLook, MovePlan, PlaceState, Rules, SignedFraction, Usage, cells_of, cutting_reach,
    definition, free_capacity, joint_budget, make_move, missing_data, own_cells, own_ground_across,
    own_ground_fits, saved_cuts, settle_lost_units,
};
use crate::workshop_earnings::WorkshopEarnings;

pub(super) fn planned_ore_claims(
    land: &LandCounts,
    released_usage: &Usage,
    sources: &[&LevelRecord],
    count: usize,
) -> Option<Vec<crate::ore_claims::OreClaim>> {
    let reach = land.ore_reach.as_ref()?;
    let candidates = reach.grid.nearby(reach.site)?;
    let total = land.material_pm.get("iron_ore").copied().unwrap_or(0);
    let used = released_usage
        .materials
        .get("iron_ore")
        .copied()
        .unwrap_or(0);
    let mut held: std::collections::BTreeSet<usize> = reach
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

pub(super) fn release_saved_sources(
    def: &BuildingType,
    sources: &[&LevelRecord],
    usage: &mut Usage,
) {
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

fn saved_ore_claims_fit(
    land: &LandCounts,
    usage: &Usage,
    sources: &[&LevelRecord],
    grounds: &[Option<String>],
    ore_claims: &[crate::ore_claims::SavedOreClaim],
) -> bool {
    let Some(reach) = &land.ore_reach else {
        return false;
    };
    let Some(eligible) = reach.grid.nearby(reach.site) else {
        return false;
    };
    if grounds.iter().any(Option::is_some)
        || !crate::ore_claims::valid_pending_claims(ore_claims, grounds.len(), &eligible)
    {
        return false;
    }
    let used = usage.materials.get("iron_ore").copied().unwrap_or(0);
    let total = land.material_pm.get("iron_ore").copied().unwrap_or(0);
    let Some(local) = ore_claims
        .iter()
        .try_fold(0_u64, |sum, claim| sum.checked_add(claim.local_pm))
    else {
        return false;
    };
    if local > total.saturating_sub(used) {
        return false;
    }
    let mut held = reach
        .holders
        .cells
        .keys()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    for source in sources {
        if let Some(claim) = &source.ore_claim {
            for cell in &claim.cells {
                held.remove(cell);
            }
        }
    }
    ore_claims
        .iter()
        .all(|claim| claim.cells.iter().all(|cell| !held.contains(cell)))
}

#[expect(
    clippy::too_many_arguments,
    reason = "Settlement checks the exact saved claims against the current place and its sources."
)]
pub(super) fn saved_grounds_fit(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    def: &BuildingType,
    sources: &[&LevelRecord],
    target: &Method,
    grounds: &[Option<String>],
    ore_claims: &[crate::ore_claims::SavedOreClaim],
) -> Result<bool, DataError> {
    if !crate::water_access(land, &target.id) {
        return Ok(false);
    }
    let mut usage = Usage::new(rules, place)?;
    release_saved_sources(def, sources, &mut usage);
    if target.id == "bog_ore_digging" && land.ore_reach.is_some() {
        return Ok(saved_ore_claims_fit(
            land, &usage, sources, grounds, ore_claims,
        ));
    }
    if !ore_claims.is_empty() {
        return Ok(saved_cuts(rules, land, &usage, sources, target, grounds, ore_claims).is_some());
    }
    if own_ground_across(rules, land, target) {
        return Ok(false);
    }
    let joint = joint_budget(rules);
    for ground in grounds {
        if crate::land_claims::MATERIALS.contains(&target.resource.as_str()) {
            if ground.is_some() {
                return Ok(false);
            }
            let used = usage.materials.entry(target.resource.clone()).or_default();
            let mut claim = crate::land_claims::MaterialClaims::new(
                land.material_pm.get(&target.resource).copied().unwrap_or(0),
            );
            claim.used = *used;
            if !claim.reserve(cells_of(target)) {
                return Ok(false);
            }
            *used = claim.used;
        } else if target.herding.is_some() || target.resource == "usable_land" {
            let Some(ground) = ground else {
                return Ok(false);
            };
            if !rules.terrain_order.contains(ground) {
                return Ok(false);
            }
            if let Some(species) = &target.herding
                && (!target.herding_terrain.contains(ground)
                    || rules
                        .grazing
                        .get(ground)
                        .and_then(|g| g.get(species))
                        .copied()
                        .unwrap_or(0)
                        == 0)
            {
                return Ok(false);
            }
            let cost = if target.herding.is_some() {
                u64::from(target.herding_land_size.unwrap_or(0))
            } else {
                u64::from(def.land_per_level)
            } * 1000;
            let used = usage.by_ground.get(ground).copied().unwrap_or(0);
            let claim = crate::land_claims::TerrainClaims {
                cells: u64::from(land.land_cells.get(ground).copied().unwrap_or(0)),
                fertility: land.fertility_pm.get(ground).copied().unwrap_or(0),
                used_fertility: used,
                extraction_cells: usage.cells.get(ground).copied().unwrap_or(0),
            };
            if cost == 0
                || if joint {
                    !claim.can_crop(cost)
                } else {
                    used.saturating_add(cost) > claim.fertility
                }
            {
                return Ok(false);
            }
            *usage.by_ground.entry(ground.clone()).or_default() += cost;
        } else if target.resource == "forest" || target.resource == "bog" {
            if ground.as_deref() != Some(target.resource.as_str()) {
                return Ok(false);
            }
            let cost = cells_of(target);
            if !own_ground_fits(joint, land, &usage, &target.resource, cost) {
                return Ok(false);
            }
            *usage.cells.entry(target.resource.clone()).or_default() += cost;
        } else if ground.is_some()
            || (target.resource == "sea" && land.sea == 0)
            || !["sea", "none"].contains(&target.resource.as_str())
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Recheck and apply saved moves in building order after the month's payday.
#[cfg(test)]
pub(crate) fn run_place_switches(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    date: Date,
    prices: &[u64],
    ledger: &mut crate::PlaceProductionLedger,
    seed: u64,
) -> Result<(), DataError> {
    run_place_switches_with_estates(rules, place, land, date, prices, ledger, seed, None, None)
}

/// Rebuild the claims of a move that [`saved_grounds_fit`] has found good.
fn restore_saved_ore_claims(
    rules: &Rules,
    land: &LandCounts,
    target: &Method,
    claims: &[crate::ore_claims::SavedOreClaim],
) -> Result<Vec<crate::ore_claims::OreClaim>, DataError> {
    let Some(reach) = &land.ore_reach else {
        return Ok(Vec::new());
    };
    if let Some((place, ground, reach)) = cutting_reach(rules, land, target) {
        return claims
            .iter()
            .map(|claim| {
                crate::ore_claims::free_ground::check_cut(
                    claim,
                    cells_of(target),
                    place,
                    ground,
                    reach,
                )
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|rule| missing_data("switch.ore_claim".into(), rule));
    }
    let eligible = reach
        .grid
        .nearby(reach.site)
        .ok_or_else(|| missing_data("switch.ore_claim".into(), "invalid ore grid"))?;
    claims
        .iter()
        .map(|claim| crate::ore_claims::restore_claim(claim, &eligible))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| missing_data("switch.ore_claim".into(), "invalid saved claim"))
}

fn saved_move_sources<'a>(
    definition: &BuildingType,
    building: &'a BuildingState,
    plan: &crate::PlannedMove,
    target: &Method,
    date: Date,
) -> Result<Option<Vec<&'a LevelRecord>>, DataError> {
    let mut sources = Vec::new();
    let mut free = free_capacity(definition, building)?;
    for source in &plan.sources {
        let Some(record) = building
            .level_records
            .iter()
            .find(|record| record.number == source.number)
        else {
            return Ok(None);
        };
        if record.method != source.method
            || record.ground != source.ground
            || record
                .last_switch
                .is_some_and(|stamp| stamp >= (date.year, date.month))
            || sources
                .iter()
                .any(|other: &&LevelRecord| other.number == record.number)
        {
            return Ok(None);
        }
        let Some(method) = definition.methods.get(record.method as usize) else {
            return Ok(None);
        };
        free = free.saturating_add(u64::from(method.size_units));
        sources.push(record);
    }
    let needed = u64::try_from(plan.grounds.len())
        .unwrap_or(u64::MAX)
        .saturating_mul(u64::from(target.size_units));
    Ok((free >= needed).then_some(sources))
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Switches update the place, its production ledger and saved estate holds together."
)]
pub(crate) fn run_place_switches_with_estates(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    date: Date,
    prices: &[u64],
    ledger: &mut crate::PlaceProductionLedger,
    seed: u64,
    mut book: Option<&mut crate::contracts::ContractBook>,
    mut ore_holders: Option<&mut crate::ore_claims::OreHolders>,
) -> Result<(), DataError> {
    let quality = crate::FarmlandQuality::of(land)?;
    for building_index in 0..place.buildings.len() {
        let Some(plan) = place.buildings[building_index].planned_move.take() else {
            continue;
        };
        let mut land_snapshot = land.clone();
        if let (Some(reach), Some(holders)) = (&mut land_snapshot.ore_reach, ore_holders.as_deref())
        {
            reach.holders = std::sync::Arc::new(holders.clone());
        }
        let land = &land_snapshot;
        let building = &place.buildings[building_index];
        if let Some(order) = &plan.downsize {
            // CK-541 §3.6: recheck, then lose five units (or all of them) in the order the look saved.
            if building.abandoned
                || building.records_version != plan.records_version
                || building.units == 0
            {
                continue;
            }
            let units = building.units;
            let mut spare = crate::contracts::ContractBook::default();
            let held = book.as_deref_mut().unwrap_or(&mut spare);
            settle_lost_units(
                rules,
                place,
                building_index,
                date,
                prices,
                &quality,
                ledger,
                seed,
                held,
                Some(order),
            )?;
            if place.buildings[building_index].units < units {
                let building = &mut place.buildings[building_index];
                building.earnings = WorkshopEarnings::begin(rules, building)?;
            }
            if let (Some(reach), Some(holders)) = (&land.ore_reach, ore_holders.as_deref_mut())
                && !holders.refresh_place(reach.place, place)
            {
                return Err(missing_data(
                    "switch.ore_claim".into(),
                    "duplicate standing ore holder",
                ));
            }
            continue;
        }
        if building.abandoned
            || building.records_version != plan.records_version
            || plan.grounds.is_empty()
        {
            continue;
        }
        let def = definition(rules, building)?;
        let Some(target) = def.methods.get(plan.target as usize) else {
            continue;
        };
        if target.size_units == 0 {
            continue;
        }
        let Some(sources) = saved_move_sources(def, building, &plan, target, date)? else {
            continue;
        };
        if !saved_grounds_fit(
            rules,
            place,
            land,
            def,
            &sources,
            target,
            &plan.grounds,
            &plan.ore_claims,
        )? {
            continue;
        }
        let ore_claims = restore_saved_ore_claims(rules, land, target, &plan.ore_claims)?;
        let zero = Fraction::integer(0);
        let entry = MoveLook {
            level: plan.sources.first().map_or(0, |source| source.number),
            method: plan.target as usize,
            ground: plan.grounds[0].clone(),
            plan: Some(MovePlan {
                ore_claims: plan.ore_claims,
                sources: plan.sources.iter().map(|source| source.number).collect(),
                grounds: plan.grounds,
            }),
            staying: zero.clone(),
            switching: zero.clone(),
            unpaid: zero.clone(),
            slow_start: zero.clone(),
            herd_cost: zero.clone(),
            surplus: SignedFraction::difference(&zero, &zero),
        };
        make_move(
            rules,
            place,
            building_index,
            &entry,
            &ore_claims,
            date.year,
            date.month,
            prices,
            &quality,
            ledger,
            seed,
        )?;
        if let (Some(reach), Some(holders)) = (&land.ore_reach, ore_holders.as_deref_mut())
            && !holders.refresh_place(reach.place, place)
        {
            return Err(missing_data(
                "switch.ore_claim".into(),
                "duplicate standing ore holder",
            ));
        }
        if let Some(book) = book.as_deref_mut() {
            for (species, &heads) in place.buildings[building_index].herds.iter().enumerate() {
                book.reconcile_herd_locks(
                    &place.id,
                    u32::try_from(building_index).map_err(|_| {
                        missing_data("switch.estate".into(), "building index overflow")
                    })?,
                    u32::try_from(species)
                        .map_err(|_| missing_data("switch.estate".into(), "herd index overflow"))?,
                    heads,
                )
                .map_err(|problem| missing_data("switch.estate".into(), problem))?;
            }
        }
    }
    Ok(())
}
