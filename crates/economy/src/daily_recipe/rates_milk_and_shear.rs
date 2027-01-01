//! Recipe credit rates, milk accrual, and end-of-month shearing closure.

use super::{
    DataError, Fraction, Ordering, Rules, attribute_outputs, missing_data,
    record_full_condition_value, record_full_condition_value_exact, round_level_outputs,
    round_level_outputs_exact,
};

/// Compute CK-517's exact recipe gain rates from the building kind's authored
/// recipes using non-negative whole-integer fractions. A caller may cache these
/// data constants; no `ExactRatio` is needed in the daily production path.
///
/// # Errors
/// Returns an error for unknown goods, invalid coefficients or empty classes.
#[expect(
    clippy::too_many_lines,
    reason = "Every input-member combination contributes to the recipe's minimum credit rate."
)]
pub fn recipe_credit_rates(
    rules: &Rules,
    definition: &crate::BuildingType,
) -> Result<Vec<Option<Fraction>>, DataError> {
    let fail = || missing_data("food.credit".into(), "invalid recipe credit data");
    let zero = Fraction::integer(0);
    let mut rates: Vec<Option<Fraction>> = vec![None; rules.goods.len()];
    for method in &definition.methods {
        for recipe in &method.recipes {
            let mut main = zero.clone();
            for (id, milli) in &recipe.outputs_milli {
                let good = rules
                    .goods
                    .iter()
                    .find(|good| good.id == *id)
                    .ok_or_else(fail)?;
                main = main.add(&Fraction::ratio(
                    u128::from(*milli) * u128::from(good.kcal),
                    1000,
                ));
            }
            if main == zero {
                for id in recipe.outputs_milli.keys() {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| good.id == *id)
                        .ok_or_else(fail)?;
                    rates[good] = Some(zero.clone());
                }
                for product in &recipe.physical_byproducts {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| good.id == product.output_good)
                        .ok_or_else(fail)?;
                    rates[good] = Some(zero.clone());
                }
                continue;
            }
            let mut candidates = vec![(
                zero.clone(),
                std::collections::BTreeMap::<String, Fraction>::new(),
            )];
            let ingredients =
                std::iter::once((&recipe.input, recipe.input_units, recipe.input_denominator))
                    .chain(recipe.extra_inputs.iter().map(|item| {
                        (
                            &item.input,
                            item.quantity.numerator,
                            item.quantity.denominator,
                        )
                    }));
            for (input, numerator, denominator) in ingredients {
                if denominator == 0 {
                    return Err(fail());
                }
                let amount = Fraction::ratio(u128::from(numerator), u128::from(denominator));
                let mut options = Vec::new();
                match input {
                    crate::RecipeInput::Good(id) => {
                        let good = rules
                            .goods
                            .iter()
                            .find(|good| &good.id == id)
                            .ok_or_else(fail)?;
                        let herd = rules
                            .herd_species
                            .iter()
                            .any(|species| species.animal == *id);
                        options.push((
                            if herd {
                                zero.clone()
                            } else {
                                amount.mul(&Fraction::integer(u128::from(good.kcal)))
                            },
                            None,
                        ));
                    }
                    crate::RecipeInput::Class(class) => {
                        for good in &rules.goods {
                            let contribution = good.category_supplied(class, 1);
                            let quality = method
                                .input_quality_pm
                                .get(&good.id)
                                .copied()
                                .unwrap_or(1000);
                            if contribution == 0 || quality == 0 {
                                continue;
                            }
                            let effective = Fraction::ratio(contribution, 1000)
                                .mul(&Fraction::ratio(u128::from(quality), 1000));
                            let physical = amount.div(&Fraction::integer(1000)).div(&effective);
                            let herd = rules
                                .herd_species
                                .iter()
                                .any(|species| species.animal == good.id);
                            let kcal = if herd {
                                zero.clone()
                            } else {
                                physical.mul(&Fraction::integer(u128::from(good.kcal)))
                            };
                            options.push((kcal, Some((class.clone(), physical))));
                        }
                        if options.is_empty() {
                            return Err(fail());
                        }
                    }
                    crate::RecipeInput::Butcher(_)
                    | crate::RecipeInput::Milk(_)
                    | crate::RecipeInput::Shear(_) => options.push((zero.clone(), None)),
                }
                let mut next = Vec::new();
                for (kcal, classes) in candidates {
                    for (added, physical) in &options {
                        let mut classes = classes.clone();
                        if let Some((class, quantity)) = physical {
                            let old = classes.remove(class).unwrap_or_else(|| zero.clone());
                            classes.insert(class.clone(), old.add(quantity));
                        }
                        next.push((kcal.add(added), classes));
                    }
                }
                candidates = next;
            }
            let mut best: Option<Fraction> = None;
            for (input, classes) in candidates {
                let mut output = main.clone();
                for byproduct in &recipe.physical_byproducts {
                    if byproduct.quantity.denominator == 0 {
                        return Err(fail());
                    }
                    let good = rules
                        .goods
                        .iter()
                        .find(|good| good.id == byproduct.output_good)
                        .ok_or_else(fail)?;
                    let amount = classes
                        .get(&byproduct.input_class)
                        .cloned()
                        .unwrap_or_else(|| zero.clone());
                    let rate = Fraction::ratio(
                        u128::from(byproduct.quantity.numerator) * u128::from(good.kcal),
                        u128::from(byproduct.quantity.denominator),
                    );
                    output = output.add(&amount.mul(&rate));
                }
                let gain = output.sub(&input).unwrap_or_else(|| zero.clone());
                best = Some(best.map_or(gain.clone(), |old| old.min(&gain)));
            }
            let gain = best.unwrap_or_else(|| zero.clone());
            for id in recipe.outputs_milli.keys() {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(fail)?;
                let rate = if main == zero {
                    zero.clone()
                } else {
                    gain.min(&main)
                        .mul(&Fraction::integer(u128::from(rules.goods[good].kcal)))
                        .div(&main)
                };
                rates[good] = Some(
                    rates[good]
                        .take()
                        .map_or(rate.clone(), |old| old.min(&rate)),
                );
            }
            for product in &recipe.physical_byproducts {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == product.output_good)
                    .ok_or_else(fail)?;
                rates[good] = Some(zero.clone());
            }
        }
    }
    Ok(rates)
}

/// Accrue work-limited daily milk, sharing each herd and method work across
/// its milk recipes. Returns whole output by good; fractional output remains in
/// the fixed method-and-good carry. Milk and work both use one head-day's share.
///
/// # Errors
/// Returns an error for invalid herds, staffing, recipes or saved carries.
#[expect(
    clippy::too_many_lines,
    reason = "Milk shares herd and level work across ordered seasonal recipes before one carry accrual."
)]
pub fn accrue_milk(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    prices: &[u64],
    date: ck_sim::Date,
    level_work: &mut [Vec<(u32, Fraction)>],
    factors_pm: &[u16],
) -> Result<Vec<u64>, DataError> {
    let fail = || missing_data("production.milk".into(), "invalid daily milk state");
    if prices.len() != rules.goods.len()
        || level_work.len() != definition.methods.len()
        || factors_pm.len() != building.level_records.len()
        || (!building.herds.is_empty() && building.herds.len() != rules.herd_species.len())
        || !(1..=12).contains(&date.month)
    {
        return Err(fail());
    }
    let days = ck_sim::days_in_month(date.year, date.month).map_err(|_| fail())?;
    let mut heads = (0..rules.herd_species.len())
        .map(|index| Fraction::integer(u128::from(building.herds.get(index).copied().unwrap_or(0))))
        .collect::<Vec<_>>();
    let mut next_work = level_work.to_vec();
    let mut amounts =
        vec![std::collections::BTreeMap::<usize, Fraction>::new(); definition.methods.len()];
    let factor_by_level = building
        .level_records
        .iter()
        .zip(factors_pm)
        .map(|(record, &factor)| (record.number, factor))
        .collect::<std::collections::BTreeMap<_, _>>();
    let zero = Fraction::integer(0);
    for (method_index, method) in definition.methods.iter().enumerate() {
        if next_work[method_index]
            .iter()
            .all(|(_, amount)| *amount == zero)
            || !method
                .recipes
                .iter()
                .any(|recipe| matches!(recipe.input, crate::RecipeInput::Milk(_)))
        {
            continue;
        }
        if method
            .recipes
            .iter()
            .any(|recipe| !matches!(recipe.input, crate::RecipeInput::Milk(_)))
        {
            return Err(fail());
        }
        let mut values = Vec::with_capacity(method.recipes.len());
        let mut seasons = Vec::with_capacity(method.recipes.len());
        for recipe in &method.recipes {
            if recipe.work_milli == 0
                || recipe.input_units == 0
                || recipe.input_denominator == 0
                || !recipe.extra_inputs.is_empty()
                || !recipe.physical_byproducts.is_empty()
            {
                return Err(fail());
            }
            let season = if let Some(id) = &recipe.season {
                *rules
                    .seasons
                    .get(id)
                    .and_then(|shares| shares.get(usize::from(date.month - 1)))
                    .ok_or_else(fail)?
            } else {
                1000
            };
            seasons.push(season);
            let mut value = crate::bigint::Big::default();
            for (id, amount) in &recipe.outputs_milli {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(fail)?;
                let term = crate::bigint::Big::new(u128::from(*amount) * u128::from(prices[good]))
                    .mul(&crate::bigint::Big::new(u128::from(season)));
                value = value.add(&term);
            }
            values.push(value);
        }
        let mut order = (0..method.recipes.len()).collect::<Vec<_>>();
        order.sort_by(|&a, &b| {
            let left = values[b].mul(&crate::bigint::Big::new(u128::from(
                method.recipes[a].work_milli,
            )));
            let right = values[a].mul(&crate::bigint::Big::new(u128::from(
                method.recipes[b].work_milli,
            )));
            left.cmp(&right)
        });
        for index in order {
            let recipe = &method.recipes[index];
            if seasons[index] == 0 {
                continue;
            }
            let crate::RecipeInput::Milk(animal) = &recipe.input else {
                return Err(fail());
            };
            if !building
                .recipe_state
                .culture
                .as_deref()
                .is_some_and(|culture| rules.peoples.milks(culture, animal))
            {
                continue;
            }
            let species = rules
                .herd_species
                .iter()
                .position(|species| &species.animal == animal)
                .ok_or_else(fail)?;
            let work = next_work[method_index]
                .iter()
                .fold(zero.clone(), |sum, (_, amount)| sum.add(amount));
            if work == zero || heads[species] == zero {
                continue;
            }
            let batch_heads = Fraction::ratio(
                u128::from(recipe.input_units),
                u128::from(recipe.input_denominator),
            );
            let per_head_work =
                Fraction::ratio(u128::from(recipe.work_milli), 1000 * u128::from(days))
                    .div(&batch_heads);
            let milked = heads[species].min(&work.div(&per_head_work));
            let used = milked.mul(&per_head_work);
            heads[species] = heads[species].sub(&milked).ok_or_else(fail)?;
            let batches = milked
                .div(&batch_heads)
                .div(&Fraction::integer(u128::from(days)));
            let gives = crate::herd_condition::share_pm(
                building.recipe_state.conditions.points(species),
                crate::herd_condition::Give::Milk,
            );
            let mut nominal = std::collections::BTreeMap::new();
            for (id, amount) in &recipe.outputs_milli {
                nominal.insert(
                    id.clone(),
                    batches
                        .mul(&Fraction::integer(u128::from(*amount)))
                        .mul(&Fraction::ratio(
                            u128::from(seasons[index]) * u128::from(gives),
                            1_000_000,
                        )),
                );
            }
            let assigned = attribute_outputs(&mut next_work[method_index], &used, &nominal)
                .ok_or_else(fail)?;
            for (level, goods) in assigned {
                let factor = *factor_by_level.get(&level).ok_or_else(fail)?;
                if factor > 1000 {
                    return Err(fail());
                }
                for (id, amount) in goods {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| good.id == id)
                        .ok_or_else(fail)?;
                    let adjusted = amount.mul(&Fraction::ratio(u128::from(factor), 1000));
                    let old = amounts[method_index]
                        .remove(&good)
                        .unwrap_or_else(|| zero.clone());
                    amounts[method_index].insert(good, old.add(&adjusted));
                }
            }
        }
    }
    let mut carries = building.production_carries.clone();
    let mut output = vec![0_u64; rules.goods.len()];
    for (method, goods) in amounts.iter().enumerate() {
        for (&good, milli) in goods {
            let carry = carries
                .get_mut(method)
                .and_then(|row| row.get_mut(good))
                .ok_or_else(fail)?;
            let amount = milli.div(&Fraction::integer(1000));
            let (whole, remaining) =
                crate::daily_production::accrue_fraction(*carry, &amount).ok_or_else(fail)?;
            *carry = remaining;
            output[good] = output[good].checked_add(whole).ok_or_else(fail)?;
        }
    }
    building.production_carries = carries;
    level_work.clone_from_slice(&next_work);
    Ok(output)
}

/// Clip the closing month's saved shearer work before payday wages. The
/// returned whole goods remain the closing month's make until wages and routing.
/// The caller resets every level's `shear_month` after the clip, even if skipped.
///
/// # Errors
/// Returns an error for invalid work, flock, season, output or saved rounding.
pub fn shear_close(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    prices: &[u64],
    month: u8,
) -> Result<Vec<u64>, DataError> {
    shear_close_inner(rules, definition, building, prices, month, false)
}

/// Clip with the saved exact closing-month iron and makeshift shares.
///
/// # Errors
/// Rejects invalid work, flock, prices or saved shares.
pub fn shear_close_with_exact_tools(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    prices: &[u64],
    month: u8,
) -> Result<Vec<u64>, DataError> {
    shear_close_inner(rules, definition, building, prices, month, true)
}

#[expect(
    clippy::too_many_lines,
    clippy::collapsible_if,
    clippy::if_not_else,
    reason = "The clip shares fleece and work across ordered levels."
)]
fn shear_close_inner(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    prices: &[u64],
    month: u8,
    exact_tools: bool,
) -> Result<Vec<u64>, DataError> {
    let fail = || missing_data("production.shearing".into(), "invalid closing clip");
    if prices.len() != rules.goods.len()
        || !(1..=12).contains(&month)
        || (!building.herds.is_empty() && building.herds.len() != rules.herd_species.len())
    {
        return Err(fail());
    }
    let zero = Fraction::integer(0);
    let mut fleece = building.recipe_state.fleece.clone();
    let mut nominal =
        std::collections::BTreeMap::<u32, std::collections::BTreeMap<String, Fraction>>::new();
    let mut factors = std::collections::BTreeMap::new();
    if !exact_tools {
        for record in &building.level_records {
            factors.insert(
                record.number,
                record.shear_month.factor_pm().ok_or_else(fail)?,
            );
        }
    }
    for (method_index, method) in definition.methods.iter().enumerate() {
        if !method
            .recipes
            .iter()
            .any(|recipe| matches!(recipe.input, crate::RecipeInput::Shear(_)))
        {
            continue;
        }
        let mut work = building
            .level_records
            .iter()
            .filter(|record| record.method as usize == method_index)
            .map(|record| Some((record.number, record.shear_month.work()?)))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(fail)?;
        if work.iter().all(|(_, amount)| *amount == zero) {
            continue;
        }
        if method
            .recipes
            .iter()
            .any(|recipe| !matches!(recipe.input, crate::RecipeInput::Shear(_)))
        {
            return Err(fail());
        }
        let mut order = Vec::new();
        for (index, recipe) in method.recipes.iter().enumerate() {
            let crate::RecipeInput::Shear(animal) = &recipe.input else {
                return Err(fail());
            };
            if recipe.work_milli == 0 || recipe.input_units != 1 || recipe.input_denominator != 1 {
                return Err(fail());
            }
            if let Some(season) = &recipe.season {
                if *rules
                    .seasons
                    .get(season)
                    .and_then(|shares| shares.get(usize::from(month - 1)))
                    .ok_or_else(fail)?
                    == 0
                {
                    continue;
                }
            }
            let species = rules
                .herd_species
                .iter()
                .position(|species| &species.animal == animal)
                .ok_or_else(fail)?;
            if !rules.herd_species[species].shearing_months.contains(&month) {
                continue;
            }
            let heads = building.herds.get(species).copied().unwrap_or(0);
            let amount = fleece.get(animal).copied().unwrap_or(0);
            if heads == 0 || amount == 0 {
                continue;
            }
            let mut value = crate::bigint::Big::default();
            for (id, output) in &recipe.outputs_milli {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(fail)?;
                value = value.add(&crate::bigint::Big::new(
                    u128::from(*output) * u128::from(prices[good]),
                ));
            }
            let rate = Fraction::new(value, crate::bigint::Big::new(1)).mul(&Fraction::ratio(
                u128::from(amount),
                u128::from(heads) * u128::from(recipe.work_milli),
            ));
            order.push((index, rate));
        }
        order.sort_by(|a, b| b.1.cmp(&a.1));
        for (index, _) in order {
            let recipe = &method.recipes[index];
            let crate::RecipeInput::Shear(animal) = &recipe.input else {
                return Err(fail());
            };
            let species = rules
                .herd_species
                .iter()
                .position(|species| &species.animal == animal)
                .ok_or_else(fail)?;
            let heads = building.herds.get(species).copied().unwrap_or(0);
            let present = fleece.get(animal).copied().unwrap_or(0);
            if heads == 0 || present == 0 {
                continue;
            }
            let available = work
                .iter()
                .fold(zero.clone(), |sum, (_, days)| sum.add(days));
            if available == zero {
                break;
            }
            let full_work =
                Fraction::ratio(u128::from(heads) * u128::from(recipe.work_milli), 1000);
            let potential = available
                .mul(&Fraction::integer(u128::from(present)))
                .div(&full_work);
            let drain = if potential.cmp(&Fraction::integer(u128::from(present))) != Ordering::Less
            {
                present
            } else {
                u64::try_from(
                    potential
                        .numerator
                        .divmod(&potential.denominator)
                        .0
                        .to_u128()
                        .ok_or_else(fail)?,
                )
                .map_err(|_| fail())?
            };
            if drain == 0 {
                continue;
            }
            let spent = full_work.mul(&Fraction::ratio(u128::from(drain), u128::from(present)));
            let mut made = std::collections::BTreeMap::new();
            for (id, amount) in &recipe.outputs_milli {
                made.insert(
                    id.clone(),
                    Fraction::ratio(u128::from(*amount) * u128::from(drain), 12_000),
                );
            }
            let assigned = attribute_outputs(&mut work, &spent, &made).ok_or_else(fail)?;
            for (level, goods) in assigned {
                let target = nominal.entry(level).or_default();
                for (id, amount) in goods {
                    let prior = target.remove(&id).unwrap_or_else(|| zero.clone());
                    target.insert(id, prior.add(&amount));
                }
            }
            fleece.insert(animal.clone(), present - drain);
        }
    }
    for species in &rules.herd_species {
        if species.shearing_months.last() == Some(&month) {
            fleece.remove(&species.animal);
        }
    }
    let milli = if exact_tools {
        let exact_factors = building
            .level_records
            .iter()
            .map(|record| {
                let factor = record.shear_month.exact_tools.factor().ok()?;
                Some((record.number, Fraction::from_nonnegative_rational(&factor)?))
            })
            .collect::<Option<std::collections::BTreeMap<_, _>>>()
            .ok_or_else(fail)?;
        record_full_condition_value_exact(rules, prices, building, &nominal, &exact_factors)
            .ok_or_else(fail)?;
        round_level_outputs_exact(
            rules,
            &mut building.recipe_state,
            &nominal,
            &exact_factors,
            building.condition.value,
        )
        .ok_or_else(fail)?
    } else {
        record_full_condition_value(rules, prices, building, &nominal, &factors)
            .ok_or_else(fail)?;
        round_level_outputs(
            rules,
            &mut building.recipe_state,
            &nominal,
            &factors,
            building.condition.value,
        )
        .ok_or_else(fail)?
    };
    let mut output = vec![0_u64; rules.goods.len()];
    for (good, amount) in milli.into_iter().enumerate() {
        if amount != 0 {
            crate::recipe::credit_output(
                rules,
                building,
                &mut output,
                &rules.goods[good].id,
                amount,
            )?;
        }
    }
    building.recipe_state.fleece = fleece;
    Ok(output)
}
