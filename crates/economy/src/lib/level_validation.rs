//! Level validation.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, EconomyState, LevelRecord, PlaceState, Rules,
    building_job_pools, check_level_records, check_production_carries, check_recipe_state,
    is_craft_workshop, is_farm_like, method_suitability_pm, missing_data,
};

/// What a producing building knows as sums, derived from its level records: the suitability of each method for each of its goods
/// (each level's own, on its own ground, added up) and the grazing of each species (each level's ground, added up).
///
/// # Errors
/// Returns a [`DataError`] when a record names no method of `building`, or a sum overflows.
pub fn derive_level_sums(
    rules: &Rules,
    building: &BuildingType,
    records: &[LevelRecord],
) -> Result<(Vec<Vec<u64>>, Vec<u64>), DataError> {
    let mut method_suitability = vec![vec![0_u64; rules.goods.len()]; building.methods.len()];
    let mut herd_grazing_sums = vec![0_u64; rules.herd_species.len()];
    for record in records {
        let index = usize::try_from(record.method).unwrap_or(usize::MAX);
        let method = building.methods.get(index).ok_or_else(|| {
            missing_data(
                format!("buildings.{}.levels", building.id),
                "level record names no method",
            )
        })?;
        let ground = record.ground.as_deref();
        for good_id in method.annual_output.keys().filter(|_| !record.paused) {
            let good_index = rules
                .goods
                .iter()
                .position(|good| &good.id == good_id)
                .ok_or_else(|| {
                    missing_data(
                        format!("goods.{good_id}"),
                        "method output references unknown good",
                    )
                })?;
            let suitability = method_suitability_pm(rules, building, method, good_id, ground);
            method_suitability[index][good_index] = method_suitability[index][good_index]
                .checked_add(u64::from(suitability))
                .ok_or_else(|| missing_data("projection".to_owned(), "suitability sum overflow"))?;
        }
        if let Some(ground) = ground {
            for (species, animal) in rules.herd_species.iter().enumerate() {
                if method.herding.as_deref() != Some(animal.animal.as_str()) {
                    continue;
                }
                let grazing = rules
                    .grazing
                    .get(ground)
                    .and_then(|values| values.get(&animal.animal))
                    .copied()
                    .unwrap_or(0);
                herd_grazing_sums[species] = herd_grazing_sums[species]
                    .checked_add(u64::from(grazing))
                    .ok_or_else(|| {
                        missing_data(
                            "projection.grazing".to_owned(),
                            "grazing suitability sum overflow",
                        )
                    })?;
            }
        }
    }
    Ok((method_suitability, herd_grazing_sums))
}

/// Check every producing building's level records and production carries in a loaded economy before it is installed.
///
/// A production carry is counted in fixed ticks, so its limit does not depend on the quality of the ground.
///
/// # Errors
/// Returns a message naming the place, the building and the level (or the method and good of a carry) at fault, when:
/// a level's method is not one of the building's; its ground does not fit its method's resource; its completed paydays are
/// not 0 to 13; the numbers are not each of 0 to one less than the building's levels once, or the records do not add up
/// to the building's levels or method counts or to its stored sums; or a production carry is not below its denominator
/// (or is not nothing where the building has no positions).
#[expect(
    clippy::too_many_lines,
    reason = "Save validation checks every related level and carry invariant together."
)]
pub fn validate_level_records(rules: &Rules, state: &EconomyState) -> Result<(), String> {
    for place in &state.places {
        if !place.dug_ground.is_empty() && place.dug_ground.len() != rules.dug_goods.len() {
            return Err(format!(
                "place {}: count of dug ground does not match the rules",
                place.id
            ));
        }
        for (building_index, building) in place.buildings.iter().enumerate() {
            let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind)
            else {
                continue;
            };
            let name = format!("place {} building {}", place.id, building.kind);
            validate_storage_identity(building, &name)?;
            if building.condition.ruins_only {
                let standing = if definition.methods.is_empty() {
                    building.levels
                } else {
                    building.units
                };
                if standing != 0
                    || building.employment.iter().any(|entry| entry.workers != 0)
                    || building.condition.repair_intent.is_some()
                    || !building.condition.repair_reserve.is_empty()
                    || building
                        .condition
                        .ruin_owners
                        .keys()
                        .any(|&slot| slot as usize >= place.pops.len())
                {
                    return Err(format!("{name}: invalid ruins-only building"));
                }
            }
            if building.employment.len() != place.pops.len() {
                return Err(format!("{name}: employment dimensions do not match pops"));
            }
            let pools = building_job_pools(definition, building)
                .map_err(|error| format!("{name}: {}", error.problem))?;
            let mut filled = BTreeMap::<String, u64>::new();
            for (pop_index, entry) in building.employment.iter().enumerate() {
                if place.pops[pop_index].employment.get(building_index) != Some(entry) {
                    return Err(format!("{name}: mirrored employment differs"));
                }
                let mut total = 0_u64;
                for (id, count) in &entry.jobs {
                    if *count == 0 || !pools.iter().any(|pool| pool.job.id == *id) {
                        return Err(format!("{name}: invalid job {id}"));
                    }
                    total = total
                        .checked_add(*count)
                        .ok_or_else(|| format!("{name}: employment overflow"))?;
                    let sum = filled.entry(id.clone()).or_default();
                    *sum = sum
                        .checked_add(*count)
                        .ok_or_else(|| format!("{name}: employment overflow"))?;
                }
                if total != entry.workers {
                    return Err(format!("{name}: job counts differ from worker total"));
                }
            }
            for pool in &pools {
                if filled.get(&pool.job.id).copied().unwrap_or(0) > pool.places {
                    return Err(format!("{name}: job {} exceeds its places", pool.job.id));
                }
            }
            for (id, hands) in &building.fuel_hands {
                if *hands == 0 {
                    return Err(format!("{name}: fuel hands of 0 for job {id}"));
                }
                if !definition
                    .methods
                    .iter()
                    .any(|method| method.jobs.iter().any(|job| job.id == *id))
                {
                    return Err(format!("{name}: fuel hands for unknown job {id}"));
                }
            }
            if !building.paused_owners.is_empty() {
                let shares = building
                    .paused_owners
                    .values()
                    .try_fold(0_u64, |sum, share| sum.checked_add(*share));
                if !is_farm_like(&building.kind)
                    || building.abandoned
                    || (!is_craft_workshop(&building.kind)
                        && building.employment.iter().any(|entry| entry.workers > 0))
                    || shares != Some(1000)
                    || building.paused_owners.iter().any(|(slot, share)| {
                        *share == 0
                            || place
                                .pops
                                .get(*slot as usize)
                                .is_none_or(|pop| pop.workers == 0 && pop.dependents == 0)
                    })
                {
                    return Err(format!("{name}: invalid paused owner shares"));
                }
            }
            if building.heir.is_some_and(|slot| {
                place
                    .pops
                    .get(slot as usize)
                    .is_none_or(|pop| pop.workers == 0 && pop.dependents == 0)
            }) {
                return Err(format!("{name}: heir has no people"));
            }
            check_opening_owner(place, building, &name)?;
            if !building.last_made.is_empty() && building.last_made.len() != rules.goods.len() {
                return Err(format!("{name}: last payday output does not match goods"));
            }
            if !building.current_made.is_empty() && building.current_made.len() != rules.goods.len()
            {
                return Err(format!("{name}: current month output does not match goods"));
            }
            check_recipe_state(rules, definition, building, &name)?;
            if !crate::stored_feed::valid_in(rules, place.pops.len(), building) {
                return Err(format!("{name}: invalid opened feed"));
            }
            if definition.methods.is_empty() {
                if let Some(record) = building.level_records.first() {
                    return Err(format!(
                        "{name} level {}: the building has no methods",
                        record.number
                    ));
                }
                continue;
            }
            check_level_records(rules, definition, building, &name)?;
            check_production_carries(rules, definition, building, &name)?;
        }
    }
    Ok(())
}

fn validate_storage_identity(building: &BuildingState, name: &str) -> Result<(), String> {
    match (&building.storage, building.kind.as_str()) {
        (Some(storage), "barn" | "granary")
            if matches!(
                storage.owner_type.as_str(),
                "noble" | "religious" | "peasant"
            ) =>
        {
            Ok(())
        }
        (None, kind) if kind != "barn" && kind != "granary" => Ok(()),
        _ => Err(format!("{name}: invalid storage identity")),
    }?;
    // A lumber camp keeps the owner type it was placed with, and no other building has one (CK-498).
    match (&building.owner_type, building.kind.as_str()) {
        (Some(owner_type), "lumber_camp")
            if matches!(owner_type.as_str(), "noble" | "religious" | "peasant") =>
        {
            Ok(())
        }
        (None, kind) if kind != "lumber_camp" => Ok(()),
        _ => Err(format!("{name}: invalid camp owner type")),
    }
}

/// An opening owner is the owner of a workshop of a wright's kind that nobody was hired to: no heir, no retained owners and a pop with
/// people. A hire since the last resolution of ownership has not cleared it yet, as a lost heir is cleared when ownership is next
/// resolved.
fn check_opening_owner(
    place: &PlaceState,
    building: &BuildingState,
    name: &str,
) -> Result<(), String> {
    if let Some(slot) = building.opening_owner
        && (!is_craft_workshop(&building.kind)
            || building.abandoned
            || building.heir.is_some()
            || !building.paused_owners.is_empty()
            || place
                .pops
                .get(slot as usize)
                .is_none_or(|pop| pop.workers == 0 && pop.dependents == 0))
    {
        return Err(format!("{name}: invalid opening owner"));
    }
    Ok(())
}
