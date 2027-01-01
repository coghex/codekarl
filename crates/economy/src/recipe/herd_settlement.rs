//! Butchering and shearing settlement and exact carcass work in hand.

use super::{
    BTreeMap, DataError, ExactRatio, WorkInHand, fraction_value, missing_data, split_fraction, zero,
};

#[cfg(test)]
use super::{
    BigInt, BuildingState, BuildingType, JobPool, RecipeInput, Rules, credit_output, herd_maximums,
    herd_standard_level, mixed_inputs,
};

#[cfg(test)]
fn spend_carcass(
    rules: &Rules,
    building: &mut BuildingState,
    output: &mut [u64],
    work: &mut WorkInHand,
    capacity: &mut u64,
) -> Result<(), DataError> {
    if work.work_milli == 0 {
        return Err(missing_data("recipe.work".into(), "empty work in hand"));
    }
    let spent = (*capacity).min(work.work_milli);
    for (good, remaining) in &mut work.outputs_milli {
        let made =
            u64::try_from(u128::from(*remaining) * u128::from(spent) / u128::from(work.work_milli))
                .map_err(|_| missing_data("recipe.work".into(), "output overflow"))?;
        *remaining -= made;
        credit_output(rules, building, output, good, made)?;
    }
    work.outputs_milli.retain(|_, amount| *amount != 0);
    work.work_milli -= spent;
    *capacity -= spent;
    Ok(())
}

pub(super) fn exact_carcass_work(work: &WorkInHand) -> Result<ExactRatio, DataError> {
    Ok(ExactRatio::from(work.work_milli) + fraction_value(work.work_fraction.as_ref())?)
}

pub(super) fn exact_carcass_output(work: &WorkInHand, id: &str) -> Result<ExactRatio, DataError> {
    Ok(
        ExactRatio::from_integer(work.outputs_milli.get(id).copied().unwrap_or(0).into())
            + fraction_value(work.output_fractions.get(id))?,
    )
}

pub(super) fn spend_carcass_exact(
    work: &mut WorkInHand,
    capacity: &mut ExactRatio,
    made: &mut BTreeMap<String, ExactRatio>,
) -> Result<ExactRatio, DataError> {
    let remaining = exact_carcass_work(work)?;
    if remaining <= zero() {
        return Err(missing_data("recipe.work".into(), "empty work in hand"));
    }
    let thousand = ExactRatio::from(1000_u64);
    let capacity_milli = capacity.clone() * &thousand;
    if capacity_milli >= remaining {
        for (id, whole) in std::mem::take(&mut work.outputs_milli) {
            *made.entry(id).or_insert_with(zero) += ExactRatio::from(whole);
        }
        for (id, fraction) in std::mem::take(&mut work.output_fractions) {
            let value = fraction_value(Some(&fraction))?;
            *made.entry(id).or_insert_with(zero) += value;
        }
        work.work_milli = 0;
        work.work_fraction = None;
        let days = remaining / thousand;
        *capacity -= &days;
        return Ok(days);
    }
    let spent = capacity_milli;
    let ids = work
        .outputs_milli
        .keys()
        .chain(work.output_fractions.keys())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    for id in ids {
        let available = exact_carcass_output(work, &id)?;
        let produced = &available * &spent / &remaining;
        let (whole, fraction) = split_fraction(&(available - &produced))?;
        if whole == 0 {
            work.outputs_milli.remove(&id);
        } else {
            work.outputs_milli.insert(id.clone(), whole);
        }
        if let Some(fraction) = fraction {
            work.output_fractions.insert(id.clone(), fraction);
        } else {
            work.output_fractions.remove(&id);
        }
        *made.entry(id).or_insert_with(zero) += produced;
    }
    let (whole, fraction) = split_fraction(&(remaining - &spent))?;
    work.work_milli = whole;
    work.work_fraction = fraction;
    let days = spent / thousand;
    *capacity -= &days;
    Ok(days)
}

/// Settle whole-head recipes, finishing an opened carcass before taking a new head.
#[cfg(test)]
#[expect(clippy::too_many_arguments, reason = "Test uses a complete snapshot")]
pub(crate) fn settle_butchering(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[u64],
    day_scale: u64,
    month_days: u64,
    manager_pm: u64,
    month: u8,
    prices: &[u64],
    output: &mut [u64],
    slaughter: &mut [u64],
) -> Result<(), DataError> {
    let staffed = staffed
        .iter()
        .map(|amount| ExactRatio::from(*amount))
        .collect::<Vec<_>>();
    settle_butchering_exact(
        rules, definition, building, pools, &staffed, day_scale, month_days, manager_pm, month,
        prices, output, slaughter, None,
    )
}

#[cfg(test)]
#[expect(clippy::too_many_arguments, reason = "Test uses a complete snapshot")]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn settle_butchering_exact(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    day_scale: u64,
    month_days: u64,
    manager_pm: u64,
    month: u8,
    prices: &[u64],
    output: &mut [u64],
    slaughter: &mut [u64],
    limits: Option<&[Option<u64>]>,
) -> Result<(), DataError> {
    if day_scale == 0
        || !(1..=12).contains(&month)
        || prices.len() != rules.goods.len()
        || output.len() != rules.goods.len()
        || slaughter.len() != rules.herd_species.len()
    {
        return Err(missing_data("recipe.butcher".into(), "invalid dimensions"));
    }
    let computed_limits;
    let soft_limits = if let Some(limits) = limits {
        limits
    } else {
        computed_limits = herd_maximums(rules, building)?;
        &computed_limits
    };
    if soft_limits.len() != rules.herd_species.len() {
        return Err(missing_data(
            "recipe.butcher".into(),
            "herd limit dimensions do not match",
        ));
    }
    let culture = building.recipe_state.culture.clone();
    for (method_index, method) in definition.methods.iter().enumerate() {
        if mixed_inputs(method) {
            continue;
        }
        if !method
            .recipes
            .iter()
            .any(|recipe| matches!(recipe.input, RecipeInput::Butcher(_)))
        {
            continue;
        }
        let working = building
            .level_records
            .iter()
            .any(|record| !record.paused && record.method as usize == method_index);
        if !working {
            if let Some(spoiled) = building.recipe_state.work_in_hand.remove(&method.id) {
                for (id, amount) in spoiled.outputs_milli {
                    let loss = building.recipe_state.spoiled_milli.entry(id).or_default();
                    *loss = loss
                        .checked_add(amount)
                        .ok_or_else(|| missing_data("recipe.loss".into(), "loss overflow"))?;
                }
            }
            continue;
        }
        let producer = method
            .producer
            .as_deref()
            .ok_or_else(|| missing_data("recipe.butcher".into(), "missing producer"))?;
        let days =
            crate::attributed_job_days_exact(definition, building, pools, staffed, producer)?;
        let capacity = building
            .level_records
            .iter()
            .zip(days)
            .filter(|(record, _)| !record.paused && record.method as usize == method_index)
            .fold(ExactRatio::ZERO, |sum, (_, days)| sum + days)
            * ExactRatio::new(
                BigInt::from(month_days) * BigInt::from(manager_pm),
                BigInt::from(day_scale),
            );
        let mut capacity = u64::try_from(capacity.to_integer())
            .map_err(|_| missing_data("recipe.butcher".into(), "capacity overflow"))?;
        if let Some(mut work) = building.recipe_state.work_in_hand.remove(&method.id) {
            spend_carcass(rules, building, output, &mut work, &mut capacity)?;
            if work.work_milli != 0 {
                building
                    .recipe_state
                    .work_in_hand
                    .insert(method.id.clone(), work);
                continue;
            }
        }
        let mut eligible = Vec::new();
        for recipe in &method.recipes {
            let RecipeInput::Butcher(species) = &recipe.input else {
                continue;
            };
            if recipe.season.as_ref().is_some_and(|season| {
                rules
                    .seasons
                    .get(season)
                    .and_then(|shares| shares.get(usize::from(month - 1)))
                    .copied()
                    .unwrap_or(0)
                    == 0
            }) {
                continue;
            }
            if !culture
                .as_deref()
                .is_some_and(|culture| rules.peoples.eats(culture, species))
            {
                continue;
            }
            let species_index = rules
                .herd_species
                .iter()
                .position(|item| item.animal == *species)
                .ok_or_else(|| missing_data("recipe.butcher".into(), "unknown species"))?;
            let animal_good = rules
                .goods
                .iter()
                .position(|good| good.id == *species)
                .ok_or_else(|| missing_data("recipe.butcher".into(), "missing animal good"))?;
            let points = building.recipe_state.conditions.points(species_index);
            let gives = crate::herd_condition::carcass_milli(rules, &recipe.outputs_milli, points);
            let mut value = BigInt::from(0);
            for (good, amount) in &gives {
                let index = rules
                    .goods
                    .iter()
                    .position(|item| item.id == *good)
                    .ok_or_else(|| missing_data("recipe.butcher".into(), "unknown output"))?;
                value += BigInt::from(*amount) * BigInt::from(prices[index]);
            }
            if value
                <= BigInt::from(crate::herd_condition::worth(prices[animal_good], points)) * 1000
            {
                continue;
            }
            eligible.push((species_index, recipe, value));
        }
        eligible.sort_by(|(_, a, value_a), (_, b, value_b)| {
            (value_b * BigInt::from(a.work_milli)).cmp(&(value_a * BigInt::from(b.work_milli)))
        });
        for (species_index, recipe, _) in eligible {
            let limit = herd_standard_level(rules, soft_limits[species_index].unwrap_or(0));
            let gives = crate::herd_condition::carcass_milli(
                rules,
                &recipe.outputs_milli,
                building.recipe_state.conditions.points(species_index),
            );
            while capacity > 0 && building.herds[species_index] > limit {
                let species = &rules.herd_species[species_index].animal;
                let heads = building.herds[species_index];
                if let Some(total) = building.recipe_state.fleece.get_mut(species) {
                    *total -=
                        u64::try_from(u128::from(*total) / u128::from(heads)).expect("share fits");
                }
                building.herds[species_index] -= 1;
                slaughter[species_index] = slaughter[species_index]
                    .checked_add(1)
                    .ok_or_else(|| missing_data("recipe.butcher".into(), "slaughter overflow"))?;
                let mut work = WorkInHand {
                    species: species.clone(),
                    work_milli: recipe.work_milli,
                    outputs_milli: gives.clone(),
                    ..WorkInHand::default()
                };
                spend_carcass(rules, building, output, &mut work, &mut capacity)?;
                if work.work_milli != 0 {
                    building
                        .recipe_state
                        .work_in_hand
                        .insert(method.id.clone(), work);
                    break;
                }
            }
            if building.recipe_state.work_in_hand.contains_key(&method.id) {
                break;
            }
        }
    }
    Ok(())
}

/// Drain available fleece in season, then discard the unshorn remainder at season end.
#[cfg(test)]
#[expect(clippy::too_many_arguments, reason = "Test uses a complete snapshot")]
pub(crate) fn settle_shearing(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[u64],
    day_scale: u64,
    month_days: u64,
    manager_pm: u64,
    month: u8,
    prices: &[u64],
    output: &mut [u64],
) -> Result<(), DataError> {
    let staffed = staffed
        .iter()
        .map(|amount| ExactRatio::from(*amount))
        .collect::<Vec<_>>();
    settle_shearing_exact(
        rules, definition, building, pools, &staffed, day_scale, month_days, manager_pm, month,
        prices, output,
    )
}

#[cfg(test)]
#[expect(clippy::too_many_arguments, reason = "Test uses a complete snapshot")]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn settle_shearing_exact(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    day_scale: u64,
    month_days: u64,
    manager_pm: u64,
    month: u8,
    prices: &[u64],
    output: &mut [u64],
) -> Result<(), DataError> {
    if day_scale == 0 || prices.len() != rules.goods.len() || output.len() != rules.goods.len() {
        return Err(missing_data("recipe.shear".into(), "invalid dimensions"));
    }
    for (method_index, method) in definition.methods.iter().enumerate() {
        if mixed_inputs(method) {
            continue;
        }
        if !method
            .recipes
            .iter()
            .any(|recipe| matches!(recipe.input, RecipeInput::Shear(_)))
        {
            continue;
        }
        let producer = method
            .producer
            .as_deref()
            .ok_or_else(|| missing_data("recipe.shear".into(), "missing producer"))?;
        let days =
            crate::attributed_job_days_exact(definition, building, pools, staffed, producer)?;
        let mut capacity = building
            .level_records
            .iter()
            .zip(days)
            .filter(|(record, _)| !record.paused && record.method as usize == method_index)
            .fold(ExactRatio::ZERO, |sum, (_, days)| sum + days)
            * ExactRatio::new(
                BigInt::from(month_days) * BigInt::from(manager_pm),
                BigInt::from(day_scale),
            );
        let mut candidates = Vec::new();
        for recipe in &method.recipes {
            let RecipeInput::Shear(species) = &recipe.input else {
                continue;
            };
            if recipe.season.as_ref().is_some_and(|season| {
                rules
                    .seasons
                    .get(season)
                    .and_then(|shares| shares.get(usize::from(month - 1)))
                    .copied()
                    .unwrap_or(0)
                    == 0
            }) {
                continue;
            }
            let species_index = rules
                .herd_species
                .iter()
                .position(|item| item.animal == *species)
                .ok_or_else(|| missing_data("recipe.shear".into(), "unknown species"))?;
            if !rules.herd_species[species_index]
                .shearing_months
                .contains(&month)
            {
                continue;
            }
            let heads = building.herds.get(species_index).copied().unwrap_or(0);
            let fleece = building
                .recipe_state
                .fleece
                .get(species)
                .copied()
                .unwrap_or(0);
            if heads == 0 || fleece == 0 {
                continue;
            }
            let mut output_value = BigInt::from(0);
            for (id, amount) in &recipe.outputs_milli {
                let good = rules
                    .goods
                    .iter()
                    .position(|item| item.id == *id)
                    .ok_or_else(|| missing_data("recipe.shear".into(), "unknown output"))?;
                output_value += BigInt::from(*amount) * BigInt::from(prices[good]);
            }
            let rate = ExactRatio::new(
                output_value * BigInt::from(fleece),
                BigInt::from(heads) * BigInt::from(recipe.work_milli),
            );
            candidates.push((species_index, recipe, rate));
        }
        candidates.sort_by(|a, b| b.2.cmp(&a.2));
        for (species_index, recipe, _) in candidates {
            let species = &rules.herd_species[species_index].animal;
            let heads = building.herds[species_index];
            let fleece = building
                .recipe_state
                .fleece
                .get(species)
                .copied()
                .unwrap_or(0);
            if heads == 0 || fleece == 0 {
                continue;
            }
            let full_work = BigInt::from(heads) * BigInt::from(recipe.work_milli);
            let drain =
                (&capacity * ExactRatio::new(BigInt::from(fleece), full_work.clone())).to_integer();
            let drain = u64::try_from(drain).unwrap_or(u64::MAX).min(fleece);
            capacity -= ExactRatio::new(BigInt::from(drain) * full_work, BigInt::from(fleece));
            building
                .recipe_state
                .fleece
                .insert(species.clone(), fleece - drain);
            for (id, amount) in &recipe.outputs_milli {
                let made = u64::try_from(u128::from(*amount) * u128::from(drain) / 12_000)
                    .map_err(|_| missing_data("recipe.shear".into(), "output overflow"))?;
                credit_output(rules, building, output, id, made)?;
            }
        }
    }
    for species in &rules.herd_species {
        if species.shearing_months.last() == Some(&month) {
            building.recipe_state.fleece.remove(&species.animal);
        }
    }
    Ok(())
}
