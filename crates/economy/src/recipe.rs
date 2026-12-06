//! Exact allocation of divisible recipe work against shared inputs.
//!
//! Callers finish work in hand first and supply only eligible, in-season recipes.
//! Whole-head opening and input-pantry accounting remain the caller's responsibility.

use std::collections::BTreeMap;

use num_bigint::{BigInt, Sign};
use num_rational::BigRational;

use crate::{
    BuildingState, BuildingType, DataError, JobPool, RecipeFraction, RecipeInput, Rules,
    WorkInHand, herd_maximums, herd_standard_level, missing_data,
};

fn zero() -> BigRational {
    BigRational::from_integer(0.into())
}

pub(crate) fn method_uses_input(method: &crate::Method, good: &crate::Good) -> bool {
    let uses = |input: &RecipeInput| match input {
        RecipeInput::Good(id) => id == &good.id,
        RecipeInput::Class(class) => good.category_supplied(class, 1) > 0,
        _ => false,
    };
    method.recipes.iter().any(|recipe| {
        uses(&recipe.input) || recipe.extra_inputs.iter().any(|input| uses(&input.input))
    }) || (!method.jobs.is_empty() && good.category_supplied("tools", 1) > 0)
        || (!method.containers_per_output.is_empty() && good.category_supplied("container", 1) > 0)
        || method
            .gear_annual_milli
            .keys()
            .any(|class| good.category_supplied(class, 1) > 0)
}

/// Draw physical input amounts in ascending price per effective unit of a class.
///
/// The returned vector is indexed by good. The stock is reduced by those exact
/// physical amounts; callers manage whole-unit opening and pantry remainders.
///
/// # Errors
/// Returns an error for inconsistent dimensions, negative amounts or zero quality.
pub fn draw_class(
    rules: &Rules,
    prices: &[u64],
    stock: &mut [BigRational],
    class: &str,
    quality: &BTreeMap<String, u64>,
    need: &BigRational,
) -> Result<Vec<BigRational>, DataError> {
    if stock.len() != rules.goods.len()
        || stock.iter().any(|value| value < &zero())
        || need < &zero()
    {
        return Err(missing_data("recipe.class".into(), "invalid stock or need"));
    }
    let order = crate::fuel::class_ranking(rules, prices, class, quality, false)?;
    let mut drawn = vec![zero(); stock.len()];
    let mut left = need.clone();
    for index in order {
        if left == zero() {
            break;
        }
        let good = &rules.goods[index];
        let effective = BigRational::new(
            BigInt::from(good.category_supplied(class, 1))
                * BigInt::from(quality.get(&good.id).copied().unwrap_or(1000)),
            1_000_000.into(),
        );
        let amount = stock[index].clone().min(&left / &effective);
        stock[index] -= &amount;
        left -= &amount * effective;
        drawn[index] = amount;
    }
    Ok(drawn)
}

pub(crate) fn fraction_value(value: Option<&RecipeFraction>) -> Result<BigRational, DataError> {
    let Some(value) = value else {
        return Ok(zero());
    };
    let numerator = BigInt::from_bytes_le(Sign::Plus, &value.numerator);
    let denominator = BigInt::from_bytes_le(Sign::Plus, &value.denominator);
    if numerator <= BigInt::from(0)
        || denominator <= numerator
        || value.numerator.last() == Some(&0)
        || value.denominator.last() == Some(&0)
    {
        return Err(missing_data(
            "recipe.fraction".into(),
            "invalid fractional remainder",
        ));
    }
    let fraction = BigRational::new(numerator.clone(), denominator.clone());
    if fraction.numer() != &numerator || fraction.denom() != &denominator {
        return Err(missing_data(
            "recipe.fraction".into(),
            "fraction is not reduced",
        ));
    }
    Ok(fraction)
}

pub(crate) fn split_fraction(
    value: &BigRational,
) -> Result<(u64, Option<RecipeFraction>), DataError> {
    if value < &zero() {
        return Err(missing_data("recipe.fraction".into(), "negative quantity"));
    }
    let whole = value.to_integer();
    let fraction = value - BigRational::from_integer(whole.clone());
    let integer = u64::try_from(whole)
        .map_err(|_| missing_data("recipe.fraction".into(), "quantity overflow"))?;
    if fraction == zero() {
        return Ok((integer, None));
    }
    let (_, numerator) = fraction.numer().to_bytes_le();
    let (_, denominator) = fraction.denom().to_bytes_le();
    Ok((
        integer,
        Some(RecipeFraction {
            numerator,
            denominator,
        }),
    ))
}

#[cfg(test)]
pub(crate) fn mixed_inputs(method: &crate::Method) -> bool {
    let mut kinds = method
        .recipes
        .iter()
        .map(|recipe| std::mem::discriminant(&recipe.input));
    let Some(first) = kinds.next() else {
        return false;
    };
    kinds.any(|kind| kind != first)
}

/// Annual food value from the building's milking levels at full staffing.
///
/// # Errors
/// Returns an error when saved building or rule dimensions are inconsistent.
pub fn projected_milk_food(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    month: u8,
) -> Result<u64, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("recipe.projection".into(), "unknown building"))?;
    if !building.level_records.iter().any(|record| {
        definition
            .methods
            .get(record.method as usize)
            .is_some_and(|method| {
                method
                    .recipes
                    .iter()
                    .any(|recipe| matches!(recipe.input, RecipeInput::Milk(_)))
            })
    }) {
        return Ok(0);
    }
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let (_, milk) = yearly_recipe_projection(rules, definition, building, year, month, &prices)?;
    let value = milk
        .iter()
        .zip(&rules.goods)
        .fold(zero(), |sum, (amount, good)| {
            sum + amount * BigInt::from(good.kcal)
        });
    u64::try_from(value.to_integer())
        .map_err(|_| missing_data("recipe.projection".into(), "food overflow"))
}

/// One eligible recipe's limits and value for an allocation.
#[derive(Clone, Debug)]
pub struct Candidate {
    /// Input ledger index, or none for an input that is not consumed.
    pub input: Option<usize>,
    /// Maximum units of this recipe's input available this month.
    pub limit: BigRational,
    /// Work-days needed per unit of input.
    pub work_per_unit: BigRational,
    /// Opening-price value of the outputs per unit of input.
    pub output_value: BigRational,
}

/// Allocate a method's capacity, preserving recipe order for equal value per day.
///
/// Results are input quantities in original recipe order. Each consuming recipe
/// draws from the same ledger, which is updated only after all inputs are validated.
///
/// # Errors
/// Returns an error for negative quantities or values, zero work, or an unknown input.
pub fn allocate(
    capacity: BigRational,
    candidates: &[Candidate],
    inputs: &mut [BigRational],
) -> Result<Vec<BigRational>, DataError> {
    let zero = BigRational::from_integer(0.into());
    if capacity < zero || inputs.iter().any(|amount| amount < &zero) {
        return Err(missing_data(
            "recipe.allocation".into(),
            "negative capacity or input",
        ));
    }
    for candidate in candidates {
        if candidate.limit < zero
            || candidate.work_per_unit <= zero
            || candidate.output_value < zero
            || candidate.input.is_some_and(|index| index >= inputs.len())
        {
            return Err(missing_data("recipe.allocation".into(), "invalid recipe"));
        }
    }
    let order = allocation_order(candidates);
    let mut remaining = capacity;
    let mut result = vec![zero.clone(); candidates.len()];
    for index in order {
        let candidate = &candidates[index];
        let mut amount = candidate
            .limit
            .clone()
            .min(&remaining / &candidate.work_per_unit);
        if let Some(input) = candidate.input {
            amount = amount.min(inputs[input].clone());
            inputs[input] -= &amount;
        }
        remaining -= &amount * &candidate.work_per_unit;
        result[index] = amount;
    }
    Ok(result)
}

fn allocation_order(candidates: &[Candidate]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    order.sort_by(|&a, &b| {
        let a = &candidates[a];
        let b = &candidates[b];
        (&b.output_value * &a.work_per_unit).cmp(&(&a.output_value * &b.work_per_unit))
    });
    order
}

/// One input opened by a forecast and the work completed on it this month.
#[derive(Clone, Debug)]
#[cfg(test)]
pub(crate) struct ValuedWork {
    pub(crate) total_work: BigRational,
    pub(crate) worked: BigRational,
    pub(crate) output_value: BigRational,
    pub(crate) input_value: BigRational,
}

/// Attribute an allocation in record order, including the whole debit of each newly opened input.
#[cfg(test)]
pub(crate) fn attribute_level_values(
    capacities: &[BigRational],
    batches: &[ValuedWork],
) -> Result<Vec<BigRational>, DataError> {
    let zero = zero();
    if capacities.iter().any(|capacity| capacity < &zero)
        || batches.iter().any(|batch| {
            batch.total_work <= zero
                || batch.worked < zero
                || batch.worked > batch.total_work
                || batch.output_value < zero
                || batch.input_value < zero
        })
    {
        return Err(missing_data(
            "recipe.attribution".into(),
            "invalid work or value",
        ));
    }
    let mut result = vec![zero.clone(); capacities.len()];
    let mut remaining = capacities.to_vec();
    let mut level = 0;
    for batch in batches {
        let mut work_left = batch.worked.clone();
        let mut charged = zero.clone();
        let mut last = None;
        while work_left > zero {
            while level < remaining.len() && remaining[level] == zero {
                level += 1;
            }
            if level == remaining.len() {
                return Err(missing_data(
                    "recipe.attribution".into(),
                    "work exceeds level capacity",
                ));
            }
            let part = work_left.clone().min(remaining[level].clone());
            let fraction = &part / &batch.total_work;
            let debit = &batch.input_value * &fraction;
            result[level] += &batch.output_value * fraction - &debit;
            charged += debit;
            remaining[level] -= &part;
            work_left -= &part;
            last = Some(level);
        }
        if let Some(last) = last {
            result[last] -= &batch.input_value - charged;
        } else if batch.input_value != zero {
            return Err(missing_data(
                "recipe.attribution".into(),
                "input opened without work",
            ));
        }
    }
    Ok(result)
}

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
) -> Result<Vec<BigRational>, DataError> {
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
        .map(|head| BigRational::from_integer((*head).into()))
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
            BigRational::from_integer(BigInt::from(job.places) * BigInt::from(month_days));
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
                work_per_unit: BigRational::new(recipe.work_milli.into(), 1000.into()),
                output_value: BigRational::new(value, 1_000_000.into()),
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
) -> Result<Vec<BigRational>, DataError> {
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
    let price_outputs = |outputs: &BTreeMap<String, u64>| -> Result<BigRational, DataError> {
        let mut value = BigInt::from(0);
        for (name, quantity) in outputs {
            let index = rules
                .goods
                .iter()
                .position(|good| good.id == *name)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown output"))?;
            value += BigInt::from(*quantity) * BigInt::from(prices[index]);
        }
        Ok(BigRational::new(value, 1000.into()))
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
            BigRational::from_integer(BigInt::from(job.places) * BigInt::from(month_days));
        let mut remaining = &per_level * BigInt::from(records.len());
        let mut batches = Vec::new();
        if let Some(in_hand) = building.recipe_state.work_in_hand.get(&method.id) {
            let work = BigRational::new(in_hand.work_milli.into(), 1000.into());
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
            let output = price_outputs(&recipe.outputs_milli)?;
            let input = BigRational::from_integer(prices[animal].into());
            if output <= input {
                continue;
            }
            candidates.push((
                species_index,
                BigRational::new(recipe.work_milli.into(), 1000.into()),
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
) -> Result<Vec<BigRational>, DataError> {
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
            BigRational::from_integer(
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
            BigRational::from_integer(BigInt::from(job.places) * BigInt::from(month_days));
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
            let work = BigRational::new(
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
            let output = &fleece[species_index] * BigRational::new(per_fleece, 12_000_000.into());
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
            fleece[species] *= BigRational::from_integer(1.into()) - &fraction;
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
) -> Result<Vec<BigRational>, DataError> {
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
            BigRational::new(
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
            BigRational::from_integer(BigInt::from(job.places) * BigInt::from(month_days));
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
                BigRational::new(
                    recipe.work_milli.into(),
                    BigInt::from(1000) * BigInt::from(recipe.input_units),
                ),
                BigRational::new(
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
                        &opened[*input] + BigRational::from_integer(stock[*input].into())
                    };
                    if available <= zero() {
                        break;
                    }
                    let mut amount = (&capacity[slot] / work).min(available);
                    let taken = amount.clone();
                    let price = BigRational::from_integer(prices[*input].into());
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
                        amount -= BigRational::from_integer(whole.into());
                        debit += BigRational::from_integer(BigInt::from(whole)) * &price;
                        if amount > zero() {
                            stock[*input] = stock[*input].checked_sub(1).ok_or_else(|| {
                                missing_data("recipe.forecast".into(), "stock underflow")
                            })?;
                            opened[*input] = BigRational::from_integer(1.into()) - &amount;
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

pub(crate) struct MonthlyRecipeProjection {
    pub values: Vec<BigRational>,
    pub projected: BuildingState,
    pub nominal: Vec<BTreeMap<String, BigRational>>,
    pub pools: Vec<JobPool>,
    pub staffed: Vec<BigRational>,
}

pub(crate) fn monthly_recipe_values(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    month: u8,
    month_days: u64,
    prices: &[u64],
) -> Result<Vec<BigRational>, DataError> {
    Ok(monthly_recipe_projection(rules, definition, building, month, month_days, prices)?.values)
}

#[expect(
    clippy::too_many_lines,
    reason = "The projection binds herd births and recipe allocation to one staffing snapshot."
)]
pub(crate) fn monthly_recipe_projection(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    month: u8,
    month_days: u64,
    prices: &[u64],
) -> Result<MonthlyRecipeProjection, DataError> {
    let mut projected = building.clone();
    let mut trace = ForecastTrace::new(rules, definition, building, month_days)?;
    for record in &mut projected.level_records {
        record.paused = false;
    }
    projected.recipe_state.output_milli.clear();
    let pools = crate::building_job_pools(definition, &projected.method_levels)?;
    let staffed = pools
        .iter()
        .map(|pool| BigRational::from_integer(pool.places.into()))
        .collect::<Vec<_>>();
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
            BigRational::from_integer(building.herds.get(index).copied().unwrap_or(0).into())
        })
        .collect::<Vec<_>>();
    let mut nominal = vec![BTreeMap::new(); projected.level_records.len()];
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
    )?;
    Ok(MonthlyRecipeProjection {
        values: trace.finish(prices),
        projected,
        nominal,
        pools,
        staffed,
    })
}

/// Project good-input recipes for a year, drawing each stored input only once.
#[cfg(test)]
pub(crate) fn yearly_goods_value(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    mut year: u16,
    mut month: u8,
    prices: &[u64],
) -> Result<BigRational, DataError> {
    if !building.level_records.iter().any(|record| {
        definition
            .methods
            .get(record.method as usize)
            .is_some_and(|method| {
                method
                    .recipes
                    .iter()
                    .any(|recipe| matches!(recipe.input, RecipeInput::Good(_)))
            })
    }) {
        return Ok(zero());
    }
    let mut projected = building.clone();
    for record in &mut projected.level_records {
        record.paused = false;
    }
    projected.recipe_state.output_milli.clear();
    let pools = crate::building_job_pools(definition, &projected.method_levels)?;
    let staffed = pools.iter().map(|pool| pool.places).collect::<Vec<_>>();
    let mut value = BigInt::from(0);
    for step in 0..12 {
        let days = ck_sim::days_in_month(year, month)
            .map_err(|error| missing_data("recipe.forecast".into(), &error.to_string()))?;
        let mut output = vec![0_u64; rules.goods.len()];
        let opened = settle_goods(
            rules,
            definition,
            &mut projected,
            &pools,
            &staffed,
            1,
            u64::from(days),
            1000,
            month,
            prices,
            &mut output,
        )?;
        for (index, made) in output.into_iter().enumerate() {
            value += BigInt::from(made) * BigInt::from(prices[index]);
            value -= BigInt::from(opened[index]) * BigInt::from(prices[index]);
            projected.stock[index] = projected.stock[index]
                .checked_add(made)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "stock overflow"))?;
        }
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    let mut result = BigRational::from_integer(value);
    for (index, good) in rules.goods.iter().enumerate() {
        let carry = projected
            .recipe_state
            .output_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        result += BigRational::new(
            BigInt::from(carry) * BigInt::from(prices[index]),
            1000.into(),
        );
    }
    Ok(result)
}

/// Project one year's butcherable surplus and expected herd increase.
#[cfg(test)]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn yearly_butcher_value(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    mut year: u16,
    mut month: u8,
    prices: &[u64],
) -> Result<BigRational, DataError> {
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
        return Ok(zero());
    }
    let limits = herd_maximums(rules, building)?;
    let mut projected = building.clone();
    for record in &mut projected.level_records {
        record.paused = false;
    }
    let projected_limits = herd_maximums(rules, &projected)?;
    projected.recipe_state.output_milli.clear();
    projected.recipe_state.fleece.clear();
    let mut growth = vec![zero(); rules.herd_species.len()];
    let mut carry = growth.clone();
    for (index, species) in rules.herd_species.iter().enumerate() {
        let Some(limit) = limits[index] else { continue };
        let line = herd_standard_level(rules, limit);
        let current = *projected.herds.get(index).ok_or_else(|| {
            missing_data("recipe.forecast".into(), "herd dimensions do not match")
        })?;
        let projected_line = herd_standard_level(rules, projected_limits[index].unwrap_or(0));
        projected.herds[index] = projected_line
            .checked_add(current.saturating_sub(line))
            .ok_or_else(|| missing_data("recipe.forecast".into(), "herd overflow"))?;
        let Some(capacity) = definition.herds.get(&species.animal) else {
            continue;
        };
        let rate = species
            .births_pm_year
            .saturating_sub(species.deaths_pm_year);
        for record in &projected.level_records {
            let Some(method) = definition.methods.get(record.method as usize) else {
                continue;
            };
            if method.herding.as_deref() != Some(species.animal.as_str()) {
                continue;
            }
            let grazing = record
                .ground
                .as_ref()
                .and_then(|terrain| rules.grazing.get(terrain))
                .and_then(|values| values.get(&species.animal))
                .copied()
                .unwrap_or(0);
            growth[index] += BigRational::new(
                BigInt::from(capacity.maximum) * BigInt::from(grazing) * 7 * BigInt::from(rate),
                10_000_000.into(),
            );
        }
    }
    let pools = crate::building_job_pools(definition, &projected.method_levels)?;
    let staffed = pools.iter().map(|pool| pool.places).collect::<Vec<_>>();
    let mut value = BigInt::from(0);
    for step in 0..12 {
        for (index, amount) in growth.iter().enumerate() {
            carry[index] += amount / BigInt::from(12);
            let whole = u64::try_from(carry[index].to_integer())
                .map_err(|_| missing_data("recipe.forecast".into(), "growth overflow"))?;
            carry[index] -= BigRational::from_integer(whole.into());
            projected.herds[index] = projected.herds[index]
                .checked_add(whole)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "herd overflow"))?;
        }
        let days = ck_sim::days_in_month(year, month)
            .map_err(|error| missing_data("recipe.forecast".into(), &error.to_string()))?;
        let mut output = vec![0_u64; rules.goods.len()];
        let mut slaughter = vec![0_u64; rules.herd_species.len()];
        settle_butchering(
            rules,
            definition,
            &mut projected,
            &pools,
            &staffed,
            1,
            u64::from(days),
            1000,
            month,
            prices,
            &mut output,
            &mut slaughter,
        )?;
        for (index, made) in output.into_iter().enumerate() {
            value += BigInt::from(made) * BigInt::from(prices[index]);
        }
        for (index, count) in slaughter.into_iter().enumerate() {
            let animal = rules
                .goods
                .iter()
                .position(|good| good.id == rules.herd_species[index].animal)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "animal price missing"))?;
            value -= BigInt::from(count) * BigInt::from(prices[animal]);
        }
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    let mut result = BigRational::from_integer(value);
    for (index, good) in rules.goods.iter().enumerate() {
        let carry = projected
            .recipe_state
            .output_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        result += BigRational::new(
            BigInt::from(carry) * BigInt::from(prices[index]),
            1000.into(),
        );
    }
    Ok(result)
}

/// Project all recipe methods together for business value, holding the herd at today's heads.
#[cfg(test)]
pub(crate) fn yearly_recipe_value(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    year: u16,
    month: u8,
    prices: &[u64],
) -> Result<BigRational, DataError> {
    Ok(yearly_recipe_projection(rules, definition, building, year, month, prices)?.0)
}

pub(crate) struct BusinessUpkeep<'a> {
    pub reserved: &'a [u64],
    pub quality: u16,
    pub waters: &'a crate::PlaceWaters,
}

pub(crate) fn yearly_business_value(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    year: u16,
    month: u8,
    prices: &[u64],
    context: &BusinessUpkeep<'_>,
) -> Result<BigRational, DataError> {
    Ok(yearly_recipe_projection_inner(
        rules,
        definition,
        building,
        year,
        month,
        prices,
        Some(context),
    )?
    .0)
}

fn yearly_recipe_projection(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    year: u16,
    month: u8,
    prices: &[u64],
) -> Result<(BigRational, Vec<BigRational>), DataError> {
    yearly_recipe_projection_inner(rules, definition, building, year, month, prices, None)
}

#[expect(
    clippy::too_many_lines,
    reason = "The yearly forecast follows the twelve monthly settlements in order."
)]
fn yearly_recipe_projection_inner(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    mut year: u16,
    mut month: u8,
    prices: &[u64],
    upkeep: Option<&BusinessUpkeep<'_>>,
) -> Result<(BigRational, Vec<BigRational>), DataError> {
    if upkeep.is_none()
        && !building.level_records.iter().any(|record| {
            definition
                .methods
                .get(record.method as usize)
                .is_some_and(|method| !method.recipes.is_empty())
        })
    {
        return Ok((zero(), vec![zero(); rules.goods.len()]));
    }
    let limits = herd_maximums(rules, building)?;
    let mut projected = building.clone();
    if let Some(context) = upkeep {
        if context.reserved.len() != projected.stock.len() {
            return Err(missing_data(
                "business.upkeep".into(),
                "reserve dimensions differ",
            ));
        }
        for (stock, &reserved) in projected.stock.iter_mut().zip(context.reserved) {
            *stock = stock.checked_sub(reserved).ok_or_else(|| {
                missing_data("business.upkeep".into(), "survival reserve exceeds stock")
            })?;
        }
    }
    for record in &mut projected.level_records {
        record.paused = false;
    }
    projected.recipe_state.output_milli.clear();
    projected.recipe_state.output_fractions.clear();
    let rooms = crate::herd_rooms(rules, &projected)?;
    let pools = crate::building_job_pools(definition, &projected.method_levels)?;
    let staffed = pools
        .iter()
        .map(|pool| BigRational::from_integer(pool.places.into()))
        .collect::<Vec<_>>();
    let mut surplus = vec![0_u64; rules.herd_species.len()];
    let mut growth = vec![zero(); rules.herd_species.len()];
    let mut growth_carry = growth.clone();
    for (index, species) in rules.herd_species.iter().enumerate() {
        let Some(limit) = limits[index] else { continue };
        let heads = projected.herds.get(index).copied().unwrap_or(0);
        surplus[index] = heads.saturating_sub(herd_standard_level(rules, limit));
        let Some(capacity) = definition.herds.get(&species.animal) else {
            continue;
        };
        let rate = species
            .births_pm_year
            .saturating_sub(species.deaths_pm_year);
        for record in &projected.level_records {
            let Some(method) = definition.methods.get(record.method as usize) else {
                continue;
            };
            if method.herding.as_deref() != Some(species.animal.as_str()) {
                continue;
            }
            let grazing = record
                .ground
                .as_ref()
                .and_then(|terrain| rules.grazing.get(terrain))
                .and_then(|values| values.get(&species.animal))
                .copied()
                .unwrap_or(0);
            growth[index] += BigRational::new(
                BigInt::from(capacity.maximum) * BigInt::from(grazing) * 7 * BigInt::from(rate),
                10_000_000.into(),
            );
        }
    }
    let mut value = BigInt::from(0);
    let mut upkeep_adjustment = zero();
    let mut milk_made = vec![zero(); rules.goods.len()];
    for step in 0..12 {
        for (index, species) in rules.herd_species.iter().enumerate() {
            growth_carry[index] += &growth[index] / BigInt::from(12);
            let grown = u64::try_from(growth_carry[index].to_integer())
                .map_err(|_| missing_data("recipe.forecast".into(), "growth overflow"))?;
            growth_carry[index] -= BigRational::from_integer(grown.into());
            surplus[index] = surplus[index]
                .checked_add(grown)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "surplus overflow"))?;
            if species.shearing_months.is_empty() {
                continue;
            }
            let Some(room) = rooms[index] else { continue };
            let heads = projected.herds.get(index).copied().unwrap_or(0);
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
                projected.herd_grazing_sums.get(index).copied().unwrap_or(0) / standing
            };
            let prior = projected
                .recipe_state
                .fleece
                .get(&species.animal)
                .copied()
                .unwrap_or(0);
            let natural = crate::herd::ResultStep {
                heads,
                births: 0,
                deaths: 0,
                natural_deaths: 0,
                cap_deaths: 0,
                birth_carry: 0,
                death_carry: 0,
            };
            let fleece = crate::herd::grow_fleece(
                prior,
                heads,
                &natural,
                room,
                grazing,
                &BigRational::from_integer(1.into()),
            )?;
            projected
                .recipe_state
                .fleece
                .insert(species.animal.clone(), fleece);
        }
        let days = ck_sim::days_in_month(year, month)
            .map_err(|error| missing_data("recipe.forecast".into(), &error.to_string()))?;
        let mut output = vec![0_u64; rules.goods.len()];
        let mut opened = vec![0_u64; rules.goods.len()];
        let mut slaughter = vec![0_u64; rules.herd_species.len()];
        let mut head_months = (0..rules.herd_species.len())
            .map(|index| {
                BigRational::from_integer(projected.herds.get(index).copied().unwrap_or(0).into())
            })
            .collect::<Vec<_>>();
        let mut nominal = vec![BTreeMap::new(); projected.level_records.len()];
        settle_all_exact_with_nominal(
            rules,
            definition,
            &mut projected,
            &pools,
            &staffed,
            1,
            u64::from(days),
            1000,
            month,
            prices,
            &mut output,
            &mut opened,
            &mut slaughter,
            &mut head_months,
            &limits,
            None,
            Some(&mut surplus),
            Some(&mut milk_made),
            upkeep.map(|_| nominal.as_mut_slice()),
        )?;
        if let Some(context) = upkeep {
            let year_days = if ck_sim::days_in_month(year, 2)
                .map_err(|error| missing_data("business.upkeep".into(), &error.to_string()))?
                == 29
            {
                366
            } else {
                365
            };
            let mut needs = crate::upkeep::schedule_levels_exact(
                definition,
                &mut projected,
                &pools,
                &staffed,
                crate::upkeep::Period {
                    day_scale: 1,
                    month_days: u64::from(days),
                    year_days,
                    closes_year: month == 12,
                },
            )?;
            needs.extend(crate::upkeep::container_needs(
                definition, &projected, &nominal,
            )?);
            let original = needs.clone();
            let mut mature = projected.clone();
            for record in &mut mature.level_records {
                record.paydays = 13;
            }
            let full_staff = pools.iter().map(|pool| pool.places).collect::<Vec<_>>();
            let forestry_nominal = crate::forestry_level_nominal(
                rules,
                definition,
                &mature,
                &pools,
                &full_staff,
                1,
                1000,
                month,
            )?;
            let own_wood = crate::upkeep::forestry_own_wood(
                rules,
                definition,
                &projected,
                &forestry_nominal,
                &mut needs,
            )?;
            let allocated = crate::upkeep::allocate_building(
                rules,
                prices,
                &mut projected,
                &vec![0; rules.goods.len()],
                &needs,
            )?;
            let factors = crate::upkeep::factors_after_own_wood(
                nominal.len(),
                &original,
                &needs,
                &allocated,
            )?;
            for (index, record) in projected.level_records.iter().enumerate() {
                let method = definition
                    .methods
                    .get(record.method as usize)
                    .ok_or_else(|| missing_data("business.upkeep".into(), "unknown method"))?;
                let gross = crate::switching::normal_forecast_value(
                    rules,
                    definition,
                    prices,
                    method,
                    record.ground.as_deref(),
                    month,
                    context.quality,
                    context.waters,
                )?;
                let own = if own_wood[index] > zero() {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| good.id == "hardwood")
                        .ok_or_else(|| {
                            missing_data("business.upkeep".into(), "missing hardwood")
                        })?;
                    &own_wood[index] * BigInt::from(prices[good])
                } else {
                    zero()
                };
                upkeep_adjustment -=
                    &own + (gross - &own) * (BigRational::from_integer(1.into()) - &factors[index]);
            }
            for allocation in &allocated {
                for (&count, &price) in allocation.opened.iter().zip(prices) {
                    upkeep_adjustment -= BigInt::from(count) * BigInt::from(price);
                }
            }
            for (id, milli) in crate::upkeep::reduce_outputs(&nominal, &factors)? {
                credit_output(rules, &mut projected, &mut output, &id, milli)?;
            }
        }
        for (index, made) in output.into_iter().enumerate() {
            value += BigInt::from(made) * BigInt::from(prices[index]);
            value -= BigInt::from(opened[index]) * BigInt::from(prices[index]);
            projected.stock[index] = projected.stock[index]
                .checked_add(made)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "stock overflow"))?;
        }
        for (index, count) in slaughter.into_iter().enumerate() {
            let animal = rules
                .goods
                .iter()
                .position(|good| good.id == rules.herd_species[index].animal)
                .ok_or_else(|| missing_data("recipe.forecast".into(), "animal price missing"))?;
            value -= BigInt::from(count) * BigInt::from(prices[animal]);
        }
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    let mut result = BigRational::from_integer(value) + upkeep_adjustment;
    for (index, good) in rules.goods.iter().enumerate() {
        let carry = projected
            .recipe_state
            .output_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        result += BigRational::new(
            BigInt::from(carry) * BigInt::from(prices[index]),
            1000.into(),
        );
        result += fraction_value(projected.recipe_state.output_fractions.get(&good.id))?
            * BigInt::from(prices[index])
            / BigInt::from(1000);
    }
    Ok((result, milk_made))
}

/// Twelve months of wool at full staffing, holding the present headcounts fixed.
#[cfg(test)]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
pub(crate) fn yearly_shearing_value(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    mut year: u16,
    mut month: u8,
    prices: &[u64],
) -> Result<BigRational, DataError> {
    if building.herds.is_empty()
        || !building.level_records.iter().any(|record| {
            definition
                .methods
                .get(record.method as usize)
                .is_some_and(|method| {
                    method
                        .recipes
                        .iter()
                        .any(|recipe| matches!(recipe.input, RecipeInput::Shear(_)))
                })
        })
    {
        return Ok(zero());
    }
    let mut projected = building.clone();
    for record in &mut projected.level_records {
        record.paused = false;
    }
    projected.recipe_state.output_milli.clear();
    let rooms = crate::herd_rooms(rules, &projected)?;
    let pools = crate::building_job_pools(definition, &projected.method_levels)?;
    let staffed = pools.iter().map(|pool| pool.places).collect::<Vec<_>>();
    let mut output = vec![0_u64; rules.goods.len()];
    for step in 0..12 {
        for (index, species) in rules.herd_species.iter().enumerate() {
            if species.shearing_months.is_empty() {
                continue;
            }
            let Some(room) = rooms.get(index).copied().flatten() else {
                continue;
            };
            let heads = *projected.herds.get(index).ok_or_else(|| {
                missing_data("recipe.forecast".into(), "herd dimensions do not match")
            })?;
            let standing = projected
                .level_records
                .iter()
                .filter(|record| {
                    definition
                        .methods
                        .get(record.method as usize)
                        .is_some_and(|method| method.herding.as_deref() == Some(&species.animal))
                })
                .count() as u64;
            let grazing = if standing == 0 {
                0
            } else {
                projected.herd_grazing_sums.get(index).copied().unwrap_or(0) / standing
            };
            let prior = projected
                .recipe_state
                .fleece
                .get(&species.animal)
                .copied()
                .unwrap_or(0);
            let natural = crate::herd::ResultStep {
                heads,
                births: 0,
                deaths: 0,
                natural_deaths: 0,
                cap_deaths: 0,
                birth_carry: 0,
                death_carry: 0,
            };
            let fleece = crate::herd::grow_fleece(
                prior,
                heads,
                &natural,
                room,
                grazing,
                &BigRational::from_integer(1.into()),
            )?;
            projected
                .recipe_state
                .fleece
                .insert(species.animal.clone(), fleece);
        }
        let days = ck_sim::days_in_month(year, month)
            .map_err(|error| missing_data("recipe.forecast".into(), &error.to_string()))?;
        settle_shearing(
            rules,
            definition,
            &mut projected,
            &pools,
            &staffed,
            1,
            u64::from(days),
            1000,
            month,
            prices,
            &mut output,
        )?;
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("recipe.forecast".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    let mut value = BigRational::from_integer(0.into());
    for (index, good) in rules.goods.iter().enumerate() {
        let whole = BigInt::from(output[index]) * 1000;
        let carry = projected
            .recipe_state
            .output_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        value += BigRational::new(
            (whole + BigInt::from(carry)) * BigInt::from(prices[index]),
            1000.into(),
        );
    }
    Ok(value)
}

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
        .map(|amount| BigRational::from_integer((*amount).into()))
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
    staffed: &[BigRational],
    day_scale: u64,
    month_days: u64,
    manager_pm: u64,
    month: u8,
    prices: &[u64],
    output: &mut [u64],
    shared_head_months: Option<&mut Vec<BigRational>>,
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
            .map(|heads| BigRational::from_integer(BigInt::from(*heads)))
            .collect::<Vec<_>>();
        &mut local_head_months
    };
    let mut made = BTreeMap::<usize, BigRational>::new();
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
            .fold(BigRational::from_integer(0.into()), |sum, (_, days)| {
                sum + days
            })
            * BigRational::new(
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
                outputs.push((good, scaled));
            }
            let limit = head_months.get(species_index).cloned().ok_or_else(|| {
                missing_data("recipe.milk".into(), "herd dimensions do not match")
            })?;
            candidates.push(Candidate {
                input: Some(species_index),
                limit,
                work_per_unit: BigRational::new(BigInt::from(recipe.work_milli), 1000.into()),
                output_value: BigRational::new(value, 1000.into()),
            });
            mapping.push(outputs);
        }
        let used = allocate(capacity, &candidates, head_months)?;
        for (quantity, outputs) in used.into_iter().zip(mapping) {
            for (good, scaled) in outputs {
                *made
                    .entry(good)
                    .or_insert_with(|| BigRational::from_integer(0.into())) +=
                    &quantity * BigRational::new(scaled, 1000.into());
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
        .map(|amount| BigRational::from_integer((*amount).into()))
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
    staffed: &[BigRational],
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
            * BigRational::new(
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
                        BigRational::new(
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
                        BigRational::from_integer(BigInt::from(building.stock[index]))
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
                    work_per_unit: BigRational::new(
                        BigInt::from(item.work_milli),
                        BigInt::from(1000) * BigInt::from(item.input_units),
                    ),
                    output_value: BigRational::new(value, BigInt::from(item.input_units)),
                });
                mapping.push((input, item));
            }
            let used = allocate(capacity.clone(), &candidates, &mut ledger)?;
            let mut drawn = vec![0_u64; goods];
            for ((quantity, (input, item)), candidate) in
                used.into_iter().zip(mapping).zip(&candidates)
            {
                let milli = u64::try_from(
                    (&quantity * BigRational::from_integer(1000.into())).to_integer(),
                )
                .map_err(|_| missing_data("recipe.goods".into(), "input overflow"))?;
                drawn[input] = drawn[input]
                    .checked_add(milli)
                    .ok_or_else(|| missing_data("recipe.goods".into(), "input overflow"))?;
                capacity -=
                    BigRational::new(BigInt::from(milli), 1000.into()) * &candidate.work_per_unit;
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

fn exact_carcass_work(work: &WorkInHand) -> Result<BigRational, DataError> {
    Ok(BigRational::from_integer(work.work_milli.into())
        + fraction_value(work.work_fraction.as_ref())?)
}

fn exact_carcass_output(work: &WorkInHand, id: &str) -> Result<BigRational, DataError> {
    Ok(
        BigRational::from_integer(work.outputs_milli.get(id).copied().unwrap_or(0).into())
            + fraction_value(work.output_fractions.get(id))?,
    )
}

fn spend_carcass_exact(
    work: &mut WorkInHand,
    capacity: &mut BigRational,
    made: &mut BTreeMap<String, BigRational>,
) -> Result<BigRational, DataError> {
    let remaining = exact_carcass_work(work)?;
    if remaining <= zero() {
        return Err(missing_data("recipe.work".into(), "empty work in hand"));
    }
    let spent = (capacity.clone() * BigInt::from(1000)).min(remaining.clone());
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
    let days = spent / BigInt::from(1000);
    *capacity -= &days;
    Ok(days)
}

fn credit_recipe_amount(
    made: &mut BTreeMap<String, BigRational>,
    recipe: &crate::Recipe,
    amount: &BigRational,
    share: u64,
) {
    for (id, quantity) in &recipe.outputs_milli {
        *made.entry(id.clone()).or_insert_with(zero) += amount
            * BigRational::new(
                BigInt::from(*quantity) * BigInt::from(share),
                BigInt::from(1000) * BigInt::from(recipe.input_units),
            );
    }
}

fn priced_outputs(
    rules: &Rules,
    prices: &[u64],
    outputs: &BTreeMap<String, u64>,
) -> Result<BigRational, DataError> {
    let mut value = BigInt::from(0);
    for (id, amount) in outputs {
        let index = rules
            .goods
            .iter()
            .position(|good| good.id == *id)
            .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown output"))?;
        value += BigInt::from(*amount) * BigInt::from(prices[index]);
    }
    Ok(BigRational::new(value, 1000.into()))
}

pub(crate) struct ForecastTrace {
    remaining: Vec<Vec<(usize, BigRational)>>,
    values: Vec<BigRational>,
    old_pantry: Vec<BigRational>,
    fresh_pantry: Vec<BigRational>,
    last_fresh: Vec<Option<usize>>,
}

struct OutputAttribution {
    remaining: Vec<Vec<(usize, BigRational)>>,
    outputs: Vec<BTreeMap<String, BigRational>>,
}

impl OutputAttribution {
    fn new(methods: usize, levels: usize) -> Self {
        Self {
            remaining: vec![Vec::new(); methods],
            outputs: vec![BTreeMap::new(); levels],
        }
    }

    fn assign(
        &mut self,
        method: usize,
        work: &BigRational,
        before: &BTreeMap<String, BigRational>,
        after: &BTreeMap<String, BigRational>,
    ) -> Result<(), DataError> {
        if work <= &zero() {
            return Ok(());
        }
        let mut left = work.clone();
        for (level, available) in &mut self.remaining[method] {
            let part = left.clone().min(available.clone());
            if part <= zero() {
                continue;
            }
            let share = &part / work;
            for (id, amount) in after {
                let prior = before.get(id).cloned().unwrap_or_else(zero);
                let delta = amount - prior;
                if delta < zero() {
                    return Err(missing_data("recipe.output".into(), "output decreased"));
                }
                *self.outputs[*level].entry(id.clone()).or_insert_with(zero) +=
                    delta * &share / BigInt::from(1000);
            }
            *available -= &part;
            left -= part;
            if left == zero() {
                break;
            }
        }
        if left > zero() {
            return Err(missing_data(
                "recipe.output".into(),
                "work exceeds level capacity",
            ));
        }
        Ok(())
    }
}

impl ForecastTrace {
    fn new(
        rules: &Rules,
        definition: &BuildingType,
        building: &BuildingState,
        month_days: u64,
    ) -> Result<Self, DataError> {
        let mut remaining = vec![Vec::new(); definition.methods.len()];
        for (method_index, method) in definition.methods.iter().enumerate() {
            let Some(producer) = method.producer.as_deref() else {
                continue;
            };
            let Some(job) = method.jobs.iter().find(|job| job.id == producer) else {
                continue;
            };
            let capacity =
                BigRational::from_integer(BigInt::from(job.places) * BigInt::from(month_days));
            let mut records = building
                .level_records
                .iter()
                .enumerate()
                .filter(|(_, record)| record.method as usize == method_index)
                .collect::<Vec<_>>();
            records.sort_by_key(|(index, record)| (record.paused, *index));
            remaining[method_index] = records
                .into_iter()
                .map(|(index, _)| (index, capacity.clone()))
                .collect();
        }
        Ok(Self {
            remaining,
            values: vec![zero(); building.level_records.len()],
            old_pantry: rules
                .goods
                .iter()
                .map(|good| {
                    let whole = building
                        .recipe_state
                        .pantry_milli
                        .get(&good.id)
                        .copied()
                        .unwrap_or(0);
                    Ok(BigRational::from_integer(whole.into())
                        + fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?)
                })
                .collect::<Result<Vec<_>, DataError>>()?,
            fresh_pantry: vec![zero(); rules.goods.len()],
            last_fresh: vec![None; rules.goods.len()],
        })
    }

    fn consume(
        &mut self,
        method: usize,
        work: &BigRational,
        output: &BigRational,
        debit: &BigRational,
    ) -> Result<Option<usize>, DataError> {
        if work <= &zero() {
            return Ok(None);
        }
        let mut left = work.clone();
        let mut last = None;
        for (index, remaining) in &mut self.remaining[method] {
            if left <= zero() {
                break;
            }
            let part = left.clone().min(remaining.clone());
            if part <= zero() {
                continue;
            }
            let share = &part / work;
            self.values[*index] += (output - debit) * share;
            *remaining -= &part;
            left -= part;
            last = Some(*index);
        }
        if left > zero() {
            return Err(missing_data(
                "recipe.forecast".into(),
                "work exceeds standing capacity",
            ));
        }
        Ok(last)
    }

    fn finish(mut self, prices: &[u64]) -> Vec<BigRational> {
        for (good, remainder) in self.fresh_pantry.into_iter().enumerate() {
            if let Some(index) = self.last_fresh[good] {
                self.values[index] -= remainder * BigInt::from(prices[good]) / BigInt::from(1000);
            }
        }
        self.values
    }
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "A pooled recipe settles work, stocks, output and forecast accounting together."
)]
fn settle_batch_method(
    rules: &Rules,
    method: &crate::Method,
    method_index: usize,
    building: &mut BuildingState,
    month: u8,
    prices: &[u64],
    capacity: &mut BigRational,
    made: &mut BTreeMap<String, BigRational>,
    opened: &mut [u64],
    mut trace: Option<&mut ForecastTrace>,
    mut output_attribution: Option<&mut OutputAttribution>,
) -> Result<(), DataError> {
    let mut order = method
        .recipes
        .iter()
        .map(|item| Ok((item, priced_outputs(rules, prices, &item.outputs_milli)?)))
        .collect::<Result<Vec<_>, DataError>>()?;
    order.sort_by(|(a, av), (b, bv)| {
        (bv * BigInt::from(a.work_milli)).cmp(&(av * BigInt::from(b.work_milli)))
    });
    for (item, _) in order {
        if *capacity <= zero() {
            break;
        }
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
        let mut available = Vec::with_capacity(rules.goods.len());
        for (index, good) in rules.goods.iter().enumerate() {
            let pantry = building
                .recipe_state
                .pantry_milli
                .get(&good.id)
                .copied()
                .unwrap_or(0);
            let units = building.stock[index]
                .checked_mul(1000)
                .and_then(|value| value.checked_add(pantry))
                .ok_or_else(|| missing_data("recipe.batch".into(), "available input overflow"))?;
            available.push(units);
        }
        let plan =
            crate::recipe_batch::plan_recipe(rules, prices, method, item, &available, capacity)?;
        if plan.inputs.batches == zero() {
            continue;
        }
        let mut debit_value = zero();
        let mut fresh_goods = Vec::new();
        for (index, &debit) in plan
            .inputs
            .debit_milli
            .iter()
            .enumerate()
            .filter(|(_, debit)| **debit > 0)
        {
            let id = &rules.goods[index].id;
            let old = BigRational::from_integer(
                building
                    .recipe_state
                    .pantry_milli
                    .get(id)
                    .copied()
                    .unwrap_or(0)
                    .into(),
            ) + fraction_value(building.recipe_state.pantry_fractions.get(id))?;
            let debit = BigRational::from_integer(debit.into());
            let from_pantry = old.clone().min(debit.clone());
            let from_stock = &debit - &from_pantry;
            let units = u64::try_from((&from_stock / BigInt::from(1000)).ceil().to_integer())
                .map_err(|_| missing_data("recipe.batch".into(), "opening overflow"))?;
            building.stock[index] = building.stock[index]
                .checked_sub(units)
                .ok_or_else(|| missing_data("recipe.batch".into(), "stock underflow"))?;
            opened[index] = opened[index]
                .checked_add(units)
                .ok_or_else(|| missing_data("recipe.batch".into(), "opening overflow"))?;
            if let Some(trace) = trace.as_deref_mut() {
                let previous = trace.old_pantry[index].clone().min(from_pantry.clone());
                trace.old_pantry[index] -= &previous;
                let newly_used = &from_pantry - previous + &from_stock;
                trace.fresh_pantry[index] += BigInt::from(units) * 1000;
                trace.fresh_pantry[index] -= &newly_used;
                if trace.fresh_pantry[index] < zero() {
                    return Err(missing_data("recipe.forecast".into(), "pantry underflow"));
                }
                debit_value += &newly_used * BigInt::from(prices[index]) / BigInt::from(1000);
                if newly_used > zero() || units > 0 {
                    fresh_goods.push(index);
                }
            }
            let remaining = old + BigInt::from(units) * 1000 - debit;
            let (whole, fraction) = split_fraction(&remaining)?;
            building.recipe_state.pantry_milli.insert(id.clone(), whole);
            if let Some(fraction) = fraction {
                building
                    .recipe_state
                    .pantry_fractions
                    .insert(id.clone(), fraction);
            } else {
                building.recipe_state.pantry_fractions.remove(id);
            }
        }
        let work = &plan.inputs.batches * BigRational::new(item.work_milli.into(), 1000.into());
        let prior = output_attribution.as_ref().map(|_| made.clone());
        let mut output_value = zero();
        for (id, amount) in &plan.outputs {
            let good = rules
                .goods
                .iter()
                .position(|good| &good.id == id)
                .ok_or_else(|| missing_data("recipe.batch".into(), "unknown output"))?;
            output_value += amount * BigInt::from(prices[good]);
            *made.entry(id.clone()).or_insert_with(zero) += amount * BigInt::from(1000);
        }
        if let (Some(attribution), Some(prior)) = (output_attribution.as_deref_mut(), prior) {
            attribution.assign(method_index, &work, &prior, made)?;
        }
        if let Some(trace) = trace.as_deref_mut() {
            let last = trace.consume(method_index, &work, &output_value, &debit_value)?;
            for good in fresh_goods {
                trace.last_fresh[good] = last;
            }
        }
        *capacity -= work;
    }
    Ok(())
}

/// Settle each method's recipes against one work budget and shared input ledgers.
#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "Mixed recipes must rank and consume their inputs against one shared method budget."
)]
pub(crate) fn settle_all_exact(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[BigRational],
    day_scale: u64,
    month_days: u64,
    manager_pm: u64,
    month: u8,
    prices: &[u64],
    output: &mut [u64],
    opened: &mut [u64],
    slaughter: &mut [u64],
    head_months: &mut [BigRational],
    soft_limits: &[Option<u64>],
    trace: Option<&mut ForecastTrace>,
    business_surplus: Option<&mut [u64]>,
    milk_made: Option<&mut [BigRational]>,
) -> Result<(), DataError> {
    settle_all_exact_with_nominal(
        rules,
        definition,
        building,
        pools,
        staffed,
        day_scale,
        month_days,
        manager_pm,
        month,
        prices,
        output,
        opened,
        slaughter,
        head_months,
        soft_limits,
        trace,
        business_surplus,
        milk_made,
        None,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Forecasts share the same recipe settlement inputs."
)]
pub(crate) fn settle_all_exact_with_nominal(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[BigRational],
    day_scale: u64,
    month_days: u64,
    manager_pm: u64,
    month: u8,
    prices: &[u64],
    output: &mut [u64],
    opened: &mut [u64],
    slaughter: &mut [u64],
    head_months: &mut [BigRational],
    soft_limits: &[Option<u64>],
    trace: Option<&mut ForecastTrace>,
    business_surplus: Option<&mut [u64]>,
    milk_made: Option<&mut [BigRational]>,
    nominal: Option<&mut [BTreeMap<String, BigRational>]>,
) -> Result<(), DataError> {
    settle_all_exact_combined(
        rules,
        definition,
        building,
        pools,
        staffed,
        day_scale,
        month_days,
        manager_pm,
        month,
        prices,
        output,
        opened,
        slaughter,
        head_months,
        soft_limits,
        trace,
        business_surplus,
        milk_made,
        nominal,
        None,
    )
}

#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "The estate witness uses the production recipe inputs."
)]
pub(crate) fn settle_all_exact_with_locks(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[BigRational],
    day_scale: u64,
    month_days: u64,
    manager_pm: u64,
    month: u8,
    prices: &[u64],
    output: &mut [u64],
    opened: &mut [u64],
    slaughter: &mut [u64],
    head_months: &mut [BigRational],
    soft_limits: &[Option<u64>],
    trace: Option<&mut ForecastTrace>,
    business_surplus: Option<&mut [u64]>,
    milk_made: Option<&mut [BigRational]>,
    estate: Option<(&crate::contracts::PlaceEstateLocks, usize)>,
) -> Result<(), DataError> {
    settle_all_exact_combined(
        rules,
        definition,
        building,
        pools,
        staffed,
        day_scale,
        month_days,
        manager_pm,
        month,
        prices,
        output,
        opened,
        slaughter,
        head_months,
        soft_limits,
        trace,
        business_surplus,
        milk_made,
        None,
        estate,
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Mixed recipes share a single ordered allocation."
)]
pub(crate) fn settle_all_exact_combined(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[BigRational],
    day_scale: u64,
    month_days: u64,
    manager_pm: u64,
    month: u8,
    prices: &[u64],
    output: &mut [u64],
    opened: &mut [u64],
    slaughter: &mut [u64],
    head_months: &mut [BigRational],
    soft_limits: &[Option<u64>],
    mut trace: Option<&mut ForecastTrace>,
    mut business_surplus: Option<&mut [u64]>,
    mut milk_made: Option<&mut [BigRational]>,
    mut nominal: Option<&mut [BTreeMap<String, BigRational>]>,
    estate: Option<(&crate::contracts::PlaceEstateLocks, usize)>,
) -> Result<(), DataError> {
    if day_scale == 0
        || !(1..=12).contains(&month)
        || prices.len() != rules.goods.len()
        || output.len() != rules.goods.len()
        || opened.len() != rules.goods.len()
        || slaughter.len() != rules.herd_species.len()
        || head_months.len() != rules.herd_species.len()
        || soft_limits.len() != rules.herd_species.len()
        || business_surplus
            .as_ref()
            .is_some_and(|surplus| surplus.len() != rules.herd_species.len())
        || milk_made
            .as_ref()
            .is_some_and(|made| made.len() != rules.goods.len())
    {
        return Err(missing_data("recipe.mixed".into(), "invalid dimensions"));
    }
    let mut made_by_method = vec![BTreeMap::new(); definition.methods.len()];
    let mut output_attribution = nominal
        .as_ref()
        .map(|_| OutputAttribution::new(definition.methods.len(), building.level_records.len()));
    let mut attribution = BTreeMap::new();
    for (method_index, method) in definition.methods.iter().enumerate() {
        let made = &mut made_by_method[method_index];
        if method.recipes.is_empty() {
            continue;
        }
        let working = building
            .level_records
            .iter()
            .any(|record| !record.paused && record.method as usize == method_index);
        if !working {
            if let Some(spoiled) = building.recipe_state.work_in_hand.remove(&method.id) {
                let ids = spoiled
                    .outputs_milli
                    .keys()
                    .chain(spoiled.output_fractions.keys())
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>();
                for id in ids {
                    let quantity = exact_carcass_output(&spoiled, &id)?
                        + fraction_value(building.recipe_state.spoiled_fractions.get(&id))?;
                    let (amount, fraction) = split_fraction(&quantity)?;
                    if let Some(fraction) = fraction {
                        building
                            .recipe_state
                            .spoiled_fractions
                            .insert(id.clone(), fraction);
                    } else {
                        building.recipe_state.spoiled_fractions.remove(&id);
                    }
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
            .ok_or_else(|| missing_data("recipe.mixed".into(), "missing producer"))?;
        if let std::collections::btree_map::Entry::Vacant(entry) = attribution.entry(producer) {
            entry.insert(crate::attributed_job_days_exact(
                definition, building, pools, staffed, producer,
            )?);
        }
        if let Some(output_attribution) = output_attribution.as_mut() {
            output_attribution.remaining[method_index] = building
                .level_records
                .iter()
                .enumerate()
                .zip(&attribution[producer])
                .filter(|((_, record), _)| !record.paused && record.method as usize == method_index)
                .map(|((index, _), days)| {
                    (
                        index,
                        days * BigRational::new(
                            BigInt::from(month_days) * BigInt::from(manager_pm),
                            BigInt::from(day_scale) * 1000,
                        ),
                    )
                })
                .collect();
            if let Some(trace) = trace.as_ref() {
                output_attribution.remaining[method_index].sort_by_key(|(index, _)| {
                    trace.remaining[method_index]
                        .iter()
                        .position(|(record, _)| record == index)
                        .unwrap_or(usize::MAX)
                });
            }
        }
        let mut capacity = building
            .level_records
            .iter()
            .zip(&attribution[producer])
            .filter(|(record, _)| !record.paused && record.method as usize == method_index)
            .fold(zero(), |sum, (_, days)| sum + days)
            * BigRational::new(
                BigInt::from(month_days) * BigInt::from(manager_pm),
                BigInt::from(day_scale) * 1000,
            );
        if method.recipes.iter().any(|item| {
            matches!(item.input, RecipeInput::Class(_))
                || item.input_denominator != 1
                || !item.extra_inputs.is_empty()
                || !item.physical_byproducts.is_empty()
        }) {
            let mut reserved = Vec::with_capacity(building.stock.len());
            for (good, stock) in building.stock.iter_mut().enumerate() {
                let free = if let Some((locks, index)) = estate {
                    locks
                        .building_available(
                            index,
                            crate::contracts::Resource::Good(u32::try_from(good).map_err(
                                |_| missing_data("recipe.estate".into(), "good index overflow"),
                            )?),
                            *stock,
                        )
                        .ok_or_else(|| missing_data("recipe.estate".into(), "invalid stock lock"))?
                } else {
                    *stock
                };
                reserved.push(*stock - free);
                *stock = free;
            }
            settle_batch_method(
                rules,
                method,
                method_index,
                building,
                month,
                prices,
                &mut capacity,
                made,
                opened,
                trace.as_deref_mut(),
                output_attribution.as_mut(),
            )?;
            for (stock, held) in building.stock.iter_mut().zip(reserved) {
                *stock = stock
                    .checked_add(held)
                    .ok_or_else(|| missing_data("recipe.estate".into(), "stock overflow"))?;
            }
            continue;
        }
        if let Some(mut work) = building.recipe_state.work_in_hand.remove(&method.id) {
            let total_work = exact_carcass_work(&work)? / BigInt::from(1000);
            let total_value = if trace.is_some() {
                let mut value = zero();
                for id in work
                    .outputs_milli
                    .keys()
                    .chain(work.output_fractions.keys())
                    .collect::<std::collections::BTreeSet<_>>()
                {
                    let index = rules
                        .goods
                        .iter()
                        .position(|good| &good.id == id)
                        .ok_or_else(|| missing_data("recipe.forecast".into(), "unknown output"))?;
                    value += exact_carcass_output(&work, id)? * BigInt::from(prices[index])
                        / BigInt::from(1000);
                }
                value
            } else {
                zero()
            };
            let prior = output_attribution.as_ref().map(|_| made.clone());
            let spent = spend_carcass_exact(&mut work, &mut capacity, made)?;
            if let (Some(attribution), Some(prior)) = (output_attribution.as_mut(), prior) {
                attribution.assign(method_index, &spent, &prior, made)?;
            }
            if let Some(trace) = trace.as_deref_mut()
                && spent > zero()
            {
                trace.consume(
                    method_index,
                    &spent,
                    &(&total_value * &spent / &total_work),
                    &zero(),
                )?;
            }
            if work.work_milli > 0 || work.work_fraction.is_some() {
                building
                    .recipe_state
                    .work_in_hand
                    .insert(method.id.clone(), work);
                continue;
            }
        }
        let culture = building.recipe_state.culture.clone();
        let mut candidates = Vec::new();
        for recipe in &method.recipes {
            let work = BigRational::new(
                recipe.work_milli.into(),
                BigInt::from(1000) * BigInt::from(recipe.input_units),
            );
            let mut share = 1000_u64;
            let mut species_index = None;
            match &recipe.input {
                RecipeInput::Good(_) => {}
                RecipeInput::Class(_) => {
                    return Err(missing_data(
                        "recipe.mixed".into(),
                        "class input needs batch allocation",
                    ));
                }
                RecipeInput::Milk(species)
                | RecipeInput::Butcher(species)
                | RecipeInput::Shear(species) => {
                    let index = rules
                        .herd_species
                        .iter()
                        .position(|item| item.animal == *species)
                        .ok_or_else(|| missing_data("recipe.mixed".into(), "unknown species"))?;
                    let heads = if matches!(recipe.input, RecipeInput::Butcher(_)) {
                        business_surplus.as_ref().map_or_else(
                            || building.herds.get(index).copied().unwrap_or(0),
                            |surplus| surplus[index],
                        )
                    } else {
                        building.herds.get(index).copied().unwrap_or(0)
                    };
                    if heads == 0 {
                        continue;
                    }
                    species_index = Some(index);
                    if matches!(recipe.input, RecipeInput::Milk(_))
                        && !culture
                            .as_deref()
                            .is_some_and(|culture| rules.peoples.milks(culture, species))
                    {
                        continue;
                    }
                    if matches!(recipe.input, RecipeInput::Butcher(_))
                        && !culture
                            .as_deref()
                            .is_some_and(|culture| rules.peoples.eats(culture, species))
                    {
                        continue;
                    }
                    if matches!(recipe.input, RecipeInput::Shear(_))
                        && !rules.herd_species[index].shearing_months.contains(&month)
                    {
                        continue;
                    }
                }
            }
            if let Some(season) = &recipe.season {
                share = u64::from(
                    *rules
                        .seasons
                        .get(season)
                        .and_then(|curve| curve.get(usize::from(month - 1)))
                        .ok_or_else(|| missing_data("recipe.mixed".into(), "unknown season"))?,
                );
                if share == 0 {
                    continue;
                }
                if !matches!(recipe.input, RecipeInput::Milk(_)) {
                    share = 1000;
                }
            }
            let mut value = BigRational::from_integer(0.into());
            for (id, amount) in &recipe.outputs_milli {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(|| missing_data("recipe.mixed".into(), "unknown output"))?;
                value += BigRational::new(
                    BigInt::from(*amount) * BigInt::from(share) * BigInt::from(prices[good]),
                    BigInt::from(1_000_000) * BigInt::from(recipe.input_units),
                );
            }
            if let RecipeInput::Butcher(species) = &recipe.input {
                let animal = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *species)
                    .ok_or_else(|| missing_data("recipe.mixed".into(), "unknown animal"))?;
                if value <= BigRational::from_integer(prices[animal].into()) {
                    continue;
                }
            }
            if let (RecipeInput::Shear(species), Some(index)) = (&recipe.input, species_index) {
                let heads = building.herds[index];
                let fleece = building
                    .recipe_state
                    .fleece
                    .get(species)
                    .copied()
                    .unwrap_or(0);
                if heads == 0 || fleece == 0 {
                    continue;
                }
                value *= BigRational::new(BigInt::from(fleece), BigInt::from(heads) * 12_000);
            }
            candidates.push((recipe, work, value, share, species_index));
        }
        candidates.sort_by(|a, b| (&b.2 * &a.1).cmp(&(&a.2 * &b.1)));
        for pantry_only in [true, false] {
            for (recipe, work, value, share, species) in &candidates {
                if capacity <= zero() {
                    break;
                }
                match &recipe.input {
                    RecipeInput::Good(id) => {
                        let good = rules
                            .goods
                            .iter()
                            .position(|good| good.id == *id)
                            .ok_or_else(|| missing_data("recipe.mixed".into(), "unknown input"))?;
                        let pantry_whole = building
                            .recipe_state
                            .pantry_milli
                            .get(id)
                            .copied()
                            .unwrap_or(0);
                        let pantry = BigRational::from_integer(pantry_whole.into())
                            + fraction_value(building.recipe_state.pantry_fractions.get(id))?;
                        let physical = building
                            .storehouse_accounts
                            .as_ref()
                            .map_or(building.stock[good], |accounts| accounts.communal[good]);
                        let stock = if pantry_only {
                            0
                        } else if let Some((locks, building_index)) = estate {
                            locks
                                .building_available(
                                    building_index,
                                    crate::contracts::Resource::Good(u32::try_from(good).map_err(
                                        |_| {
                                            missing_data(
                                                "recipe.estate".into(),
                                                "good index overflow",
                                            )
                                        },
                                    )?),
                                    physical,
                                )
                                .ok_or_else(|| {
                                    missing_data("recipe.estate".into(), "invalid stock lock")
                                })?
                        } else {
                            physical
                        };
                        let available =
                            pantry.clone() + BigRational::from_integer(BigInt::from(stock) * 1000);
                        let milli = (&capacity / work * BigInt::from(1000)).min(available);
                        if milli == zero() {
                            continue;
                        }
                        let from_pantry = pantry.clone().min(milli.clone());
                        let from_stock = &milli - &from_pantry;
                        let (floor, remainder) =
                            split_fraction(&(&from_stock / BigInt::from(1000)))?;
                        let units = floor
                            .checked_add(u64::from(remainder.is_some()))
                            .ok_or_else(|| missing_data("recipe.mixed".into(), "input overflow"))?;
                        if let Some(trace) = trace.as_deref_mut() {
                            let old = trace.old_pantry[good].clone().min(from_pantry.clone());
                            trace.old_pantry[good] -= &old;
                            let fresh_from_pantry = &from_pantry - &old;
                            let new = &fresh_from_pantry + &from_stock;
                            trace.fresh_pantry[good] += BigInt::from(units) * 1000;
                            trace.fresh_pantry[good] -= &new;
                            if trace.fresh_pantry[good] < zero() {
                                return Err(missing_data(
                                    "recipe.forecast".into(),
                                    "pantry underflow",
                                ));
                            }
                            for (quantity, is_new) in [(old, false), (new, true)] {
                                if quantity == zero() {
                                    continue;
                                }
                                let amount = quantity / BigInt::from(1000);
                                let spent = &amount * work;
                                let last = trace.consume(
                                    method_index,
                                    &spent,
                                    &(&amount * value),
                                    &(&amount
                                        * BigInt::from(if is_new { prices[good] } else { 0 })),
                                )?;
                                if is_new {
                                    trace.last_fresh[good] = last;
                                }
                            }
                        }
                        if building.storehouse_accounts.is_some() {
                            crate::debit_storehouse(building, None, good, units)?;
                        } else {
                            building.stock[good] =
                                building.stock[good].checked_sub(units).ok_or_else(|| {
                                    missing_data("recipe.mixed".into(), "stock underflow")
                                })?;
                        }
                        opened[good] = opened[good]
                            .checked_add(units)
                            .ok_or_else(|| missing_data("recipe.mixed".into(), "input overflow"))?;
                        let rest = pantry - from_pantry + BigInt::from(units) * 1000 - from_stock;
                        let (whole, fraction) = split_fraction(&rest)?;
                        building.recipe_state.pantry_milli.insert(id.clone(), whole);
                        if let Some(fraction) = fraction {
                            building
                                .recipe_state
                                .pantry_fractions
                                .insert(id.clone(), fraction);
                        } else {
                            building.recipe_state.pantry_fractions.remove(id);
                        }
                        let amount = milli / BigInt::from(1000);
                        let prior = output_attribution.as_ref().map(|_| made.clone());
                        credit_recipe_amount(made, recipe, &amount, 1000);
                        let spent = &amount * work;
                        if let (Some(attribution), Some(prior)) =
                            (output_attribution.as_mut(), prior)
                        {
                            attribution.assign(method_index, &spent, &prior, made)?;
                        }
                        capacity -= spent;
                    }
                    RecipeInput::Milk(_) if !pantry_only => {
                        let index = species.expect("milk species was resolved");
                        let amount = (&capacity / work).min(head_months[index].clone());
                        if let Some(milk_made) = milk_made.as_deref_mut() {
                            for (id, quantity) in &recipe.outputs_milli {
                                let good = rules
                                    .goods
                                    .iter()
                                    .position(|good| good.id == *id)
                                    .ok_or_else(|| {
                                        missing_data("recipe.output".into(), "unknown output")
                                    })?;
                                milk_made[good] += &amount
                                    * BigRational::new(
                                        BigInt::from(*quantity) * BigInt::from(*share),
                                        1_000_000.into(),
                                    );
                            }
                        }
                        if let Some(trace) = trace.as_deref_mut() {
                            trace.consume(
                                method_index,
                                &(&amount * work),
                                &(&amount * value),
                                &zero(),
                            )?;
                        }
                        let prior = output_attribution.as_ref().map(|_| made.clone());
                        credit_recipe_amount(made, recipe, &amount, *share);
                        if let (Some(attribution), Some(prior)) =
                            (output_attribution.as_mut(), prior)
                        {
                            attribution.assign(method_index, &(&amount * work), &prior, made)?;
                        }
                        head_months[index] -= &amount;
                        capacity -= amount * work;
                    }
                    RecipeInput::Butcher(name) if !pantry_only => {
                        let index = species.expect("butcher species was resolved");
                        let line = herd_standard_level(rules, soft_limits[index].unwrap_or(0));
                        let physical = building.herds[index];
                        let locked = if let Some((locks, building_index)) = estate {
                            physical
                                .checked_sub(
                                    locks
                                        .building_available(
                                            building_index,
                                            crate::contracts::Resource::Herd(
                                                u32::try_from(index).map_err(|_| {
                                                    missing_data(
                                                        "recipe.estate".into(),
                                                        "herd index overflow",
                                                    )
                                                })?,
                                            ),
                                            physical,
                                        )
                                        .ok_or_else(|| {
                                            missing_data(
                                                "recipe.estate".into(),
                                                "invalid herd lock",
                                            )
                                        })?,
                                )
                                .ok_or_else(|| {
                                    missing_data("recipe.estate".into(), "invalid herd lock")
                                })?
                        } else {
                            0
                        };
                        while capacity > zero()
                            && building.herds[index] > locked
                            && business_surplus.as_ref().map_or_else(
                                || building.herds[index] > line,
                                |surplus| surplus[index] > 0,
                            )
                        {
                            if let Some(surplus) = business_surplus.as_deref_mut() {
                                surplus[index] -= 1;
                            } else {
                                let heads = building.herds[index];
                                if let Some(total) = building.recipe_state.fleece.get_mut(name) {
                                    *total -= crate::herd::fleece_share(*total, heads, 1)?;
                                }
                                building.herds[index] -= 1;
                                head_months[index] = head_months[index]
                                    .clone()
                                    .min(BigRational::from_integer(building.herds[index].into()));
                            }
                            slaughter[index] =
                                slaughter[index].checked_add(1).ok_or_else(|| {
                                    missing_data("recipe.mixed".into(), "slaughter overflow")
                                })?;
                            let mut in_hand = WorkInHand {
                                species: name.clone(),
                                work_milli: recipe.work_milli,
                                outputs_milli: recipe.outputs_milli.clone(),
                                ..WorkInHand::default()
                            };
                            let prior = output_attribution.as_ref().map(|_| made.clone());
                            let spent = spend_carcass_exact(&mut in_hand, &mut capacity, made)?;
                            if let (Some(attribution), Some(prior)) =
                                (output_attribution.as_mut(), prior)
                            {
                                attribution.assign(method_index, &spent, &prior, made)?;
                            }
                            if let Some(trace) = trace.as_deref_mut() {
                                let animal = rules
                                    .goods
                                    .iter()
                                    .position(|good| good.id == *name)
                                    .ok_or_else(|| {
                                    missing_data("recipe.forecast".into(), "unknown animal")
                                })?;
                                let fraction = &spent / work;
                                let price = BigRational::from_integer(prices[animal].into());
                                let last = trace.consume(
                                    method_index,
                                    &spent,
                                    &(value * &fraction),
                                    &(&price * &fraction),
                                )?;
                                if (in_hand.work_milli > 0 || in_hand.work_fraction.is_some())
                                    && let Some(last) = last
                                {
                                    trace.values[last] -=
                                        price * (BigRational::from_integer(1.into()) - fraction);
                                }
                            }
                            if in_hand.work_milli > 0 || in_hand.work_fraction.is_some() {
                                building
                                    .recipe_state
                                    .work_in_hand
                                    .insert(method.id.clone(), in_hand);
                                break;
                            }
                        }
                        if building.recipe_state.work_in_hand.contains_key(&method.id) {
                            capacity = zero();
                        }
                    }
                    RecipeInput::Shear(name) if !pantry_only => {
                        let index = species.expect("shear species was resolved");
                        let heads = building.herds[index];
                        let fleece = building.recipe_state.fleece.get(name).copied().unwrap_or(0);
                        if heads == 0 || fleece == 0 {
                            continue;
                        }
                        let full_work = BigRational::from_integer(BigInt::from(heads)) * work;
                        let drained = (&capacity / &full_work * BigInt::from(fleece)).to_integer();
                        let drained = u64::try_from(drained).unwrap_or(u64::MAX).min(fleece);
                        building
                            .recipe_state
                            .fleece
                            .insert(name.clone(), fleece - drained);
                        let amount = BigRational::new(drained.into(), 12_000.into());
                        let prior = output_attribution.as_ref().map(|_| made.clone());
                        credit_recipe_amount(made, recipe, &amount, 1000);
                        let spent = BigRational::new(drained.into(), fleece.into()) * full_work;
                        if let (Some(attribution), Some(prior)) =
                            (output_attribution.as_mut(), prior)
                        {
                            attribution.assign(method_index, &spent, &prior, made)?;
                        }
                        if let Some(trace) = trace.as_deref_mut() {
                            let value =
                                priced_outputs(rules, prices, &recipe.outputs_milli)? * &amount;
                            trace.consume(method_index, &spent, &value, &zero())?;
                        }
                        capacity -= spent;
                    }
                    _ => {}
                }
            }
        }
    }
    if let (Some(nominal), Some(output_attribution)) = (nominal.as_deref_mut(), output_attribution)
    {
        if nominal.len() != output_attribution.outputs.len() {
            return Err(missing_data(
                "recipe.output".into(),
                "level dimensions differ",
            ));
        }
        for (target, outputs) in nominal.iter_mut().zip(output_attribution.outputs) {
            for (id, amount) in outputs {
                *target.entry(id).or_insert_with(zero) += amount;
            }
        }
    }
    let mut made = BTreeMap::new();
    for outputs in made_by_method {
        for (id, amount) in outputs {
            *made.entry(id).or_insert_with(zero) += amount;
        }
    }
    for (id, milli) in made.into_iter().filter(|_| nominal.is_none()) {
        let total = milli + fraction_value(building.recipe_state.output_fractions.get(&id))?;
        let (whole, fraction) = split_fraction(&total)?;
        if let Some(fraction) = fraction {
            building
                .recipe_state
                .output_fractions
                .insert(id.clone(), fraction);
        } else {
            building.recipe_state.output_fractions.remove(&id);
        }
        credit_output(rules, building, output, &id, whole)?;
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
    for species in &rules.herd_species {
        if species.shearing_months.last() == Some(&month) {
            building.recipe_state.fleece.remove(&species.animal);
        }
    }
    Ok(())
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
        .map(|amount| BigRational::from_integer((*amount).into()))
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
    staffed: &[BigRational],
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
            .fold(BigRational::from_integer(0.into()), |sum, (_, days)| {
                sum + days
            })
            * BigRational::new(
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
            let mut value = BigInt::from(0);
            for (good, amount) in &recipe.outputs_milli {
                let index = rules
                    .goods
                    .iter()
                    .position(|item| item.id == *good)
                    .ok_or_else(|| missing_data("recipe.butcher".into(), "unknown output"))?;
                value += BigInt::from(*amount) * BigInt::from(prices[index]);
            }
            if value <= BigInt::from(prices[animal_good]) * 1000 {
                continue;
            }
            eligible.push((species_index, recipe, value));
        }
        eligible.sort_by(|(_, a, value_a), (_, b, value_b)| {
            (value_b * BigInt::from(a.work_milli)).cmp(&(value_a * BigInt::from(b.work_milli)))
        });
        for (species_index, recipe, _) in eligible {
            let limit = herd_standard_level(rules, soft_limits[species_index].unwrap_or(0));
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
                    outputs_milli: recipe.outputs_milli.clone(),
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
        .map(|amount| BigRational::from_integer((*amount).into()))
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
    staffed: &[BigRational],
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
            .fold(BigRational::from_integer(0.into()), |sum, (_, days)| {
                sum + days
            })
            * BigRational::new(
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
            let rate = BigRational::new(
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
            let drain = (&capacity * BigRational::new(BigInt::from(fleece), full_work.clone()))
                .to_integer();
            let drain = u64::try_from(drain).unwrap_or(u64::MAX).min(fleece);
            capacity -= BigRational::new(BigInt::from(drain) * full_work, BigInt::from(fleece));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn q(n: i64, d: i64) -> BigRational {
        BigRational::new(n.into(), d.into())
    }

    #[test]
    fn different_pooled_recipes_fill_the_first_level_before_the_second() {
        let mut allocation = OutputAttribution::new(1, 2);
        allocation.remaining[0] = vec![(0, q(1, 1)), (1, q(1, 1))];
        let empty = BTreeMap::new();
        let first = BTreeMap::from([("cow_cheese".into(), q(1000, 1))]);
        allocation.assign(0, &q(1, 2), &empty, &first).unwrap();
        let both = BTreeMap::from([
            ("cow_cheese".into(), q(1000, 1)),
            ("sheep_cheese".into(), q(3000, 1)),
        ]);
        allocation.assign(0, &q(3, 2), &first, &both).unwrap();
        assert_eq!(allocation.outputs[0]["cow_cheese"], q(1, 1));
        assert_eq!(allocation.outputs[0]["sheep_cheese"], q(1, 1));
        assert_eq!(allocation.outputs[1]["sheep_cheese"], q(2, 1));
    }

    #[test]
    fn class_draw_uses_quality_and_then_the_next_member() {
        let rules = Rules::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        let index = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
        let cow = index("cow_milk");
        let sheep = index("sheep_milk");
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let mut stock = vec![q(0, 1); rules.goods.len()];
        stock[cow] = q(2, 1);
        stock[sheep] = q(1, 1);
        let quality = BTreeMap::from([("sheep_milk".to_owned(), 1700)]);
        let drawn = draw_class(&rules, &prices, &mut stock, "milk", &quality, &q(5, 2)).unwrap();
        assert_eq!(drawn[sheep], q(1, 1));
        assert_eq!(drawn[cow], q(4, 5));
        assert_eq!(stock[cow], q(6, 5));
        assert_eq!(stock[sheep], q(0, 1));
    }

    #[test]
    fn pooled_butter_settlement_opens_salt_once_and_keeps_the_remainder() {
        let mut rules = crate::fixtures::shipped();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let method = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap()
            .methods
            .iter()
            .find(|method| method.id == "butter_making")
            .unwrap()
            .clone();
        let building = &mut state.places[0].buildings[0];
        let cow = rules
            .goods
            .iter()
            .position(|good| good.id == "cow_milk")
            .unwrap();
        let salt = rules
            .goods
            .iter()
            .position(|good| good.id == "sea_salt")
            .unwrap();
        building.stock[cow] = 300;
        building.stock[salt] = 8;
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let mut made = BTreeMap::new();
        let mut opened = vec![0; rules.goods.len()];
        let mut capacity = q(30, 1);
        settle_batch_method(
            &rules,
            &method,
            0,
            building,
            6,
            &prices,
            &mut capacity,
            &mut made,
            &mut opened,
            None,
            None,
        )
        .unwrap();
        assert_eq!((opened[cow], opened[salt]), (300, 8));
        assert_eq!(building.recipe_state.pantry_milli["sea_salt"], 500);
        assert_eq!(made["butter"], q(120_000, 1));
        assert_eq!(made["buttermilk"], q(240_000, 1));
        assert_eq!(capacity, q(102, 5));
    }

    #[test]
    fn a_butter_level_can_store_its_year_of_salt_and_draw_it_in_winter() {
        let mut rules = crate::fixtures::shipped();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let definition = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let method_index = definition
            .methods
            .iter()
            .position(|method| method.id == "butter_making")
            .unwrap();
        let method = &definition.methods[method_index];
        let cow = rules
            .goods
            .iter()
            .position(|good| good.id == "cow_milk")
            .unwrap();
        let salt = rules
            .goods
            .iter()
            .position(|good| good.id == "sea_salt")
            .unwrap();
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let building = &mut state.places[0].buildings[0];
        building.level_records[0].method = u32::try_from(method_index).unwrap();
        let targets =
            crate::supply::annual_targets(&rules, definition, building, 769, &prices).unwrap();
        let target = targets.iter().find(|purpose| matches!(&purpose.input, crate::supply::Input::Class { id, .. } if id == "salt")).unwrap();
        assert_eq!(target.target, q(365, 1) * q(25, 32));
        let year_stock = u64::try_from(target.target.ceil().to_integer()).unwrap();
        assert_eq!(year_stock, 286);
        let cap = crate::building_good_cap(&rules, building, salt).unwrap();
        assert!(cap >= year_stock);
        building.stock.fill(0);
        assert_eq!(
            crate::room_by_cap_and_volume(
                &rules,
                &building.stock,
                salt,
                cap,
                crate::store_capacity_ml(&rules, building).unwrap(),
                None,
                60
            )
            .unwrap(),
            60
        );
        building.stock[salt] = 60;
        for month in [11, 12] {
            building.stock[cow] = 300;
            let mut made = BTreeMap::new();
            let mut opened = vec![0; rules.goods.len()];
            let mut capacity = q(30, 1);
            settle_batch_method(
                &rules,
                method,
                0,
                building,
                month,
                &prices,
                &mut capacity,
                &mut made,
                &mut opened,
                None,
                None,
            )
            .unwrap();
            assert_eq!(made["butter"], q(120_000, 1));
        }
        assert_eq!(
            building.stock[salt] * 1000
                + building
                    .recipe_state
                    .pantry_milli
                    .get("sea_salt")
                    .copied()
                    .unwrap_or(0),
            45_000
        );
    }

    #[test]
    fn salt_boiling_runs_only_during_the_authored_season() {
        let mut rules = Rules::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let method = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap()
            .methods
            .iter()
            .find(|method| method.id == "salt_boiling")
            .unwrap()
            .clone();
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        let prices = rules
            .goods
            .iter()
            .map(|good| good.base_price)
            .collect::<Vec<_>>();
        let building = &mut state.places[0].buildings[0];
        building.stock.fill(0);
        building.stock[wood] = 1;
        let mut made = BTreeMap::new();
        let mut opened = vec![0; rules.goods.len()];
        let mut capacity = q(100, 1);
        settle_batch_method(
            &rules,
            &method,
            0,
            building,
            1,
            &prices,
            &mut capacity,
            &mut made,
            &mut opened,
            None,
            None,
        )
        .unwrap();
        assert!(made.is_empty());
        assert_eq!(opened[wood], 0);
        settle_batch_method(
            &rules,
            &method,
            0,
            building,
            6,
            &prices,
            &mut capacity,
            &mut made,
            &mut opened,
            None,
            None,
        )
        .unwrap();
        assert_eq!(made["sea_salt"], q(2_000_000, 127));
        assert_eq!(opened[wood], 1);
    }

    #[test]
    fn saved_fraction_requires_a_reduced_proper_value() {
        let (whole, fraction) = split_fraction(&q(10, 3)).unwrap();
        assert_eq!(whole, 3);
        assert_eq!(fraction_value(fraction.as_ref()).unwrap(), q(1, 3));
        for (numerator, denominator) in [
            (vec![], vec![1]),
            (vec![1], vec![]),
            (vec![2], vec![2]),
            (vec![2], vec![4]),
            (vec![1, 0], vec![2]),
        ] {
            assert!(
                fraction_value(Some(&RecipeFraction {
                    numerator,
                    denominator
                }))
                .is_err()
            );
        }
    }

    #[test]
    fn ranks_by_value_per_day_and_passes_unused_work_to_the_next() {
        let recipes = [
            Candidate {
                input: None,
                limit: q(25, 1),
                work_per_unit: q(12, 5),
                output_value: q(936, 1),
            },
            Candidate {
                input: None,
                limit: q(20, 1),
                work_per_unit: q(3, 4),
                output_value: q(360, 1),
            },
        ];
        let used = allocate(q(60, 1), &recipes, &mut []).unwrap();
        assert_eq!(used, vec![q(75, 4), q(20, 1)]);
        let mut reversed = recipes;
        reversed[0].output_value = q(1200, 1);
        let used = allocate(q(60, 1), &reversed, &mut []).unwrap();
        assert_eq!(used, vec![q(25, 1), q(0, 1)]);
    }

    #[test]
    fn shared_input_is_spent_once_and_ties_keep_data_order() {
        let recipe = Candidate {
            input: Some(0),
            limit: q(1, 1),
            work_per_unit: q(1, 1),
            output_value: q(10, 1),
        };
        let mut inputs = vec![q(1, 1)];
        let used = allocate(q(2, 1), &[recipe.clone(), recipe], &mut inputs).unwrap();
        assert_eq!(used, vec![q(1, 1), q(0, 1)]);
        assert_eq!(inputs, vec![q(0, 1)]);
    }

    #[test]
    fn newly_opened_input_is_debited_across_records_and_sunk_work_is_free() {
        let batch = ValuedWork {
            total_work: q(2, 1),
            worked: q(2, 1),
            output_value: q(150, 1),
            input_value: q(100, 1),
        };
        assert_eq!(
            attribute_level_values(&[q(1, 1), q(1, 1)], std::slice::from_ref(&batch)).unwrap(),
            vec![q(25, 1), q(25, 1)]
        );
        let partial = ValuedWork {
            worked: q(1, 1),
            ..batch
        };
        assert_eq!(
            attribute_level_values(&[q(1, 1), q(1, 1)], &[partial]).unwrap(),
            vec![q(-25, 1), q(0, 1)]
        );
        let sunk = ValuedWork {
            total_work: q(1, 1),
            worked: q(1, 1),
            output_value: q(75, 1),
            input_value: q(0, 1),
        };
        assert_eq!(
            attribute_level_values(&[q(1, 1)], &[sunk]).unwrap(),
            vec![q(75, 1)]
        );
        let one_head = ValuedWork {
            total_work: q(2, 1),
            worked: q(2, 1),
            output_value: q(115, 1),
            input_value: q(100, 1),
        };
        assert_eq!(
            attribute_level_values(&[q(60, 1), q(60, 1)], &[one_head]).unwrap(),
            vec![q(15, 1), q(0, 1)]
        );
    }
}
