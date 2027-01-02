//! Pooled plan debits, work limits, container rounding, and level output attribution.

use super::{DataError, Fraction, Input, Ordering, Rules, missing_data};

/// One direct or class input and its exact normalized units per batch.
#[derive(Clone, Debug)]
pub struct Requirement {
    /// The physical good or functional class.
    pub input: Input,
    /// Exact normalized units per batch.
    pub per_batch: Fraction,
}

/// Exact work-limited pooled batch decision, before month-to-date rounding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Whole and fractional batches to process.
    pub batches: Fraction,
    /// Physical units selected for each input and good, in rules order.
    pub physical: Vec<Vec<Fraction>>,
}

impl Plan {
    /// Exact recipe output milliunits before allocation to levels and rounding.
    /// Physical byproducts use the actual selected members of their named class.
    #[must_use]
    pub fn output_milli(
        &self,
        inputs: &[Requirement],
        item: &crate::Recipe,
    ) -> Option<std::collections::BTreeMap<String, Fraction>> {
        if inputs.len() != self.physical.len() {
            return None;
        }
        let mut output = std::collections::BTreeMap::new();
        for (id, amount) in &item.outputs_milli {
            output.insert(
                id.clone(),
                self.batches.mul(&Fraction::integer(u128::from(*amount))),
            );
        }
        for byproduct in &item.physical_byproducts {
            if byproduct.quantity.denominator == 0 {
                return None;
            }
            let quantity = inputs.iter().zip(&self.physical)
                .filter(|(input, _)| matches!(&input.input, Input::Class { id, .. } if id == &byproduct.input_class))
                .flat_map(|(_, goods)| goods.iter())
                .fold(Fraction::integer(0), |sum, amount| sum.add(amount));
            let ratio = Fraction::ratio(
                u128::from(byproduct.quantity.numerator),
                u128::from(byproduct.quantity.denominator),
            );
            let value = quantity.mul(&ratio).mul(&Fraction::integer(1000));
            let old = output
                .remove(&byproduct.output_good)
                .unwrap_or_else(|| Fraction::integer(0));
            output.insert(byproduct.output_good.clone(), old.add(&value));
        }
        Some(output)
    }

    /// Commit pooled physical debits to the month-to-date basis atomically.
    #[must_use]
    pub fn post_debits(&self, state: &mut crate::RecipeState, method: u32) -> Option<Vec<u64>> {
        let count = self.physical.first()?.len();
        if self.physical.iter().any(|row| row.len() != count) {
            return None;
        }
        let mut next = crate::RecipeState::default();
        next.monthly_inputs.clone_from(&state.monthly_inputs);
        let mut debits = Vec::with_capacity(count);
        for good in 0..count {
            let exact = self
                .physical
                .iter()
                .fold(Fraction::integer(0), |sum, row| sum.add(&row[good]));
            debits.push(crate::daily_rounding::post_daily_fraction(
                &mut next,
                method,
                u32::try_from(good).ok()?,
                &exact.mul(&Fraction::integer(1000)),
            )?);
        }
        state.monthly_inputs = next.monthly_inputs;
        Some(debits)
    }

    /// Preview the pooled method's physical debits, in milliunits, against the
    /// saved month-to-date basis without committing any rounding state.
    #[must_use]
    pub fn preview_debits(&self, state: &crate::RecipeState, method: u32) -> Option<Vec<u64>> {
        let count = self.physical.first()?.len();
        if self.physical.iter().any(|row| row.len() != count) {
            return None;
        }
        (0..count)
            .map(|good| {
                let exact = self
                    .physical
                    .iter()
                    .fold(Fraction::integer(0), |sum, row| sum.add(&row[good]));
                crate::daily_rounding::preview_daily_fraction(
                    state,
                    method,
                    u32::try_from(good).ok()?,
                    &exact.mul(&Fraction::integer(1000)),
                )
            })
            .collect()
    }
}

/// How fast each level cuts carcasses, by its number. A level that is not named cuts at full speed (CK-783).
pub(crate) type CuttingSpeeds = std::collections::BTreeMap<u32, Fraction>;

/// The cutting that the levels can do in the work that they have left.
pub(crate) fn cutting_capacity(levels: &[(u32, Fraction)], speeds: &CuttingSpeeds) -> Fraction {
    levels
        .iter()
        .fold(Fraction::integer(0), |sum, (level, work)| {
            sum.add(
                &speeds
                    .get(level)
                    .map_or_else(|| work.clone(), |speed| work.mul(speed)),
            )
        })
}

/// Assign what a `cut` made to the levels in work order, each level cutting at its own speed and spending its work on it. Too
/// little work leaves the levels unchanged.
pub(crate) fn attribute_cut(
    levels: &mut [(u32, Fraction)],
    speeds: &CuttingSpeeds,
    cut: &Fraction,
    output: &std::collections::BTreeMap<String, Fraction>,
) -> Option<std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>> {
    // The same work in days of an unslowed worker, and back.
    let mut able = levels.to_vec();
    for (level, work) in &mut able {
        if let Some(speed) = speeds.get(level) {
            *work = work.mul(speed);
        }
    }
    let assigned = attribute_outputs(&mut able, cut, output)?;
    for (level, work) in &mut able {
        if let Some(speed) = speeds.get(level) {
            *work = work.div(speed);
        }
    }
    levels.clone_from_slice(&able);
    Some(assigned)
}

/// Assign one recipe's exact output to levels in work order, retaining each
/// level's unused work for later recipes. Invalid capacity leaves it unchanged.
#[must_use]
pub fn attribute_outputs(
    levels: &mut [(u32, Fraction)],
    work: &Fraction,
    output: &std::collections::BTreeMap<String, Fraction>,
) -> Option<std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>> {
    let zero = Fraction::integer(0);
    if *work == zero {
        return Some(std::collections::BTreeMap::new());
    }
    let mut next = levels.to_vec();
    let mut left = work.clone();
    let mut assigned = std::collections::BTreeMap::new();
    for (level, available) in &mut next {
        let part = left.min(available);
        if part == zero {
            continue;
        }
        let share = part.div(work);
        let rows: std::collections::BTreeMap<String, Fraction> = output
            .iter()
            .map(|(good, amount)| (good.clone(), amount.mul(&share)))
            .collect();
        if assigned.insert(*level, rows).is_some() {
            return None;
        }
        *available = available.sub(&part)?;
        left = left.sub(&part)?;
        if left == zero {
            break;
        }
    }
    if left != zero {
        return None;
    }
    levels.clone_from_slice(&next);
    Some(assigned)
}

/// Apply each level's already-fixed lowest upkeep factor and post its exact
/// output to the saved monthly rounding basis. Returns total milliunits by good.
/// All rounding changes are atomic if any good, factor or amount is invalid.
#[must_use]
pub fn round_level_outputs(
    rules: &Rules,
    state: &mut crate::RecipeState,
    outputs: &std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
    factors_pm: &std::collections::BTreeMap<u32, u16>,
    condition: u32,
) -> Option<Vec<u64>> {
    if condition > 120_000 {
        return None;
    }
    let mut next = crate::RecipeState::default();
    next.monthly_outputs.clone_from(&state.monthly_outputs);
    let mut totals = vec![0_u64; rules.goods.len()];
    for (level, goods) in outputs {
        let factor = *factors_pm.get(level)?;
        if factor > 1000 {
            return None;
        }
        for (id, amount) in goods {
            let good = rules.goods.iter().position(|good| good.id == *id)?;
            let adjusted = amount
                .mul(&Fraction::ratio(u128::from(factor), 1000))
                .mul(&Fraction::ratio(u128::from(condition.min(60_000)), 60_000));
            let posted = crate::daily_rounding::post_daily_output_fraction(
                &mut next,
                *level,
                u32::try_from(good).ok()?,
                &adjusted,
            )?;
            totals[good] = totals[good].checked_add(posted)?;
        }
    }
    state.monthly_outputs = next.monthly_outputs;
    Some(totals)
}

/// Apply exact level factors before condition and monthly output rounding.
/// Invalid factors or goods leave the saved output basis untouched.
#[must_use]
pub fn round_level_outputs_exact(
    rules: &Rules,
    state: &mut crate::RecipeState,
    outputs: &std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
    factors: &std::collections::BTreeMap<u32, Fraction>,
    condition: u32,
) -> Option<Vec<u64>> {
    if condition > 120_000 {
        return None;
    }
    let mut next = crate::RecipeState::default();
    next.monthly_outputs.clone_from(&state.monthly_outputs);
    let mut totals = vec![0_u64; rules.goods.len()];
    for (level, goods) in outputs {
        let factor = factors.get(level)?;
        if factor.cmp(&Fraction::integer(1)) == Ordering::Greater {
            return None;
        }
        for (id, amount) in goods {
            let good = rules.goods.iter().position(|good| good.id == *id)?;
            let adjusted = amount
                .mul(factor)
                .mul(&Fraction::ratio(u128::from(condition.min(60_000)), 60_000));
            let posted = crate::daily_rounding::post_daily_output_fraction(
                &mut next,
                *level,
                u32::try_from(good).ok()?,
                &adjusted,
            )?;
            totals[good] = totals[good].checked_add(posted)?;
        }
    }
    state.monthly_outputs = next.monthly_outputs;
    Some(totals)
}

/// Add full-condition recipe output at opening prices to this month's repair-value ring.
pub(crate) fn record_full_condition_value(
    rules: &Rules,
    prices: &[u64],
    building: &mut crate::BuildingState,
    outputs: &std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
    factors_pm: &std::collections::BTreeMap<u32, u16>,
) -> Option<()> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::{BigInt, Sign};
    if prices.len() != rules.goods.len() {
        return None;
    }
    let mut value = ExactRatio::ZERO;
    for (level, goods) in outputs {
        let factor = *factors_pm.get(level)?;
        if factor > 1000 {
            return None;
        }
        for (id, amount) in goods {
            let good = rules.goods.iter().position(|good| good.id == *id)?;
            let numerator = BigInt::from_bytes_le(Sign::Plus, &amount.numerator.to_le_bytes());
            let denominator = BigInt::from_bytes_le(Sign::Plus, &amount.denominator.to_le_bytes());
            if denominator == BigInt::from(0) {
                return None;
            }
            value += ExactRatio::new(numerator * factor * prices[good], denominator * 1_000_000);
        }
    }
    building.condition.production_value.accrue(&value).ok()
}

/// Accrue full-condition output value using exact daily level factors.
pub fn record_full_condition_value_exact(
    rules: &Rules,
    prices: &[u64],
    building: &mut crate::BuildingState,
    outputs: &std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
    factors: &std::collections::BTreeMap<u32, Fraction>,
) -> Option<()> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::{BigInt, Sign};
    if prices.len() != rules.goods.len() {
        return None;
    }
    let mut value = ExactRatio::ZERO;
    for (level, goods) in outputs {
        let factor = factors.get(level)?;
        if factor.cmp(&Fraction::integer(1)) == Ordering::Greater {
            return None;
        }
        for (id, amount) in goods {
            let good = rules.goods.iter().position(|good| good.id == *id)?;
            let adjusted = amount.mul(factor);
            let numerator = BigInt::from_bytes_le(Sign::Plus, &adjusted.numerator.to_le_bytes());
            let denominator =
                BigInt::from_bytes_le(Sign::Plus, &adjusted.denominator.to_le_bytes());
            if denominator == BigInt::from(0) {
                return None;
            }
            value += ExactRatio::new(numerator * prices[good], denominator * 1000);
        }
    }
    building.condition.production_value.accrue(&value).ok()
}

/// Post the per-level and per-output container needs from nominal output.
/// Returns milliunits by level for allocation from the remaining stock. All
/// rounding changes are atomic if a level, good or coefficient is invalid.
#[must_use]
pub fn round_container_needs(
    rules: &Rules,
    definition: &crate::BuildingType,
    levels: &[crate::LevelRecord],
    state: &mut crate::RecipeState,
    outputs: &std::collections::BTreeMap<u32, std::collections::BTreeMap<String, Fraction>>,
) -> Option<std::collections::BTreeMap<u32, u64>> {
    let mut next = crate::RecipeState::default();
    next.monthly_containers
        .clone_from(&state.monthly_containers);
    let mut totals = std::collections::BTreeMap::new();
    for (level, goods) in outputs {
        let record = levels.iter().find(|record| record.number == *level)?;
        let method = definition
            .methods
            .get(usize::try_from(record.method).ok()?)?;
        let mut total = 0_u64;
        for (id, amount) in goods {
            let Some(coefficient) = method.containers_per_output.get(id) else {
                continue;
            };
            if coefficient.denominator == 0 {
                return None;
            }
            let good = rules.goods.iter().position(|good| good.id == *id)?;
            let ratio = Fraction::ratio(
                u128::from(coefficient.numerator),
                u128::from(coefficient.denominator),
            );
            let needed = amount.mul(&ratio);
            let posted = crate::daily_rounding::post_daily_container_fraction(
                &mut next,
                *level,
                u32::try_from(good).ok()?,
                &needed,
            )?;
            total = total.checked_add(posted)?;
        }
        if total != 0 {
            totals.insert(*level, total);
        }
    }
    state.monthly_containers = next.monthly_containers;
    Some(totals)
}

/// Order a method's recipes by output value per work-day, keeping data order
/// for ties, exactly as the existing pooled recipe allocator does.
///
/// # Errors
/// Returns an error for mismatched prices, unknown outputs or zero work.
pub fn recipe_order(
    rules: &Rules,
    prices: &[u64],
    method: &crate::Method,
) -> Result<Vec<usize>, DataError> {
    let fail = || missing_data("production.recipe".into(), "invalid recipe value");
    if prices.len() != rules.goods.len() {
        return Err(fail());
    }
    let mut values = Vec::with_capacity(method.recipes.len());
    for item in &method.recipes {
        if item.work_milli == 0 {
            return Err(fail());
        }
        let mut value = crate::bigint::Big::default();
        for (id, quantity) in &item.outputs_milli {
            let good = rules
                .goods
                .iter()
                .position(|good| good.id == *id)
                .ok_or_else(fail)?;
            value = value.add(&crate::bigint::Big::new(
                u128::from(*quantity) * u128::from(prices[good]),
            ));
        }
        values.push(value);
    }
    let mut order = (0..method.recipes.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| {
        values[b]
            .mul(&crate::bigint::Big::new(u128::from(
                method.recipes[a].work_milli,
            )))
            .cmp(&values[a].mul(&crate::bigint::Big::new(u128::from(
                method.recipes[b].work_milli,
            ))))
    });
    Ok(order)
}

/// Attribute today's effective producer work to each working level, in level
/// order, including the day's manager factor. Other jobs do not make recipes.
///
/// # Errors
/// Returns an error for inconsistent pools, staffing or level definitions.
pub fn level_work(
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    pools: &[crate::JobPool],
    staffed_micro: &[u64],
    manager_pm: u64,
) -> Result<Vec<Vec<(u32, Fraction)>>, DataError> {
    let fail = || missing_data("production.recipe".into(), "invalid recipe attendance");
    if pools.len() != staffed_micro.len() || manager_pm > 1000 {
        return Err(fail());
    }
    let mut result = vec![Vec::new(); definition.methods.len()];
    for record in &building.level_records {
        let method_index = usize::try_from(record.method).map_err(|_| fail())?;
        let method = definition.methods.get(method_index).ok_or_else(fail)?;
        let Some(producer) = &method.producer else {
            continue;
        };
        if record.paused {
            continue;
        }
        let job = method
            .jobs
            .iter()
            .find(|job| &job.id == producer)
            .ok_or_else(fail)?;
        let pool = pools
            .iter()
            .position(|pool| &pool.job.id == producer)
            .ok_or_else(fail)?;
        // The days are the nominal pool or, for a heavy job, its production days (CK-459 §2.4), which the
        // caller has already held to the job's ceiling.
        if pools[pool].places == 0 {
            return Err(fail());
        }
        let work = Fraction::ratio(
            u128::from(staffed_micro[pool]) * u128::from(job.places),
            u128::from(pools[pool].places) * 1_000_000,
        )
        .mul(&Fraction::ratio(u128::from(manager_pm), 1000));
        result[method_index].push((record.number, work));
    }
    Ok(result)
}

/// Attribute exact remaining producer days after repair to each recipe level.
///
/// # Errors
/// Returns an error for inconsistent pools, staffing or level definitions.
pub fn level_work_exact(
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    pools: &[crate::JobPool],
    staffed: &[Fraction],
    manager_pm: u64,
    ceiling_pm: u64,
) -> Result<Vec<Vec<(u32, Fraction)>>, DataError> {
    let fail = || {
        missing_data(
            "production.recipe".into(),
            "invalid exact recipe attendance",
        )
    };
    if pools.len() != staffed.len() || manager_pm > 1000 || ceiling_pm < 1000 {
        return Err(fail());
    }
    let mut result = vec![Vec::new(); definition.methods.len()];
    for record in &building.level_records {
        let method_index = usize::try_from(record.method).map_err(|_| fail())?;
        let method = definition.methods.get(method_index).ok_or_else(fail)?;
        let Some(producer) = &method.producer else {
            continue;
        };
        if record.paused {
            continue;
        }
        let job = method
            .jobs
            .iter()
            .find(|job| &job.id == producer)
            .ok_or_else(fail)?;
        let pool = pools
            .iter()
            .position(|pool| &pool.job.id == producer)
            .ok_or_else(fail)?;
        // A strength-scaled crew's production days may exceed the nominal places up to the body ceiling (CK-459 §2.4); the
        // attendance that repair, wages, upkeep and the manager read keeps the nominal cap.
        if pools[pool].places == 0
            || staffed[pool].cmp(&Fraction::ratio(
                u128::from(pools[pool].places) * u128::from(ceiling_pm),
                1000,
            )) == Ordering::Greater
        {
            return Err(fail());
        }
        let work = staffed[pool]
            .mul(&Fraction::ratio(
                u128::from(job.places),
                u128::from(pools[pool].places),
            ))
            .mul(&Fraction::ratio(u128::from(manager_pm), 1000));
        result[method_index].push((record.number, work));
    }
    Ok(result)
}

pub(crate) fn saved_quantity(
    whole: u64,
    fraction: Option<&crate::RecipeFraction>,
) -> Option<Fraction> {
    let whole = Fraction::integer(u128::from(whole));
    let Some(fraction) = fraction else {
        return Some(whole);
    };
    if fraction.numerator.last() == Some(&0) || fraction.denominator.last() == Some(&0) {
        return None;
    }
    let numerator = crate::bigint::Big::from_le_bytes(&fraction.numerator);
    let denominator = crate::bigint::Big::from_le_bytes(&fraction.denominator);
    if numerator == crate::bigint::Big::default() || numerator.cmp(&denominator) != Ordering::Less {
        return None;
    }
    let reduced = Fraction::new(numerator.clone(), denominator.clone());
    if reduced.numerator != numerator || reduced.denominator != denominator {
        return None;
    }
    Some(whole.add(&reduced))
}

pub(crate) fn split_saved(value: &Fraction) -> Option<(u64, Option<crate::RecipeFraction>)> {
    if value.denominator == crate::bigint::Big::default() {
        return None;
    }
    let (whole, remainder) = value.numerator.divmod(&value.denominator);
    let whole = u64::try_from(whole.to_u128()?).ok()?;
    if remainder == crate::bigint::Big::default() {
        return Some((whole, None));
    }
    let mut numerator = remainder.to_le_bytes();
    let mut denominator = value.denominator.to_le_bytes();
    while numerator.last() == Some(&0) {
        numerator.pop();
    }
    while denominator.last() == Some(&0) {
        denominator.pop();
    }
    Some((
        whole,
        Some(crate::RecipeFraction {
            numerator,
            denominator,
        }),
    ))
}
