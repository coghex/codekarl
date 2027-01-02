//! Whole-number equivalent of the source-building receipt cap for daily output.

use num_bigint::BigUint;

use crate::{BuildingState, DataError, RecipeInput, Rules, missing_data};

fn ceil_product(numerator: &[u128], denominator: &[u128]) -> Option<u64> {
    if denominator.contains(&0) {
        return None;
    }
    let small_num = numerator.iter().try_fold(1_u128, |a, &b| a.checked_mul(b));
    let small_den = denominator
        .iter()
        .try_fold(1_u128, |a, &b| a.checked_mul(b));
    if let (Some(n), Some(d)) = (small_num, small_den) {
        return u64::try_from(n / d + u128::from(n % d != 0)).ok();
    }
    let n = numerator.iter().fold(BigUint::from(1_u8), |a, &b| a * b);
    let d = denominator.iter().fold(BigUint::from(1_u8), |a, &b| a * b);
    let quotient = &n / &d;
    let remainder = n % &d;
    u64::try_from(quotient + u8::from(remainder != BigUint::from(0_u8))).ok()
}

struct Sum {
    numerator: u128,
    denominator: u128,
    wide: Option<(BigUint, BigUint)>,
}

impl Default for Sum {
    fn default() -> Self {
        Self {
            numerator: 0,
            denominator: 1,
            wide: None,
        }
    }
}

fn gcd(mut left: u128, mut right: u128) -> u128 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

impl Sum {
    fn add(&mut self, numerator: &[u128], denominator: &[u128]) -> Option<()> {
        if denominator.contains(&0) {
            return None;
        }
        let small_n = numerator.iter().try_fold(1_u128, |a, &b| a.checked_mul(b));
        let small_d = denominator
            .iter()
            .try_fold(1_u128, |a, &b| a.checked_mul(b));
        if let (None, Some(n), Some(d)) = (&self.wide, small_n, small_d) {
            let common = gcd(self.denominator, d);
            let left = d / common;
            let right = self.denominator / common;
            if let Some((sum, den)) = self
                .numerator
                .checked_mul(left)
                .and_then(|a| n.checked_mul(right).and_then(|b| a.checked_add(b)))
                .zip(self.denominator.checked_mul(left))
            {
                let reduced = gcd(sum, den);
                self.numerator = sum / reduced;
                self.denominator = den / reduced;
                return Some(());
            }
        }
        let n = numerator.iter().fold(BigUint::from(1_u8), |a, &b| a * b);
        if n == BigUint::from(0_u8) {
            return Some(());
        }
        let d = denominator.iter().fold(BigUint::from(1_u8), |a, &b| a * b);
        let (old_num, old_den) = self.wide.take().unwrap_or_else(|| {
            (
                BigUint::from(self.numerator),
                BigUint::from(self.denominator),
            )
        });
        let mut sum = old_num * &d + n * &old_den;
        let mut den = old_den * d;
        let (mut left, mut right) = (sum.clone(), den.clone());
        while right != BigUint::from(0_u8) {
            let remainder = &left % &right;
            left = right;
            right = remainder;
        }
        sum /= &left;
        den /= left;
        self.wide = Some((sum, den));
        Some(())
    }

    fn class_units(&self, supply: u128) -> Option<u64> {
        if supply == 0 {
            return Some(0);
        }
        let Some((numerator, denominator)) = &self.wide else {
            return ceil_product(&[self.numerator, 1000], &[self.denominator, supply]);
        };
        let n = numerator * 1000_u16;
        let d = denominator * supply;
        let quotient = &n / &d;
        let remainder = n % &d;
        u64::try_from(quotient + u8::from(remainder != BigUint::from(0_u8))).ok()
    }
}

fn input_cap(
    input: &RecipeInput,
    quantity: u64,
    quantity_denominator: u64,
    good: &crate::Good,
    quality: &std::collections::BTreeMap<String, u64>,
    batch: &[u128],
    work: u64,
) -> Result<Option<u64>, ()> {
    if quantity == 0 || quantity_denominator == 0 || work == 0 {
        return Err(());
    }
    let mut numerator = batch.to_vec();
    numerator.push(u128::from(quantity));
    let mut denominator = vec![u128::from(work), u128::from(quantity_denominator)];
    match input {
        RecipeInput::Good(id) if id == &good.id => {}
        RecipeInput::Good(_) => return Ok(None),
        RecipeInput::Class(class) => {
            let supply = good.category_supplied(class, 1);
            if supply == 0 {
                return Ok(None);
            }
            let quality = quality.get(&good.id).copied().unwrap_or(1000);
            if quality == 0 {
                return Err(());
            }
            numerator.push(1000);
            denominator.push(supply);
            denominator.push(u128::from(quality));
        }
        _ => return Err(()),
    }
    Ok(Some(ceil_product(&numerator, &denominator).ok_or(())?))
}

/// Calculate the same receipt cap as the accepted annual-target model, using whole numbers only.
///
/// # Errors
/// Returns an error for malformed method, calendar or recipe data, or arithmetic overflow.
#[expect(
    clippy::too_many_lines,
    reason = "The cap combines recipe, tools and container targets using the accepted annual basis."
)]
pub fn good_cap(
    rules: &Rules,
    building: &BuildingState,
    good_index: usize,
) -> Result<u64, DataError> {
    let fail = || {
        missing_data(
            "production.capacity".into(),
            "invalid daily receipt capacity",
        )
    };
    let good = rules.goods.get(good_index).ok_or_else(fail)?;
    // Perishable recipe targets are limited by their keep days (CK-518 §5.1).
    // The annual-only fast path below cannot express that limit.
    if matches!(crate::spoilage::keep_days(good.spoil_ppm), Some(Some(days)) if days < 366) {
        return crate::building_good_cap(rules, building, good_index);
    }
    // CK-499's maintenance and repair allowance shares the ordinary receipt
    // cap. The optimized recipe-only calculation below cannot represent it.
    if [
        "wood",
        "stone",
        "timber",
        "straw",
        "clay",
        "cut_stone",
        "lime",
        "tools",
    ]
    .iter()
    .any(|class| crate::building_condition::building_class_supply(rules, good, class) != 0)
    {
        return crate::building_good_cap(rules, building, good_index);
    }
    // These branches in the accepted cap do not use annual recipe targets.
    if matches!(building.kind.as_str(), "barn" | "granary")
        || !matches!(
            building.kind.as_str(),
            "farm" | "monastery" | "nunnery" | "demesne"
        )
    {
        return crate::building_good_cap(rules, building, good_index);
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    let days = if building.kind == "farm" {
        60_u128
    } else {
        730
    };
    let base = u128::from(good.pop_limit_milli)
        .checked_mul(crate::standing_places(rules, building)?)
        .and_then(|n| n.checked_mul(days))
        .ok_or_else(fail)?
        / 450_000;
    let base = u64::try_from(base).map_err(|_| fail())?;
    if !building.level_records.iter().any(|record| {
        definition
            .methods
            .get(record.method as usize)
            .is_some_and(|method| crate::recipe::method_uses_input(method, good))
    }) {
        return Ok(base);
    }
    let mut counts = vec![0_u64; definition.methods.len()];
    for record in &building.level_records {
        let count = counts.get_mut(record.method as usize).ok_or_else(fail)?;
        *count = count.checked_add(1).ok_or_else(fail)?;
    }
    let mut cap = 0_u64;
    let mut tools = 0_u128;
    let mut cordage = 0_u128;
    let mut containers = Sum::default();
    for (method_index, (method, count)) in definition.methods.iter().zip(counts).enumerate() {
        if count == 0 {
            continue;
        }
        let workers = building
            .level_records
            .iter()
            .filter(|record| record.method as usize == method_index)
            .try_fold(0_u64, |sum, record| {
                sum.checked_add(record.all_places(method)?)
            })
            .ok_or_else(fail)?;
        let gear = u128::from(*method.gear_annual_milli.get("tools").unwrap_or(&0));
        tools = u128::from(workers)
            .checked_mul(method.worker_tools_milli.into())
            .zip(u128::from(count).checked_mul(gear))
            .and_then(|(workers, gear)| tools.checked_add(workers)?.checked_add(gear))
            .ok_or_else(fail)?;
        cordage = cordage
            .checked_add(
                u128::from(count)
                    .checked_mul(u128::from(
                        *method.gear_annual_milli.get("cordage").unwrap_or(&0),
                    ))
                    .ok_or_else(fail)?,
            )
            .ok_or_else(fail)?;
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        let places = method
            .jobs
            .iter()
            .find(|job| job.id == producer)
            .map_or(0, |job| u64::from(job.places));
        for recipe in &method.recipes {
            if !matches!(recipe.input, RecipeInput::Good(_) | RecipeInput::Class(_)) {
                continue;
            }
            let year_days = if let Some(season) = &recipe.season {
                let months = rules.seasons.get(season).ok_or_else(fail)?;
                let mut total = 0_u64;
                for month in 1..=12 {
                    if months.get(usize::from(month - 1)).copied().unwrap_or(0) > 0 {
                        total += u64::from(ck_sim::days_in_month(768, month).map_err(|_| fail())?);
                    }
                }
                total
            } else {
                366
            };
            let batch = [
                u128::from(count),
                u128::from(places),
                u128::from(year_days),
                1000,
            ];
            let mut requirements =
                vec![(&recipe.input, recipe.input_units, recipe.input_denominator)];
            requirements.extend(recipe.extra_inputs.iter().map(|item| {
                (
                    &item.input,
                    item.quantity.numerator,
                    item.quantity.denominator,
                )
            }));
            for (input, num, den) in requirements {
                // Zero-procurement inputs (fuel and soap's tallow) of a method on spare fuel take no room of their own (CK-809, CK-820).
                if crate::rules_data::is_zero_procurement_recipe_input(rules, method, input) {
                    continue;
                }
                if let Some(value) = input_cap(
                    input,
                    num,
                    den,
                    good,
                    &method.input_quality_pm,
                    &batch,
                    recipe.work_milli,
                )
                .map_err(|()| fail())?
                {
                    cap = cap.checked_add(value).ok_or_else(fail)?;
                }
            }
            for (id, output) in &recipe.outputs_milli {
                if !rules.goods.iter().any(|item| item.id == *id) {
                    return Err(fail());
                }
                if let Some(ratio) = method.containers_per_output.get(id) {
                    let mut numerator = batch.to_vec();
                    numerator.extend([u128::from(*output), u128::from(ratio.numerator)]);
                    containers
                        .add(
                            &numerator,
                            &[
                                u128::from(recipe.work_milli),
                                1000,
                                u128::from(ratio.denominator),
                            ],
                        )
                        .ok_or_else(fail)?;
                }
            }
        }
    }
    for (class, amount) in [("tools", tools), ("cordage", cordage)] {
        let supply = good.category_supplied(class, 1);
        if supply > 0 && amount > 0 {
            cap = cap
                .checked_add(ceil_product(&[amount], &[supply]).ok_or_else(fail)?)
                .ok_or_else(fail)?;
        }
    }
    let container_supply = good.category_supplied("container", 1);
    cap = cap
        .checked_add(containers.class_units(container_supply).ok_or_else(fail)?)
        .ok_or_else(fail)?;
    Ok(base.max(cap))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ck519_integer_receipt_cap_matches_accepted_targets_for_shipped_methods() {
        let rules = crate::fixtures::shipped();
        for kind in ["farm", "monastery", "nunnery", "demesne", "wright"] {
            let Some(definition) = rules.buildings.iter().find(|item| item.id == kind) else {
                continue;
            };
            for method in 0..definition.methods.len() {
                let mut building = crate::swap_tests::building_state(&rules, kind, 1, 1);
                building.method_levels[method] = 1;
                crate::fixtures::sync_levels(&rules, &mut building);
                for good in 0..rules.goods.len() {
                    assert_eq!(
                        good_cap(&rules, &building, good).unwrap(),
                        crate::live_caps::building_good_cap(&rules, &building, good).unwrap(),
                        "{kind} method {} good {}",
                        definition.methods[method].id,
                        rules.goods[good].id
                    );
                }
            }
            let mut mixed = crate::swap_tests::building_state(
                &rules,
                kind,
                u32::try_from(definition.methods.len()).unwrap(),
                1,
            );
            mixed.method_levels.fill(1);
            crate::fixtures::sync_levels(&rules, &mut mixed);
            for good in 0..rules.goods.len() {
                assert_eq!(
                    good_cap(&rules, &mixed, good).unwrap(),
                    crate::live_caps::building_good_cap(&rules, &mixed, good).unwrap(),
                    "{kind} mixed methods good {}",
                    rules.goods[good].id
                );
            }
        }
    }
}
