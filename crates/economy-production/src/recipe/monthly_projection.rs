//! Monthly food and goods projections and forecast stock preparation.

use super::{
    BTreeMap, BigInt, BuildingState, BuildingType, Cutting, DataError, ExactRatio, ForecastTrace,
    JobPool, RecipeInput, Rules, missing_data, settle_all_exact_with_nominal, zero,
};

#[cfg(test)]
use super::{
    Candidate, ValuedWork, allocate, allocation_order, attribute_level_values, herd_maximums,
    herd_standard_level,
};

/// Value the full-staffing milk allocation, filling working records before paused ones.
#[cfg(test)]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn monthly_milk_values(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    month: u8,
    month_days: u64,
    prices: &[u64],
) -> Result<Vec<ExactRatio>, DataError> {
    if !(1..=12).contains(&month) || prices.len() != rules.goods.len() {
        return Err(missing_data(
            "recipe.forecast".into(),
            "invalid month or prices",
        ));
    }
    let mut values = vec![zero(); building.level_records.len()];
    let Some(culture) = building.recipe_state.culture.as_deref() else {
        return Ok(values);
    };
    let mut heads = building
        .herds
        .iter()
        .map(|head| ExactRatio::from(*head))
        .collect::<Vec<_>>();
    for (method_index, method) in definition.methods.iter().enumerate() {
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        let Some(job) = method.jobs.iter().find(|job| job.id == producer) else {
            continue;
        };
        let mut records = building
            .level_records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.method as usize == method_index)
            .collect::<Vec<_>>();
        records.sort_by_key(|(index, record)| (record.paused, *index));
        if records.is_empty() {
            continue;
        }
        let capacity =
            ExactRatio::from_integer(BigInt::from(job.places) * BigInt::from(month_days));
        let mut candidates = Vec::new();
        for recipe in &method.recipes {
            let RecipeInput::Milk(species) = &recipe.input else {
                continue;
            };
            if !rules.peoples.milks(culture, species) {
                continue;
            }
            let species_index = rules
                .herd_species
                .iter()
                .position(|item| item.animal == *species)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown species"))?;
            let share = if let Some(season) = &recipe.season {
                *rules
                    .seasons
                    .get(season)
                    .and_then(|curve| curve.get(usize::from(month - 1)))
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown season"))?
            } else {
                1000
            };
            if share == 0 {
                continue;
            }
            let mut value = BigInt::from(0);
            for (name, amount) in &recipe.outputs_milli {
                let index = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *name)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown output"))?;
                value += BigInt::from(*amount) * BigInt::from(share) * BigInt::from(prices[index]);
            }
            let limit = heads.get(species_index).cloned().ok_or_else(|| {
                missing_data("recipe.forecast".into(), "herd dimensions do not match")
            })?;
            candidates.push(Candidate {
                input: Some(species_index),
                limit,
                work_per_unit: ExactRatio::from_signed(i128::from(recipe.work_milli), 1000),
                output_value: ExactRatio::new(value, 1_000_000.into()),
            });
        }
        let used = allocate(
            &capacity * BigInt::from(records.len()),
            &candidates,
            &mut heads,
        )?;
        let batches = allocation_order(&candidates)
            .into_iter()
            .filter_map(|index| {
                let amount = &used[index];
                if amount == &zero() {
                    return None;
                }
                let work = amount * &candidates[index].work_per_unit;
                Some(ValuedWork {
                    total_work: work.clone(),
                    worked: work,
                    output_value: amount * &candidates[index].output_value,
                    input_value: zero(),
                })
            })
            .collect::<Vec<_>>();
        let attributed = attribute_level_values(&vec![capacity; records.len()], &batches)?;
        for ((index, _), value) in records.into_iter().zip(attributed) {
            values[index] = value;
        }
    }
    Ok(values)
}

/// Value full-staffing butchering, charging each newly opened head once.
#[cfg(test)]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn monthly_butcher_values(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    month: u8,
    month_days: u64,
    prices: &[u64],
) -> Result<Vec<ExactRatio>, DataError> {
    if !(1..=12).contains(&month) || prices.len() != rules.goods.len() {
        return Err(missing_data(
            "recipe.forecast".into(),
            "invalid month or prices",
        ));
    }
    let mut values = vec![zero(); building.level_records.len()];
    if !building.level_records.iter().any(|record| {
        definition
            .methods
            .get(record.method as usize)
            .is_some_and(|method| {
                method
                    .recipes
                    .iter()
                    .any(|recipe| matches!(recipe.input, RecipeInput::Butcher(_)))
            })
    }) {
        return Ok(values);
    }
    let mut heads = building.herds.clone();
    let limits = herd_maximums(rules, building)?;
    let price_outputs = |outputs: &BTreeMap<String, u64>| -> Result<ExactRatio, DataError> {
        let mut value = BigInt::from(0);
        for (name, quantity) in outputs {
            let index = rules
                .goods
                .iter()
                .position(|good| good.id == *name)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown output"))?;
            value += BigInt::from(*quantity) * BigInt::from(prices[index]);
        }
        Ok(ExactRatio::new(value, 1000.into()))
    };
    for (method_index, method) in definition.methods.iter().enumerate() {
        if !method
            .recipes
            .iter()
            .any(|recipe| matches!(recipe.input, RecipeInput::Butcher(_)))
        {
            continue;
        }
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        let Some(job) = method.jobs.iter().find(|job| job.id == producer) else {
            continue;
        };
        let mut records = building
            .level_records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.method as usize == method_index)
            .collect::<Vec<_>>();
        records.sort_by_key(|(index, record)| (record.paused, *index));
        if records.is_empty() {
            continue;
        }
        let per_level =
            ExactRatio::from_integer(BigInt::from(job.places) * BigInt::from(month_days));
        let mut remaining = &per_level * BigInt::from(records.len());
        let mut batches = Vec::new();
        if let Some(in_hand) = building.recipe_state.work_in_hand.get(&method.id) {
            let work = ExactRatio::from_signed(i128::from(in_hand.work_milli), 1000);
            let worked = work.clone().min(remaining.clone());
            if worked > zero() {
                batches.push(ValuedWork {
                    total_work: work.clone(),
                    worked: worked.clone(),
                    output_value: price_outputs(&in_hand.outputs_milli)?,
                    input_value: zero(),
                });
                remaining -= worked;
            }
        }
        let mut candidates = Vec::new();
        for recipe in &method.recipes {
            let RecipeInput::Butcher(species) = &recipe.input else {
                continue;
            };
            if !building
                .recipe_state
                .culture
                .as_deref()
                .is_some_and(|culture| rules.peoples.eats(culture, species))
            {
                continue;
            }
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
                .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown species"))?;
            let animal = rules
                .goods
                .iter()
                .position(|good| good.id == *species)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown animal"))?;
            let points = building.recipe_state.conditions.points(species_index);
            let output = price_outputs(&crate::herd_condition::carcass_milli(
                rules,
                &recipe.outputs_milli,
                points,
            ))?;
            let input = ExactRatio::from(crate::herd_condition::worth(prices[animal], points));
            if output <= input {
                continue;
            }
            candidates.push((
                species_index,
                ExactRatio::from_signed(i128::from(recipe.work_milli), 1000),
                output,
                input,
            ));
        }
        candidates.sort_by(|a, b| (&b.2 * &a.1).cmp(&(&a.2 * &b.1)));
        for (species, work, output, input) in candidates {
            if remaining <= zero() {
                break;
            }
            let current = *heads.get(species).ok_or_else(|| {
                missing_data("recipe.forecast".into(), "herd dimensions do not match")
            })?;
            let limit = herd_standard_level(rules, limits[species].unwrap_or(0));
            let available = current.saturating_sub(limit);
            let whole = u64::try_from((&remaining / &work).to_integer())
                .unwrap_or(u64::MAX)
                .min(available);
            if whole > 0 {
                let count = BigInt::from(whole);
                let spent = &work * &count;
                batches.push(ValuedWork {
                    total_work: spent.clone(),
                    worked: spent.clone(),
                    output_value: &output * &count,
                    input_value: &input * &count,
                });
                remaining -= spent;
                heads[species] -= whole;
            }
            if remaining > zero() && available > whole {
                let worked = remaining.clone().min(work.clone());
                batches.push(ValuedWork {
                    total_work: work,
                    worked: worked.clone(),
                    output_value: output,
                    input_value: input,
                });
                heads[species] -= 1;
                remaining -= worked;
            }
        }
        let attributed = attribute_level_values(&vec![per_level; records.len()], &batches)?;
        for ((index, _), value) in records.into_iter().zip(attributed) {
            values[index] = value;
        }
    }
    Ok(values)
}

/// Value shearing from the current fleece, sharing each flock between methods.
#[cfg(test)]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn monthly_shearing_values(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    month: u8,
    month_days: u64,
    prices: &[u64],
) -> Result<Vec<ExactRatio>, DataError> {
    if !(1..=12).contains(&month) || prices.len() != rules.goods.len() {
        return Err(missing_data(
            "recipe.forecast".into(),
            "invalid month or prices",
        ));
    }
    let mut values = vec![zero(); building.level_records.len()];
    let mut fleece = rules
        .herd_species
        .iter()
        .map(|species| {
            ExactRatio::from_integer(
                building
                    .recipe_state
                    .fleece
                    .get(&species.animal)
                    .copied()
                    .unwrap_or(0)
                    .into(),
            )
        })
        .collect::<Vec<_>>();
    for (method_index, method) in definition.methods.iter().enumerate() {
        if !method
            .recipes
            .iter()
            .any(|recipe| matches!(recipe.input, RecipeInput::Shear(_)))
        {
            continue;
        }
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        let Some(job) = method.jobs.iter().find(|job| job.id == producer) else {
            continue;
        };
        let mut records = building
            .level_records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.method as usize == method_index)
            .collect::<Vec<_>>();
        records.sort_by_key(|(index, record)| (record.paused, *index));
        if records.is_empty() {
            continue;
        }
        let per_level =
            ExactRatio::from_integer(BigInt::from(job.places) * BigInt::from(month_days));
        let mut remaining = &per_level * BigInt::from(records.len());
        let mut candidates = Vec::new();
        for recipe in &method.recipes {
            let RecipeInput::Shear(species) = &recipe.input else {
                continue;
            };
            let species_index = rules
                .herd_species
                .iter()
                .position(|item| item.animal == *species)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown species"))?;
            if !rules.herd_species[species_index]
                .shearing_months
                .contains(&month)
                || recipe.season.as_ref().is_some_and(|season| {
                    rules
                        .seasons
                        .get(season)
                        .and_then(|shares| shares.get(usize::from(month - 1)))
                        .copied()
                        .unwrap_or(0)
                        == 0
                })
            {
                continue;
            }
            let heads = *building.herds.get(species_index).ok_or_else(|| {
                missing_data("recipe.forecast".into(), "herd dimensions do not match")
            })?;
            if heads == 0 || fleece[species_index] == zero() {
                continue;
            }
            let work = ExactRatio::new(
                BigInt::from(heads) * BigInt::from(recipe.work_milli),
                1000.into(),
            );
            let mut per_fleece = BigInt::from(0);
            for (name, quantity) in &recipe.outputs_milli {
                let index = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *name)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown output"))?;
                per_fleece += BigInt::from(*quantity) * BigInt::from(prices[index]);
            }
            let output = &fleece[species_index] * ExactRatio::new(per_fleece, 12_000_000.into());
            candidates.push((species_index, work, output, fleece[species_index].clone()));
        }
        candidates.sort_by(|a, b| (&b.2 * &a.1).cmp(&(&a.2 * &b.1)));
        let mut batches = Vec::new();
        for (species, work, output, snapshot) in candidates {
            if remaining <= zero() {
                break;
            }
            if fleece[species] == zero() {
                continue;
            }
            let output = output * &fleece[species] / snapshot;
            let worked = remaining.clone().min(work.clone());
            let fraction = &worked / &work;
            fleece[species] *= ExactRatio::ONE - &fraction;
            batches.push(ValuedWork {
                total_work: work,
                worked: worked.clone(),
                output_value: output,
                input_value: zero(),
            });
            remaining -= worked;
        }
        let attributed = attribute_level_values(&vec![per_level; records.len()], &batches)?;
        for ((index, _), value) in records.into_iter().zip(attributed) {
            values[index] = value;
        }
    }
    Ok(values)
}

/// Value good-input recipes using one pantry and stock ledger for the building.
#[cfg(test)]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn monthly_goods_values(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    month: u8,
    month_days: u64,
    prices: &[u64],
) -> Result<Vec<ExactRatio>, DataError> {
    if !(1..=12).contains(&month)
        || prices.len() != rules.goods.len()
        || building.stock.len() != rules.goods.len()
    {
        return Err(missing_data(
            "recipe.forecast".into(),
            "invalid month or goods dimensions",
        ));
    }
    let mut values = vec![zero(); building.level_records.len()];
    let mut stock = building.stock.clone();
    let mut pantry = rules
        .goods
        .iter()
        .map(|good| {
            ExactRatio::new(
                building
                    .recipe_state
                    .pantry_milli
                    .get(&good.id)
                    .copied()
                    .unwrap_or(0)
                    .into(),
                1000.into(),
            )
        })
        .collect::<Vec<_>>();
    let mut opened = vec![zero(); rules.goods.len()];
    let mut last = vec![None; rules.goods.len()];
    for (method_index, method) in definition.methods.iter().enumerate() {
        if !method
            .recipes
            .iter()
            .any(|recipe| matches!(recipe.input, RecipeInput::Good(_)))
        {
            continue;
        }
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        let Some(job) = method.jobs.iter().find(|job| job.id == producer) else {
            continue;
        };
        let mut records = building
            .level_records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.method as usize == method_index)
            .collect::<Vec<_>>();
        records.sort_by_key(|(index, record)| (record.paused, *index));
        if records.is_empty() {
            continue;
        }
        let per_level =
            ExactRatio::from_integer(BigInt::from(job.places) * BigInt::from(month_days));
        let mut capacity = vec![per_level; records.len()];
        let mut candidates = Vec::new();
        for recipe in &method.recipes {
            let RecipeInput::Good(name) = &recipe.input else {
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
            let input = rules
                .goods
                .iter()
                .position(|good| good.id == *name)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown input"))?;
            let mut output = BigInt::from(0);
            for (name, amount) in &recipe.outputs_milli {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *name)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown output"))?;
                output += BigInt::from(*amount) * BigInt::from(prices[good]);
            }
            candidates.push((
                input,
                ExactRatio::new(
                    recipe.work_milli.into(),
                    BigInt::from(1000) * BigInt::from(recipe.input_units),
                ),
                ExactRatio::new(
                    output,
                    BigInt::from(1000) * BigInt::from(recipe.input_units),
                ),
            ));
        }
        candidates.sort_by(|a, b| (&b.2 * &a.1).cmp(&(&a.2 * &b.1)));
        for pantry_phase in [true, false] {
            for (input, work, output) in &candidates {
                for (slot, (record_index, _)) in records.iter().enumerate() {
                    if capacity[slot] <= zero() {
                        continue;
                    }
                    let available = if pantry_phase {
                        &pantry[*input] + &opened[*input]
                    } else {
                        &opened[*input] + ExactRatio::from(stock[*input])
                    };
                    if available <= zero() {
                        break;
                    }
                    let mut amount = (&capacity[slot] / work).min(available);
                    let taken = amount.clone();
                    let price = ExactRatio::from(prices[*input]);
                    let mut debit = zero();
                    if pantry_phase {
                        let old = amount.clone().min(pantry[*input].clone());
                        pantry[*input] -= &old;
                        amount -= old;
                    }
                    let from_opened = amount.clone().min(opened[*input].clone());
                    if from_opened > zero() {
                        opened[*input] -= &from_opened;
                        amount -= &from_opened;
                        debit += &from_opened * &price;
                        last[*input] = Some(*record_index);
                    }
                    if !pantry_phase && amount > zero() {
                        let whole = u64::try_from(amount.to_integer()).map_err(|_| {
                            missing_data("recipe.forecast".into(), "input overflow")
                        })?;
                        stock[*input] = stock[*input].checked_sub(whole).ok_or_else(|| {
                            missing_data("recipe.forecast".into(), "stock underflow")
                        })?;
                        amount -= ExactRatio::from(whole);
                        debit += ExactRatio::from(whole) * &price;
                        if amount > zero() {
                            stock[*input] = stock[*input].checked_sub(1).ok_or_else(|| {
                                missing_data("recipe.forecast".into(), "stock underflow")
                            })?;
                            opened[*input] = ExactRatio::ONE - &amount;
                            debit += &amount * &price;
                            last[*input] = Some(*record_index);
                        }
                    }
                    values[*record_index] += &taken * output - debit;
                    capacity[slot] -= taken * work;
                }
            }
        }
    }
    for (input, remainder) in opened.into_iter().enumerate() {
        if let Some(index) = last[input] {
            values[index] -= remainder * BigInt::from(prices[input]);
        }
    }
    Ok(values)
}

/// What the recipes of a building are expected to do in a month.
pub struct MonthlyRecipeProjection {
    /// What they are worth, by level.
    pub values: Vec<ExactRatio>,
    /// The building as the month leaves it.
    pub projected: BuildingState,
    /// What they make, by method and good.
    pub nominal: Vec<BTreeMap<String, ExactRatio>>,
    /// The part of `nominal` that comes from cutting carcasses.
    pub cuts: Vec<BTreeMap<String, ExactRatio>>,
    /// The people at each job.
    pub pools: Vec<JobPool>,
    /// How fully each method is staffed.
    pub staffed: Vec<ExactRatio>,
}

/// What the recipes of each level earn in a month.
///
/// # Errors
/// Returns an error if the recipes or the stock do not fit the rules.
pub fn monthly_recipe_values(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    month: u8,
    month_days: u64,
    prices: &[u64],
) -> Result<Vec<ExactRatio>, DataError> {
    Ok(
        monthly_recipe_projection(rules, definition, building, month, month_days, prices, None)?
            .values,
    )
}

fn is_pure_milk_method(method: &crate::Method) -> bool {
    !method.recipes.is_empty()
        && method
            .recipes
            .iter()
            .all(|recipe| matches!(recipe.input, RecipeInput::Milk(_)))
}

// Put the month's own milk in the forecast's source stock before its recipes.
// Only pure milk methods are primed; mixed-kind work ordering is handled by the
// daily allocation and must not be guessed here.
#[expect(
    clippy::too_many_arguments,
    reason = "The forecast uses one frozen building, staffing, prices and month."
)]
pub(crate) fn prime_forecast_milk(
    rules: &Rules,
    definition: &BuildingType,
    projected: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    manager: u64,
    month: u8,
    month_days: u64,
    prices: &[u64],
    limits: &[Option<u64>],
    heads: &[ExactRatio],
) -> Result<Vec<(u64, u64)>, DataError> {
    crate::to_order::refuse_real(definition, &projected.level_records);
    let mut active_methods = projected
        .level_records
        .iter()
        .filter_map(|record| definition.methods.get(record.method as usize));
    let has_milk = active_methods.clone().any(is_pure_milk_method);
    let has_stock_recipe = active_methods.any(|method| {
        method
            .recipes
            .iter()
            .any(|recipe| matches!(recipe.input, RecipeInput::Good(_) | RecipeInput::Class(_)))
    });
    if !has_milk || !has_stock_recipe {
        return Ok(Vec::new());
    }
    let mut output = vec![0; rules.goods.len()];
    let mut opened = vec![0; rules.goods.len()];
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut head_months = heads.to_vec();
    let can_run_in_place = super::milk_stands_alone(definition, projected)
        && !definition.methods.iter().any(|method| {
            is_pure_milk_method(method)
                && projected.recipe_state.work_in_hand.contains_key(&method.id)
        });
    if can_run_in_place {
        let saved_milli = std::mem::take(&mut projected.recipe_state.output_milli);
        let saved_fractions = std::mem::take(&mut projected.recipe_state.output_fractions);
        let result = super::pooled_settlement::settle_all_exact_pure_milk(
            rules,
            definition,
            projected,
            pools,
            staffed,
            1,
            month_days,
            manager,
            month,
            prices,
            &mut output,
            &mut opened,
            &mut slaughter,
            &mut head_months,
            limits,
        );
        projected.recipe_state.output_milli = saved_milli;
        projected.recipe_state.output_fractions = saved_fractions;
        result?;
    } else {
        let mut source = projected.clone();
        source.recipe_state.output_milli.clear();
        source.recipe_state.output_fractions.clear();
        super::pooled_settlement::settle_all_exact_pure_milk(
            rules,
            definition,
            &mut source,
            pools,
            staffed,
            1,
            month_days,
            manager,
            month,
            prices,
            &mut output,
            &mut opened,
            &mut slaughter,
            &mut head_months,
            limits,
        )?;
    }
    if output.iter().all(|&units| units == 0) {
        return Ok(Vec::new());
    }
    let mut primed = vec![(0, 0); rules.goods.len()];
    let mut any_inserted = false;
    for (good, units) in output.into_iter().enumerate() {
        if units == 0 {
            continue;
        }
        let before = projected
            .storehouse_accounts
            .as_ref()
            .map_or(projected.stock[good], |accounts| accounts.communal[good]);
        let remainder = if projected.storehouse_accounts.is_some() {
            crate::receive_storehouse(rules, projected, None, good, units)?
        } else {
            crate::receive_building(rules, projected, good, units)?
        };
        let inserted = units - remainder;
        if inserted > 0 {
            any_inserted = true;
        }
        primed[good] = (before, inserted);
    }
    if !any_inserted {
        return Ok(Vec::new());
    }
    Ok(primed)
}

/// Remove the unused temporary milk; the actual forecast output is routed once later.
pub(crate) fn clear_primed_milk(
    building: &mut BuildingState,
    primed: &[(u64, u64)],
    opened: &[u64],
) -> Result<Vec<u64>, DataError> {
    if building.stock.len() != opened.len() {
        return Err(missing_data(
            "recipe.forecast".into(),
            "primed stock dimensions differ",
        ));
    }
    if primed.is_empty() {
        return Ok(Vec::new());
    }
    if primed.len() != opened.len() {
        return Err(missing_data(
            "recipe.forecast".into(),
            "primed stock dimensions differ",
        ));
    }
    let mut internal_opened = vec![0; opened.len()];
    for (good, (&(old, inserted), &used)) in primed.iter().zip(opened).enumerate() {
        internal_opened[good] = used.saturating_sub(old).min(inserted);
        let unused = inserted - internal_opened[good];
        if unused == 0 {
            continue;
        }
        if building.storehouse_accounts.is_some() {
            crate::debit_storehouse(building, None, good, unused)?;
        } else {
            building.stock[good] = building.stock[good]
                .checked_sub(unused)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "primed stock underflow"))?;
        }
    }
    Ok(internal_opened)
}

/// What the recipes of a building are expected to do in a month.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn monthly_recipe_projection(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    month: u8,
    month_days: u64,
    prices: &[u64],
    production: Option<&[ExactRatio]>,
) -> Result<MonthlyRecipeProjection, DataError> {
    monthly_projection_with_tools(
        rules, definition, building, month, month_days, prices, production, None, None,
    )
}

/// The staffing that does the work of `staffed` when each level works only at its tool factor (CK-657).
fn slowed_staffing(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    tools: &[ExactRatio],
) -> Vec<ExactRatio> {
    pools
        .iter()
        .zip(staffed)
        .map(|(pool, staffed)| {
            let factors = building
                .level_records
                .iter()
                .zip(tools)
                .filter(|(record, _)| {
                    definition
                        .methods
                        .get(record.method as usize)
                        .and_then(|method| method.producer.as_ref())
                        == Some(&pool.job.id)
                })
                .map(|(_, factor)| factor.clone())
                .collect::<Vec<_>>();
            let levels = factors.len();
            if levels == 0 {
                return staffed.clone();
            }
            staffed * factors.into_iter().sum::<ExactRatio>() / BigInt::from(levels)
        })
        .collect()
}

/// A craft workshop's staffing slowed to the tools it would get in the month, for the forecasts that settle a month without
/// a trace of its levels (CK-657). They are forecasts of a year, so the room in the store is left out here too. `None` if
/// nothing slows it, or for any other building.
#[expect(
    clippy::too_many_arguments,
    reason = "The trial month takes the inputs of the settlement it stands for."
)]
pub(crate) fn workshop_staffing(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    nominal_staffed: &[ExactRatio],
    manager: u64,
    (year, month): (u16, u8),
    prices: &[u64],
    limits: &[Option<u64>],
) -> Result<Option<Vec<ExactRatio>>, DataError> {
    if !crate::is_craft_workshop(&definition.id) {
        return Ok(None);
    }
    let days = |month| {
        ck_sim::days_in_month(year, month)
            .map(u64::from)
            .map_err(|error| missing_data("recipe.forecast".into(), &error.to_string()))
    };
    let mut trial = building.clone();
    let mut nominal = vec![BTreeMap::new(); trial.level_records.len()];
    settle_all_exact_with_nominal(
        rules,
        definition,
        &mut trial,
        pools,
        staffed,
        1,
        days(month)?,
        manager,
        month,
        prices,
        &mut vec![0; rules.goods.len()],
        &mut vec![0; rules.goods.len()],
        &mut vec![0; rules.herd_species.len()],
        &mut vec![zero(); rules.herd_species.len()],
        limits,
        None,
        None,
        None,
        Some(&mut nominal),
        None,
        None,
    )?;
    let mut needs = crate::upkeep::schedule_levels_exact(
        definition,
        &mut trial,
        pools,
        nominal_staffed,
        crate::upkeep::Period {
            day_scale: 1,
            month_days: days(month)?,
            year_days: 337 + days(2)?,
            closes_year: month == 12,
        },
    )?;
    needs.extend(crate::upkeep::container_needs(
        definition, &trial, &nominal,
    )?);
    let gross = nominal
        .iter()
        .map(|goods| {
            goods.iter().try_fold(zero(), |sum, (id, amount)| {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown output"))?;
                Ok(sum + amount * BigInt::from(prices[good]))
            })
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    let uses = crate::upkeep::ToolUse::of(rules, definition, &trial, pools, nominal_staffed);
    let tools = crate::upkeep::forecast_month_upkeep_disposable(
        rules, prices, &mut trial, &needs, &gross, &uses, month,
    )?
    .tools;
    Ok(tools
        .iter()
        .any(|factor| *factor != ExactRatio::ONE)
        .then(|| slowed_staffing(definition, building, pools, staffed, &tools)))
}

/// The month's recipes, with each level's work slowed to its factor in `tools` when they are given (CK-657), or only its cutting
/// of carcasses to its part in `cutting` (CK-783).
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The projection binds herd births and recipe allocation to one staffing snapshot."
)]
pub(crate) fn monthly_projection_with_tools(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    month: u8,
    month_days: u64,
    prices: &[u64],
    production: Option<&[ExactRatio]>,
    tools: Option<&[ExactRatio]>,
    cutting: Option<&[ExactRatio]>,
) -> Result<MonthlyRecipeProjection, DataError> {
    crate::to_order::refuse_real(definition, &building.level_records);
    let mut projected = building.clone();
    for record in &mut projected.level_records {
        record.paused = false;
    }
    projected.recipe_state.output_milli.clear();
    let pools = crate::building_job_pools(definition, &projected)?;
    // The full pool at its nominal days, which upkeep keeps; production reads `production` when the crew is strength-scaled
    // (CK-459 §2.4: the incumbent crew at its cells' factor, an open place at one).
    let nominal_staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let mut staffed = production.map_or_else(|| nominal_staffed.clone(), <[ExactRatio]>::to_vec);
    let factors = pools
        .iter()
        .zip(&nominal_staffed)
        .zip(&staffed)
        .filter(|((_, nominal), _)| **nominal > zero())
        .map(|((pool, nominal), scaled)| (pool.job.id.clone(), scaled / nominal))
        .collect::<BTreeMap<_, _>>();
    let mut trace = ForecastTrace::new(rules, definition, building, month_days, &factors)?;
    if let Some(tools) = tools {
        staffed = slowed_staffing(definition, building, &pools, &staffed, tools);
        for (level, work) in trace.remaining.iter_mut().flatten() {
            *work *= &tools[*level];
        }
    }
    let limits =
        crate::herding_soft_maximums_exact(rules, definition, &projected, &pools, &staffed)?;
    // A butchering offer includes births expected in the coming month, using
    // the same herd step as payday and the forecast's full staffing.
    if !projected.herds.is_empty() {
        let rooms = crate::herd_rooms(rules, &projected)?;
        for (index, species) in rules.herd_species.iter().enumerate() {
            let Some(room) = rooms[index] else { continue };
            if projected.herds.get(index).copied().unwrap_or(0) == 0 || room == 0 {
                continue;
            }
            let season = rules
                .seasons
                .get("herd_births")
                .and_then(|season| season.get(usize::from(month.saturating_sub(1))))
                .ok_or_else(|| missing_data("recipe.forecast".into(), "missing birth season"))?;
            let standing = projected
                .level_records
                .iter()
                .filter(|record| {
                    definition
                        .methods
                        .get(record.method as usize)
                        .is_some_and(|method| {
                            method.herding.as_deref() == Some(species.animal.as_str())
                        })
                })
                .count() as u64;
            let grazing = if standing == 0 {
                0
            } else {
                projected.herd_grazing_sums[index] / standing
            };
            let care = crate::herding_care_exact(
                definition,
                &projected,
                &pools,
                &staffed,
                &species.animal,
                1,
                1000,
            )?;
            let result = crate::herd::step(&crate::herd::Step {
                heads: projected.herds[index],
                room,
                soft_limit: limits[index].unwrap_or(0),
                births_pm_year: species.births_pm_year,
                deaths_pm_year: species.deaths_pm_year,
                grazing_pm: grazing,
                birth_season_pm: u64::from(*season),
                care: &care,
                condition_pm: crate::herd_condition::share_pm(
                    projected.recipe_state.conditions.points(index),
                    crate::herd_condition::Give::Births,
                ),
                birth_carry: projected
                    .herd_birth_carries
                    .get(index)
                    .copied()
                    .unwrap_or(0),
                death_carry: projected
                    .herd_death_carries
                    .get(index)
                    .copied()
                    .unwrap_or(0),
            })?;
            projected.herds[index] = projected.herds[index]
                .checked_add(result.births)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "birth count overflow"))?;
        }
    }
    let mut output = vec![0; rules.goods.len()];
    let mut opened = vec![0; rules.goods.len()];
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut head_months = (0..rules.herd_species.len())
        .map(|index| {
            ExactRatio::from_integer(building.herds.get(index).copied().unwrap_or(0).into())
        })
        .collect::<Vec<_>>();
    let primed_milk = prime_forecast_milk(
        rules,
        definition,
        &mut projected,
        &pools,
        &staffed,
        1000,
        month,
        month_days,
        prices,
        &limits,
        &head_months,
    )?;
    let mut nominal = vec![BTreeMap::new(); projected.level_records.len()];
    let mut cuts = nominal.clone();
    settle_all_exact_with_nominal(
        rules,
        definition,
        &mut projected,
        &pools,
        &staffed,
        1,
        month_days,
        1000,
        month,
        prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut head_months,
        &limits,
        Some(&mut trace),
        None,
        None,
        Some(&mut nominal),
        None,
        Some(Cutting {
            speeds: cutting,
            made: &mut cuts,
            salting: None,
        }),
    )?;
    clear_primed_milk(&mut projected, &primed_milk, &opened)?;
    Ok(MonthlyRecipeProjection {
        values: trace.finish(prices),
        projected,
        nominal,
        cuts,
        pools,
        staffed: nominal_staffed,
    })
}

#[cfg(test)]
mod prime_milk_tests {
    use super::*;

    fn milk_and_cheese_fixture() -> (Rules, BuildingType, BuildingState, Vec<u64>) {
        let rules = crate::fixtures::shipped();
        let def = rules
            .buildings
            .iter()
            .find(|b| b.id == "farm")
            .expect("farm definition")
            .clone();
        let milking_idx = def
            .methods
            .iter()
            .position(|m| m.id == "milking")
            .expect("milking method");
        let cheese_idx = def
            .methods
            .iter()
            .position(|m| m.id == "cheese_making")
            .expect("cheese_making method");
        let cattle_idx = rules
            .herd_species
            .iter()
            .position(|s| s.animal == "cattle")
            .expect("cattle species");
        let mut place = crate::fixtures::place(&rules, 1);
        crate::fixtures::fishery(&rules, &mut place);
        let mut building = place.buildings.remove(0);
        let make_rec = |number: u32, method: usize| crate::LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: ck_economy::internal::production_tests::state_records::BoatWear::default(),
            paused: false,
            number,
            method: u32::try_from(method).unwrap(),
            ground: None,
            paydays: 13,
            paydays_at_pause: None,
            paused_month: None,
            unpaid_work: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            shear_month: ck_economy::upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
        };
        building.levels = 2;
        building.method_levels = vec![0; def.methods.len()];
        building.method_levels[milking_idx] = 1;
        building.method_levels[cheese_idx] = 1;
        building.level_records = vec![make_rec(0, milking_idx), make_rec(1, cheese_idx)].into();
        building.herds = vec![0; rules.herd_species.len()];
        building.herds[cattle_idx] = 10;
        assert!(rules.peoples.milks("ulaid", "cattle"));
        building.recipe_state.culture = Some("ulaid".into());
        let prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price * 1000).collect();
        (rules, def, building, prices)
    }

    #[test]
    fn prime_forecast_milk_preserves_pantry_spoilage_overflow_and_bad_fraction_errors() {
        let (rules, def, base_building, prices) = milk_and_cheese_fixture();
        let pools = crate::building_job_pools(&def, &base_building).unwrap();
        let staffed: Vec<ExactRatio> = pools.iter().map(|p| ExactRatio::from(p.places)).collect();
        let limits = vec![None; rules.herd_species.len()];
        let heads: Vec<ExactRatio> = base_building
            .herds
            .iter()
            .map(|&h| ExactRatio::from(h))
            .collect();
        let run = |building: &mut BuildingState| {
            prime_forecast_milk(
                &rules, &def, building, &pools, &staffed, 1000, 6, 30, &prices, &limits, &heads,
            )
        };

        // Case 1: stock-recipe pantry entry with u64::MAX already spoiled must fail with loss overflow.
        let mut overflow = base_building.clone();
        overflow
            .recipe_state
            .pantry_milli
            .insert("cow_milk".into(), 1);
        overflow
            .recipe_state
            .spoiled_milli
            .insert("cow_milk".into(), u64::MAX);
        let err = run(&mut overflow).unwrap_err();
        assert_eq!(err.entry, "recipe.loss");
        assert_eq!(err.problem, "loss overflow");

        // Case 2: malformed pantry fraction (zero denominator) must fail with exact recipe.fraction error.
        let mut bad_frac = base_building.clone();
        bad_frac.recipe_state.pantry_fractions.insert(
            "cow_milk".into(),
            crate::RecipeFraction {
                numerator: vec![1],
                denominator: vec![0],
            },
        );
        let err = run(&mut bad_frac).unwrap_err();
        assert_eq!(err.entry, "recipe.fraction");
        assert_eq!(err.problem, "invalid fractional remainder");

        // Case 3: unknown pantry good must fail with exact recipe.loss / unknown pantry good error.
        let mut unknown = base_building.clone();
        unknown
            .recipe_state
            .pantry_milli
            .insert("__unknown_pantry_good__".into(), 1);
        let err = run(&mut unknown).unwrap_err();
        assert_eq!(err.entry, "recipe.loss");
        assert_eq!(err.problem, "unknown pantry good");

        // Case 4: non-recipe inputs (containers like hardwood on cheese_making) remain protected
        // during priming even though cheese_making's recipes are filtered out, so saturated
        // spoiled_milli on hardwood must NOT fail.
        let mut protected_container = base_building;
        protected_container
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 1);
        protected_container
            .recipe_state
            .spoiled_milli
            .insert("hardwood".into(), u64::MAX);
        let primed = run(&mut protected_container)
            .expect("hardwood container remains protected by cheese_making during milk priming");
        assert!(
            primed.iter().any(|&(_, inserted)| inserted > 0),
            "expected at least one positive inserted milk unit"
        );
        assert_eq!(
            protected_container
                .recipe_state
                .pantry_milli
                .get("hardwood")
                .copied(),
            Some(1),
            "in-place priming must not mutate pantry_milli"
        );
    }

    /// Review 9 of CK-877: grain that a mill could grind is no reason to lay in milk.
    #[test]
    fn a_standing_mill_primes_no_milk() {
        let (rules, def, mut building, prices) = milk_and_cheese_fixture();
        let (rules, def) = (
            ck_economy::internal::production_tests::method_rules::judging(&rules),
            crate::to_order::judging_type(&rules, &def),
        );
        let pools = crate::building_job_pools(def, &building).unwrap();
        let staffed: Vec<_> = pools.iter().map(|p| ExactRatio::from(p.places)).collect();
        let limits = vec![None; rules.herd_species.len()];
        let heads = building.herds.iter().map(|&h| ExactRatio::from(h));
        let heads: Vec<_> = heads.collect();
        let primed = |building: &BuildingState| {
            let mut building = building.clone();
            let before = building.stock.clone();
            prime_forecast_milk(
                rules,
                def,
                &mut building,
                &pools,
                &staffed,
                1000,
                6,
                30,
                &prices,
                &limits,
                &heads,
            )
            .unwrap();
            building.stock != before
        };
        assert!(primed(&building), "the cheese maker needs the milk");
        let of = |id: &str| def.methods.iter().position(|m| m.id == id).unwrap();
        let (cheese, mill) = (of("cheese_making"), of("hand_milling"));
        building.method_levels.swap(cheese, mill);
        building.level_records[1].method = u32::try_from(mill).unwrap();
        for paused in [false, true] {
            building.level_records[1].paused = paused;
            assert!(!primed(&building));
        }
    }

    #[test]
    fn prime_forecast_milk_returns_empty_when_storage_rejects_all_milk() {
        let (rules, def, mut building, prices) = milk_and_cheese_fixture();
        let pools = crate::building_job_pools(&def, &building).unwrap();
        let staffed: Vec<ExactRatio> = pools.iter().map(|p| ExactRatio::from(p.places)).collect();
        let limits = vec![None; rules.herd_species.len()];
        let heads: Vec<ExactRatio> = building
            .herds
            .iter()
            .map(|&h| ExactRatio::from(h))
            .collect();
        // Fill indoor storage beyond capacity so every produced unit of milk is rejected.
        let filler = rules
            .goods
            .iter()
            .position(|g| !g.stacked_outside && g.volume_ml > 0)
            .expect("indoor good");
        building.stock[filler] = 1_000_000_000;
        let primed = prime_forecast_milk(
            &rules,
            &def,
            &mut building,
            &pools,
            &staffed,
            1000,
            6,
            30,
            &prices,
            &limits,
            &heads,
        )
        .unwrap();
        assert!(
            primed.is_empty(),
            "rejected storage receipts must return empty primed vector"
        );
    }
}
