//! Production validation.

use super::{
    BuildingState, BuildingType, EconomyState, LevelRecord, MATURE_PAYDAYS, Method, RecipeInput,
    Rules, bigint, daily_production, derive_level_sums, land_claims, recipe, seasonal_accounts,
};

/// Check that the recipe records of a building fit its methods and the rules.
///
/// # Errors
/// Returns what does not fit, with `name` before it.
#[expect(
    clippy::too_many_lines,
    reason = "This operation validates or settles its related holdings together. "
)]
pub fn check_recipe_state(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    name: &str,
) -> Result<(), String> {
    if definition.methods.is_empty()
        && (!building.recipe_state.monthly_inputs.is_empty()
            || !building.recipe_state.monthly_outputs.is_empty()
            || !building.recipe_state.monthly_containers.is_empty())
    {
        return Err(format!("{name}: recipe rounding without methods"));
    }
    let drying = &building.recipe_state.drying;
    if !drying.valid()
        || (!drying.is_empty()
            && (definition.methods.is_empty() || crate::manure::good(rules).is_none()))
    {
        return Err(format!("{name}: invalid drying manure"));
    }
    if !crate::church_light::valid(rules, building) {
        return Err(format!("{name}: invalid opened light"));
    }
    if !crate::spoilage::eaten_early::valid(&building.recipe_state.eaten_early, &rules.goods) {
        return Err(format!("{name}: invalid food eaten before it spoiled"));
    }
    if !crate::to_order::valid(rules, definition, building) {
        return Err(format!("{name}: invalid unit begun to order"));
    }
    let known_good = |id: &str| rules.goods.iter().any(|good| good.id == id);
    // A reservation can hold opened input while upkeep opens another unit.
    // Those inputs remain opened, so their combined pantry can exceed one unit.
    for id in building.recipe_state.pantry_milli.keys() {
        if !known_good(id) {
            return Err(format!("{name}: invalid recipe input for {id}"));
        }
    }
    let pantry = rules
        .goods
        .iter()
        .map(|good| {
            building
                .recipe_state
                .pantry_milli
                .get(&good.id)
                .copied()
                .unwrap_or(0)
        })
        .collect::<Vec<_>>();
    if !building.recipe_state.pantry_spoilage.valid_for(&pantry) {
        return Err(format!("{name}: invalid recipe pantry spoilage age"));
    }
    if !building
        .recipe_state
        .fee_spoilage
        .valid_for(&building.fee_pending)
        || (building.storehouse_accounts.is_none()
            && !building.recipe_state.fee_spoilage.is_empty())
    {
        return Err(format!("{name}: invalid storehouse fee spoilage age"));
    }
    if let Some(accounts) = &building.storehouse_accounts {
        if !building.recipe_state.stock_spoilage.is_empty()
            || !building
                .recipe_state
                .communal_spoilage
                .valid_for(&accounts.communal)
            || building
                .recipe_state
                .account_spoilage
                .iter()
                .any(|(&slot, ages)| {
                    usize::try_from(slot)
                        .ok()
                        .and_then(|slot| accounts.pops.get(slot))
                        .is_none_or(|stock| ages.is_empty() || !ages.valid_for(stock))
                })
        {
            return Err(format!("{name}: invalid storehouse spoilage age"));
        }
    } else if !building
        .recipe_state
        .stock_spoilage
        .valid_for(&building.stock)
        || !building.recipe_state.communal_spoilage.is_empty()
        || !building.recipe_state.account_spoilage.is_empty()
    {
        return Err(format!("{name}: invalid building spoilage age"));
    }
    for (id, amount) in &building.recipe_state.output_milli {
        if !known_good(id) || *amount >= 1000 {
            return Err(format!("{name}: invalid recipe fraction for {id}"));
        }
    }
    for (id, fraction) in &building.recipe_state.output_fractions {
        if !known_good(id) || recipe::fraction_value(Some(fraction)).is_err() {
            return Err(format!("{name}: invalid exact recipe output for {id}"));
        }
    }
    for (id, fraction) in &building.recipe_state.pantry_fractions {
        if !known_good(id) || recipe::fraction_value(Some(fraction)).is_err() {
            return Err(format!("{name}: invalid exact recipe input for {id}"));
        }
    }
    for (id, fraction) in &building.recipe_state.spoiled_fractions {
        if !known_good(id) || recipe::fraction_value(Some(fraction)).is_err() {
            return Err(format!("{name}: invalid exact recipe loss for {id}"));
        }
    }
    if building
        .recipe_state
        .spoiled_milli
        .keys()
        .any(|id| !known_good(id))
    {
        return Err(format!("{name}: unknown spoiled recipe good"));
    }
    for (species, total) in &building.recipe_state.fleece {
        let Some(index) = rules
            .herd_species
            .iter()
            .position(|item| item.animal == *species)
        else {
            return Err(format!("{name}: unknown fleece species {species}"));
        };
        let heads = building.herds.get(index).copied().unwrap_or(0);
        if u128::from(*total) > u128::from(heads) * 12_000 {
            return Err(format!("{name}: fleece exceeds {species} herd capacity"));
        }
    }
    for (id, work) in &building.recipe_state.work_in_hand {
        let valid_method = definition.methods.iter().find(|method| method.id == *id).is_some_and(|method| {
            method.recipes.iter().any(|recipe| matches!(&recipe.input, RecipeInput::Butcher(species) if species == &work.species))
        });
        if !valid_method
            || (work.work_milli == 0 && work.work_fraction.is_none())
            || (work.outputs_milli.is_empty() && work.output_fractions.is_empty())
            || recipe::fraction_value(work.work_fraction.as_ref()).is_err()
            || work.output_fractions.iter().any(|(good, value)| {
                !known_good(good) || recipe::fraction_value(Some(value)).is_err()
            })
            || work
                .outputs_milli
                .iter()
                .any(|(good, amount)| !known_good(good) || *amount == 0)
        {
            return Err(format!("{name}: invalid work in hand for {id}"));
        }
    }
    Ok(())
}

/// Check that no level of a loaded economy last switched in a year after the game's own, before the economy is installed.
///
/// # Errors
/// Returns a message naming the place, the building and the level whose year of last switch is after `year`.
pub fn validate_switch_years(state: &EconomyState, year: u16, month: u8) -> Result<(), String> {
    for place in &state.places {
        for building in &place.buildings {
            for record in &building.level_records {
                if let Some(switched) = record.last_switch
                    && (!(1..=12).contains(&switched.1) || switched > (year, month))
                {
                    return Err(format!(
                        "place {} building {} level {}: invalid last switch {switched:?} for game date {year}-{month}",
                        place.id, building.kind, record.number
                    ));
                }
                if let Some(paused) = record.paused_month
                    && (!(1..=12).contains(&paused.1) || paused > (year, month))
                {
                    return Err(format!(
                        "place {} building {} level {}: invalid paused month {paused:?} for game date {year}-{month}",
                        place.id, building.kind, record.number
                    ));
                }
            }
        }
    }
    Ok(())
}

pub(super) fn check_unpaid_accounts(
    rules: &Rules,
    definition: &BuildingType,
    method: &Method,
    record: &LevelRecord,
    level: &str,
) -> Result<(), String> {
    if record.paused
        && record
            .unpaid_work
            .values()
            .any(|amount| *amount != bigint::Big::default())
    {
        return Err(format!("{level}: paused level has non-zero unpaid work"));
    }
    let expected = seasonal_accounts(rules, definition, method);
    for good in expected.keys() {
        if !record.unpaid_work.contains_key(good) {
            return Err(format!("{level} good {good}: missing unpaid work account"));
        }
    }
    for good in record.unpaid_work.keys() {
        if !expected.contains_key(good) {
            return Err(format!(
                "{level} good {good}: unexpected unpaid work account"
            ));
        }
    }
    Ok(())
}

/// Check the saved records of a building's levels.
///
/// # Errors
/// Returns an error if a record does not fit the building or the rules.
#[expect(
    clippy::too_many_lines,
    reason = "The record checks report each invariant in validation order."
)]
pub fn check_level_records(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    name: &str,
) -> Result<(), String> {
    let mut counts = vec![0_u32; definition.methods.len()];
    let mut seen = vec![false; building.levels as usize];
    for record in &building.level_records {
        let level = format!("{name} level {}", record.number);
        let Some(method) = usize::try_from(record.method)
            .ok()
            .and_then(|index| definition.methods.get(index))
        else {
            return Err(format!(
                "{level}: method {} is not one of the building's",
                record.method
            ));
        };
        let ground = record.ground.as_deref();
        let fits = match method.resource.as_str() {
            "usable_land" => {
                ground.is_some_and(|ground| rules.terrain_order.iter().any(|t| t == ground))
            }
            "forest" => ground == Some("forest"),
            "bog" => ground == Some("bog"),
            "sea" | "none" => ground.is_none(),
            resource if land_claims::MATERIALS.contains(&resource) => ground.is_none(),
            _ => false,
        };
        if !fits
            || (method.herding.is_some()
                && !ground.is_some_and(|ground| {
                    method
                        .herding_terrain
                        .iter()
                        .any(|terrain| terrain == ground)
                }))
        {
            return Err(format!(
                "{level}: ground {} does not fit the {} method {}",
                ground.unwrap_or("(none)"),
                method.resource,
                method.id
            ));
        }
        check_unpaid_accounts(rules, definition, method, record, &level)?;
        if record.paused && method.grows {
            if !matches!((record.paydays_at_pause, record.paused_month), (Some(saved), Some((_, 1..=12))) if saved <= MATURE_PAYDAYS && saved == record.paydays)
            {
                return Err(format!("{level}: invalid saved growing pause"));
            }
        } else if record.paydays_at_pause.is_some() || record.paused_month.is_some() {
            return Err(format!("{level}: unexpected saved growing pause"));
        }
        if record.paydays > MATURE_PAYDAYS {
            return Err(format!(
                "{level}: {} completed paydays is more than {MATURE_PAYDAYS}",
                record.paydays
            ));
        }
        match seen.get_mut(record.number as usize) {
            Some(slot) if !*slot => *slot = true,
            Some(_) => return Err(format!("{level}: the number is used twice")),
            None => {
                return Err(format!(
                    "{level}: the number is not below the building's {} levels",
                    building.levels
                ));
            }
        }
        counts[record.method as usize] += 1;
    }
    if building.level_records.len() != building.levels as usize {
        return Err(format!(
            "{name}: {} level records for {} levels",
            building.level_records.len(),
            building.levels
        ));
    }
    let used = definition
        .methods
        .iter()
        .zip(&counts)
        .try_fold(0_u64, |sum, (method, count)| {
            sum.checked_add(u64::from(method.size_units) * u64::from(*count))
        })
        .ok_or_else(|| format!("{name}: capacity use overflow"))?;
    if used > u64::from(building.units) {
        return Err(format!(
            "{name}: used capacity {used} exceeds {} units",
            building.units
        ));
    }
    if counts != building.method_levels {
        return Err(format!(
            "{name}: the level records count {counts:?} by method, not the saved {:?}",
            building.method_levels
        ));
    }
    let (suitability, grazing) = derive_level_sums(rules, definition, &building.level_records)
        .map_err(|error| format!("{name}: {}", error.problem))?;
    let differs = |stored: &[u64], derived: &[u64]| {
        (0..stored.len().max(derived.len())).any(|index| {
            stored.get(index).copied().unwrap_or(0) != derived.get(index).copied().unwrap_or(0)
        })
    };
    // A building that can produce keeps the matrix whole, a row for each method and a value for each good, and the monthly step
    // refuses anything else; a building with no positions keeps nothing but zeros, in whatever shape.
    let has_positions = building.levels != 0;
    let stored_suitability = building
        .method_suitability
        .iter()
        .flatten()
        .copied()
        .collect::<Vec<_>>();
    let derived_suitability = suitability.iter().flatten().copied().collect::<Vec<_>>();
    if (has_positions && building.method_suitability != suitability)
        || differs(&stored_suitability, &derived_suitability)
    {
        return Err(format!(
            "{name}: the saved suitability sums are not those of the level records"
        ));
    }
    if !building.herds.is_empty() && building.herd_grazing_sums.len() != grazing.len() {
        return Err(format!(
            "{name}: the saved grazing sums are not one for each species"
        ));
    }
    if differs(&building.herd_grazing_sums, &grazing) {
        return Err(format!(
            "{name}: the saved grazing sums are not those of the level records"
        ));
    }
    Ok(())
}

/// Check the saved carries of a building's production.
///
/// # Errors
/// Returns an error if a carry does not fit the building or the rules.
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
pub fn check_production_carries(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    name: &str,
) -> Result<(), String> {
    for (method, goods) in &building.recipe_state.monthly_inputs {
        if usize::try_from(*method)
            .ok()
            .is_none_or(|index| index >= definition.methods.len())
            || goods.iter().any(|(good, value)| {
                usize::try_from(*good)
                    .ok()
                    .is_none_or(|index| index >= rules.goods.len())
                    || !value.is_valid()
            })
        {
            return Err(format!("{name}: invalid monthly recipe input rounding"));
        }
    }
    for rows in [
        &building.recipe_state.monthly_outputs,
        &building.recipe_state.monthly_containers,
    ] {
        for (level, goods) in rows {
            if !building
                .level_records
                .iter()
                .any(|record| record.number == *level)
                || goods.iter().any(|(good, value)| {
                    usize::try_from(*good)
                        .ok()
                        .is_none_or(|index| index >= rules.goods.len())
                        || !value.is_valid()
                })
            {
                return Err(format!("{name}: invalid monthly recipe level rounding"));
            }
        }
    }
    for (method_index, carries) in building.production_carries.iter().enumerate() {
        let method = definition
            .methods
            .get(method_index)
            .ok_or_else(|| format!("{name}: unknown method carry row"))?;
        for (good_index, carry) in carries.iter().enumerate() {
            let good = rules
                .goods
                .get(good_index)
                .ok_or_else(|| format!("{name}: unknown carry good"))?;
            if *carry >= daily_production::TICKS_PER_UNIT {
                return Err(format!(
                    "{name} method {} good {}: carry {} is invalid for fixed tick {}",
                    method.id,
                    good.id,
                    carry,
                    daily_production::TICKS_PER_UNIT
                ));
            }
        }
    }
    for record in &building.level_records {
        if record.shear_month.factor_pm().is_none() {
            return Err(format!(
                "{name} level {}: invalid shearing tools basis",
                record.number
            ));
        }
        if record
            .unpaid_month
            .iter()
            .any(|(good, basis)| !record.unpaid_work.contains_key(good) || !basis.is_valid())
        {
            return Err(format!(
                "{name} level {}: invalid monthly unpaid-work basis",
                record.number
            ));
        }
        let method = definition
            .methods
            .get(usize::try_from(record.method).unwrap_or(usize::MAX))
            .ok_or_else(|| format!("{name}: a level record names no method"))?;
        for (good, carry) in &record.byproduct_carries {
            if !method
                .weight_byproducts
                .iter()
                .any(|byproduct| byproduct.good == *good)
                || recipe::fraction_value(Some(carry)).is_err()
            {
                return Err(format!(
                    "{name} level {} good {good}: carry is invalid",
                    record.number
                ));
            }
        }
    }
    if building.levels != 0
        && (building.production_carries.len() != definition.methods.len()
            || building
                .production_carries
                .iter()
                .any(|carries| carries.len() != rules.goods.len()))
    {
        return Err(format!(
            "{name}: the saved production carries do not match the methods and goods"
        ));
    }
    Ok(())
}
