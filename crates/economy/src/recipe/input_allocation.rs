//! Physical inputs, work allocation, and level value attribution.

use super::{
    BTreeMap, BigInt, DataError, ExactRatio, RecipeFraction, RecipeInput, Rules, Sign, missing_data,
};

pub(super) fn zero() -> ExactRatio {
    ExactRatio::ZERO
}

pub(crate) fn method_uses_input(method: &crate::Method, good: &crate::Good) -> bool {
    let uses = |input: &RecipeInput| match input {
        RecipeInput::Good(id) => id == &good.id,
        RecipeInput::Class(class) => good.category_supplied(class, 1) > 0,
        _ => false,
    };
    method.recipes.iter().any(|recipe| {
        uses(&recipe.input) || recipe.extra_inputs.iter().any(|input| uses(&input.input))
    }) || (method.has_worker_tools() && good.category_supplied("tools", 1) > 0)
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
    stock: &mut [ExactRatio],
    class: &str,
    quality: &BTreeMap<String, u64>,
    need: &ExactRatio,
) -> Result<Vec<ExactRatio>, DataError> {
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
        let effective = ExactRatio::new(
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

pub(crate) fn fraction_value(value: Option<&RecipeFraction>) -> Result<ExactRatio, DataError> {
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
    let fraction = ExactRatio::new(numerator.clone(), denominator.clone());
    if fraction.numer() != numerator || fraction.denom() != denominator {
        return Err(missing_data(
            "recipe.fraction".into(),
            "fraction is not reduced",
        ));
    }
    Ok(fraction)
}

pub(crate) fn split_fraction(
    value: &ExactRatio,
) -> Result<(u64, Option<RecipeFraction>), DataError> {
    if value < &zero() {
        return Err(missing_data("recipe.fraction".into(), "negative quantity"));
    }
    let whole = value.to_integer();
    let fraction = value - ExactRatio::from_integer(whole.clone());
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

/// One eligible recipe's limits and value for an allocation.
#[derive(Clone, Debug)]
pub struct Candidate {
    /// Input ledger index, or none for an input that is not consumed.
    pub input: Option<usize>,
    /// Maximum units of this recipe's input available this month.
    pub limit: ExactRatio,
    /// Work-days needed per unit of input.
    pub work_per_unit: ExactRatio,
    /// Opening-price value of the outputs per unit of input.
    pub output_value: ExactRatio,
}

/// Allocate a method's capacity, preserving recipe order for equal value per day.
///
/// Results are input quantities in original recipe order. Each consuming recipe
/// draws from the same ledger, which is updated only after all inputs are validated.
///
/// # Errors
/// Returns an error for negative quantities or values, zero work, or an unknown input.
pub fn allocate(
    capacity: ExactRatio,
    candidates: &[Candidate],
    inputs: &mut [ExactRatio],
) -> Result<Vec<ExactRatio>, DataError> {
    let zero = ExactRatio::ZERO;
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

pub(super) fn allocation_order(candidates: &[Candidate]) -> Vec<usize> {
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
    pub(crate) total_work: ExactRatio,
    pub(crate) worked: ExactRatio,
    pub(crate) output_value: ExactRatio,
    pub(crate) input_value: ExactRatio,
}

/// Attribute an allocation in record order, including the whole debit of each newly opened input.
#[cfg(test)]
pub(crate) fn attribute_level_values(
    capacities: &[ExactRatio],
    batches: &[ValuedWork],
) -> Result<Vec<ExactRatio>, DataError> {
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
