//! Milk and goods recipe settlement, output credit, and internal receipts.

use super::{
    BigInt, BuildingState, DataError, ExactRatio, Rules, fraction_value, missing_data,
    split_fraction, zero,
};

#[cfg(test)]
use super::{
    BTreeMap, BuildingType, Candidate, JobPool, RecipeInput, allocate, method_uses_input,
    mixed_inputs,
};

/// Settle milk recipes after the month's herd step. Each head-month is shared
/// by the building's milking methods and does not remove a live head.
#[cfg(test)]
#[expect(clippy::too_many_arguments, reason = "Test uses a complete snapshot")]
pub(crate) fn settle_milk(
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
    settle_milk_exact(
        rules, definition, building, pools, &staffed, day_scale, month_days, manager_pm, month,
        prices, output, None,
    )
}

#[cfg(test)]
#[expect(clippy::too_many_arguments, reason = "Test uses a complete snapshot")]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn settle_milk_exact(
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
    shared_head_months: Option<&mut Vec<ExactRatio>>,
) -> Result<(), DataError> {
    let Some(culture) = building.recipe_state.culture.as_deref() else {
        return Ok(());
    };
    if prices.len() != rules.goods.len()
        || output.len() != rules.goods.len()
        || day_scale == 0
        || !(1..=12).contains(&month)
    {
        return Err(missing_data(
            "recipe.milk".into(),
            "invalid prices, output or month",
        ));
    }
    let mut local_head_months;
    let head_months = if let Some(shared) = shared_head_months {
        shared
    } else {
        local_head_months = building
            .herds
            .iter()
            .map(|heads| ExactRatio::from(*heads))
            .collect::<Vec<_>>();
        &mut local_head_months
    };
    let mut made = BTreeMap::<usize, ExactRatio>::new();
    for (method_index, method) in definition.methods.iter().enumerate() {
        if mixed_inputs(method) {
            continue;
        }
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        if !method
            .recipes
            .iter()
            .any(|recipe| matches!(recipe.input, RecipeInput::Milk(_)))
        {
            continue;
        }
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
                BigInt::from(day_scale) * 1000,
            );
        let mut candidates = Vec::new();
        let mut mapping = Vec::new();
        for recipe in &method.recipes {
            let RecipeInput::Milk(species) = &recipe.input else {
                continue;
            };
            if !rules.peoples.milks(culture, species) {
                continue;
            }
            let Some(species_index) = rules
                .herd_species
                .iter()
                .position(|item| item.animal == *species)
            else {
                return Err(missing_data("recipe.milk".into(), "unknown species"));
            };
            let share = if let Some(season) = &recipe.season {
                *rules
                    .seasons
                    .get(season)
                    .and_then(|shares| shares.get(usize::from(month - 1)))
                    .ok_or_else(|| missing_data("recipe.milk".into(), "missing season"))?
            } else {
                1000
            };
            if share == 0 {
                continue;
            }
            let gives = crate::herd_condition::share_pm(
                building.recipe_state.conditions.points(species_index),
                crate::herd_condition::Give::Milk,
            );
            let mut value = BigInt::from(0);
            let mut outputs = Vec::new();
            for (id, amount) in &recipe.outputs_milli {
                let good = rules
                    .goods
                    .iter()
                    .position(|item| item.id == *id)
                    .ok_or_else(|| missing_data("recipe.milk".into(), "unknown output"))?;
                let scaled = BigInt::from(*amount) * BigInt::from(share);
                value += &scaled * BigInt::from(prices[good]);
                outputs.push((good, scaled * BigInt::from(gives)));
            }
            let limit = head_months.get(species_index).cloned().ok_or_else(|| {
                missing_data("recipe.milk".into(), "herd dimensions do not match")
            })?;
            candidates.push(Candidate {
                input: Some(species_index),
                limit,
                work_per_unit: ExactRatio::from_signed(i128::from(recipe.work_milli), 1000),
                output_value: ExactRatio::new(value, 1000.into()),
            });
            mapping.push(outputs);
        }
        let used = allocate(capacity, &candidates, head_months)?;
        for (quantity, outputs) in used.into_iter().zip(mapping) {
            for (good, scaled) in outputs {
                *made.entry(good).or_insert_with(|| ExactRatio::ZERO) +=
                    &quantity * ExactRatio::new(scaled, 1_000_000.into());
            }
        }
    }
    for (good, amount) in made {
        let id = &rules.goods[good].id;
        let prior = building
            .recipe_state
            .output_milli
            .get(id)
            .copied()
            .unwrap_or(0);
        let milli = amount.to_integer() + BigInt::from(prior);
        let milli = u128::try_from(milli)
            .map_err(|_| missing_data("recipe.output".into(), "output overflow"))?;
        let whole = u64::try_from(milli / 1000)
            .map_err(|_| missing_data("recipe.output".into(), "output overflow"))?;
        output[good] = output[good]
            .checked_add(whole)
            .ok_or_else(|| missing_data("recipe.output".into(), "output overflow"))?;
        building
            .recipe_state
            .output_milli
            .insert(id.clone(), (milli % 1000) as u64);
    }
    Ok(())
}

pub(crate) fn credit_output(
    rules: &Rules,
    building: &mut BuildingState,
    output: &mut [u64],
    id: &str,
    milli: u64,
) -> Result<(), DataError> {
    let index = rules
        .goods
        .iter()
        .position(|good| good.id == id)
        .ok_or_else(|| missing_data("recipe.output".into(), "unknown output"))?;
    let carry = building
        .recipe_state
        .output_milli
        .entry(id.into())
        .or_default();
    let total = u128::from(*carry) + u128::from(milli);
    let whole = u64::try_from(total / 1000)
        .map_err(|_| missing_data("recipe.output".into(), "output overflow"))?;
    *carry = (total % 1000) as u64;
    output[index] = output[index]
        .checked_add(whole)
        .ok_or_else(|| missing_data("recipe.output".into(), "output overflow"))?;
    Ok(())
}

/// Remove internally consumed production from a forecast's routed output, retaining exact carry.
pub(crate) fn net_internal_outputs(
    rules: &Rules,
    building: &mut BuildingState,
    output: &mut [u64],
    consumed: &[ExactRatio],
) -> Result<(), DataError> {
    if output.len() != rules.goods.len() || consumed.len() != output.len() {
        return Err(missing_data(
            "recipe.forecast".into(),
            "internal output dimensions differ",
        ));
    }
    for (index, amount) in consumed.iter().enumerate() {
        if amount == &zero() {
            continue;
        }
        let id = &rules.goods[index].id;
        let gross = ExactRatio::from_integer(
            BigInt::from(output[index]) * 1000
                + BigInt::from(
                    building
                        .recipe_state
                        .output_milli
                        .get(id)
                        .copied()
                        .unwrap_or(0),
                ),
        ) + fraction_value(building.recipe_state.output_fractions.get(id))?;
        let net = (&gross - amount).max(zero());
        let (whole_milli, fraction) = split_fraction(&net)?;
        output[index] = whole_milli / 1000;
        let carry = whole_milli % 1000;
        if carry == 0 {
            building.recipe_state.output_milli.remove(id);
        } else {
            building.recipe_state.output_milli.insert(id.clone(), carry);
        }
        if let Some(fraction) = fraction {
            building
                .recipe_state
                .output_fractions
                .insert(id.clone(), fraction);
        } else {
            building.recipe_state.output_fractions.remove(id);
        }
    }
    Ok(())
}

/// Settle divisible good-input recipes against one stock and pantry ledger.
/// Returns the whole input units opened from stock, in goods order.
#[cfg(test)]
#[expect(clippy::too_many_arguments, reason = "Test uses a complete snapshot")]
pub(crate) fn settle_goods(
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
) -> Result<Vec<u64>, DataError> {
    let staffed = staffed
        .iter()
        .map(|amount| ExactRatio::from(*amount))
        .collect::<Vec<_>>();
    settle_goods_exact(
        rules, definition, building, pools, &staffed, day_scale, month_days, manager_pm, month,
        prices, output,
    )
}

#[cfg(test)]
#[expect(clippy::too_many_arguments, reason = "Test uses a complete snapshot")]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn settle_goods_exact(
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
) -> Result<Vec<u64>, DataError> {
    let goods = rules.goods.len();
    if day_scale == 0
        || !(1..=12).contains(&month)
        || prices.len() != goods
        || output.len() != goods
        || building.stock.len() != goods
    {
        return Err(missing_data("recipe.goods".into(), "invalid dimensions"));
    }
    let mut opened = vec![0_u64; goods];
    for (method_index, method) in definition.methods.iter().enumerate() {
        if mixed_inputs(method) {
            continue;
        }
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        if !method
            .recipes
            .iter()
            .any(|item| matches!(item.input, RecipeInput::Good(_)))
        {
            continue;
        }
        let days =
            crate::attributed_job_days_exact(definition, building, pools, staffed, producer)?;
        let mut capacity = building
            .level_records
            .iter()
            .zip(days)
            .filter(|(record, _)| !record.paused && record.method as usize == method_index)
            .fold(zero(), |sum, (_, days)| sum + days)
            * ExactRatio::new(
                BigInt::from(month_days) * BigInt::from(manager_pm),
                BigInt::from(day_scale) * 1000,
            );
        for pantry_phase in [true, false] {
            let mut ledger = rules
                .goods
                .iter()
                .enumerate()
                .map(|(index, good)| {
                    if pantry_phase {
                        ExactRatio::new(
                            BigInt::from(
                                building
                                    .recipe_state
                                    .pantry_milli
                                    .get(&good.id)
                                    .copied()
                                    .unwrap_or(0),
                            ),
                            1000.into(),
                        )
                    } else {
                        ExactRatio::from(building.stock[index])
                    }
                })
                .collect::<Vec<_>>();
            let mut candidates = Vec::new();
            let mut mapping = Vec::new();
            for item in &method.recipes {
                let RecipeInput::Good(id) = &item.input else {
                    continue;
                };
                if item.season.as_ref().is_some_and(|season| {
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
                let input = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(|| missing_data("recipe.goods".into(), "unknown input"))?;
                let mut value = BigInt::from(0);
                for (name, amount) in &item.outputs_milli {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| good.id == *name)
                        .ok_or_else(|| missing_data("recipe.goods".into(), "unknown output"))?;
                    value += BigInt::from(*amount) * BigInt::from(prices[good]);
                }
                candidates.push(Candidate {
                    input: Some(input),
                    limit: ledger[input].clone(),
                    work_per_unit: ExactRatio::new(
                        BigInt::from(item.work_milli),
                        BigInt::from(1000) * BigInt::from(item.input_units),
                    ),
                    output_value: ExactRatio::new(value, BigInt::from(item.input_units)),
                });
                mapping.push((input, item));
            }
            let used = allocate(capacity.clone(), &candidates, &mut ledger)?;
            let mut drawn = vec![0_u64; goods];
            for ((quantity, (input, item)), candidate) in
                used.into_iter().zip(mapping).zip(&candidates)
            {
                let milli = u64::try_from((&quantity * ExactRatio::from(1000)).to_integer())
                    .map_err(|_| missing_data("recipe.goods".into(), "input overflow"))?;
                drawn[input] = drawn[input]
                    .checked_add(milli)
                    .ok_or_else(|| missing_data("recipe.goods".into(), "input overflow"))?;
                capacity -=
                    ExactRatio::from_signed(i128::from(milli), 1000) * &candidate.work_per_unit;
                for (name, amount) in &item.outputs_milli {
                    let made = u64::try_from(
                        u128::from(milli) * u128::from(*amount)
                            / (1000 * u128::from(item.input_units)),
                    )
                    .map_err(|_| missing_data("recipe.goods".into(), "output overflow"))?;
                    credit_output(rules, building, output, name, made)?;
                }
            }
            for (index, amount) in drawn
                .into_iter()
                .enumerate()
                .filter(|(_, amount)| *amount > 0)
            {
                let id = &rules.goods[index].id;
                let pantry = building
                    .recipe_state
                    .pantry_milli
                    .entry(id.clone())
                    .or_default();
                if pantry_phase {
                    *pantry = pantry
                        .checked_sub(amount)
                        .ok_or_else(|| missing_data("recipe.goods".into(), "pantry underflow"))?;
                } else {
                    let units = amount.div_ceil(1000);
                    building.stock[index] = building.stock[index]
                        .checked_sub(units)
                        .ok_or_else(|| missing_data("recipe.goods".into(), "stock underflow"))?;
                    opened[index] = opened[index]
                        .checked_add(units)
                        .ok_or_else(|| missing_data("recipe.goods".into(), "input overflow"))?;
                    let remainder = u64::try_from(u128::from(units) * 1000 - u128::from(amount))
                        .map_err(|_| missing_data("recipe.goods".into(), "pantry overflow"))?;
                    *pantry = pantry
                        .checked_add(remainder)
                        .ok_or_else(|| missing_data("recipe.goods".into(), "pantry overflow"))?;
                }
            }
        }
    }
    let expired = building
        .recipe_state
        .pantry_milli
        .keys()
        .chain(building.recipe_state.pantry_fractions.keys())
        .filter(|id| {
            !building
                .level_records
                .iter()
                .filter(|record| !record.paused)
                .any(|record| {
                    definition
                        .methods
                        .get(record.method as usize)
                        .is_some_and(|method| {
                            rules
                                .goods
                                .iter()
                                .find(|good| &good.id == *id)
                                .is_some_and(|good| method_uses_input(method, good))
                        })
                })
        })
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    for id in expired {
        let amount = building.recipe_state.pantry_milli.remove(&id).unwrap_or(0);
        let good = rules
            .goods
            .iter()
            .position(|item| item.id == id)
            .and_then(|index| u32::try_from(index).ok())
            .ok_or_else(|| missing_data("recipe.loss".into(), "unknown pantry good"))?;
        building.recipe_state.pantry_spoilage.set(good, 0);
        let exact = fraction_value(building.recipe_state.pantry_fractions.remove(&id).as_ref())?
            + fraction_value(building.recipe_state.spoiled_fractions.get(&id))?;
        let (extra, fraction) = split_fraction(&exact)?;
        if let Some(fraction) = fraction {
            building
                .recipe_state
                .spoiled_fractions
                .insert(id.clone(), fraction);
        } else {
            building.recipe_state.spoiled_fractions.remove(&id);
        }
        let lost = building.recipe_state.spoiled_milli.entry(id).or_default();
        *lost = lost
            .checked_add(amount)
            .and_then(|value| value.checked_add(extra))
            .ok_or_else(|| missing_data("recipe.loss".into(), "loss overflow"))?;
    }
    Ok(opened)
}
