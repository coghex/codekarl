//! Combined per-level settlement of pooled daily recipe work.

use super::{
    BTreeMap, BigInt, BuildingState, BuildingType, Cutting, DataError, ExactRatio, ForecastTrace,
    JobPool, MilkMade, OutputAttribution, RecipeInput, Rules, WorkInHand, carcass_value,
    credit_output, credit_recipe_amount, cut_carcass, exact_carcass_output, exact_carcass_work,
    fraction_value, herd_standard_level, method_uses_input, milks, missing_data, priced_outputs,
    settle_batch_method, split_fraction, zero,
};

/// Settle each method's recipes against one work budget and shared input ledgers.
///
/// # Errors
/// Returns an error if the building or its method does not fit the rules, or a total overflows.
#[cfg(any(test, feature = "test-fixtures"))]
#[expect(
    clippy::too_many_arguments,
    reason = "Mixed recipes must rank and consume their inputs against one shared method budget."
)]
pub fn settle_all_exact(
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
    opened: &mut [u64],
    slaughter: &mut [u64],
    head_months: &mut [ExactRatio],
    soft_limits: &[Option<u64>],
    trace: Option<&mut ForecastTrace>,
    business_surplus: Option<&mut [u64]>,
    milk_made: Option<MilkMade<'_>>,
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
        None,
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
    staffed: &[ExactRatio],
    day_scale: u64,
    month_days: u64,
    manager_pm: u64,
    month: u8,
    prices: &[u64],
    output: &mut [u64],
    opened: &mut [u64],
    slaughter: &mut [u64],
    head_months: &mut [ExactRatio],
    soft_limits: &[Option<u64>],
    trace: Option<&mut ForecastTrace>,
    business_surplus: Option<&mut [u64]>,
    milk_made: Option<MilkMade<'_>>,
    nominal: Option<&mut [BTreeMap<String, ExactRatio>]>,
    internal_consumed: Option<&mut [ExactRatio]>,
    cutting: Option<Cutting<'_>>,
) -> Result<(), DataError> {
    settle_all_exact_combined_inner(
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
        internal_consumed,
        cutting,
        false,
    )
}

/// Pure-milk forecast priming pass: skips methods with any non-milk recipe without cloning
/// `definition`, and skips pantry expiry / shearing fleece cleanup that priming discards.
#[expect(
    clippy::too_many_arguments,
    reason = "Forecast milk priming shares the exact recipe settlement inputs."
)]
pub(super) fn settle_all_exact_pure_milk(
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
    opened: &mut [u64],
    slaughter: &mut [u64],
    head_months: &mut [ExactRatio],
    soft_limits: &[Option<u64>],
) -> Result<(), DataError> {
    settle_all_exact_combined_inner(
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
        None,
        None,
        None,
        None,
        None,
        None,
        true,
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Mixed recipes share a single ordered allocation."
)]
fn settle_all_exact_combined_inner(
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
    opened: &mut [u64],
    slaughter: &mut [u64],
    head_months: &mut [ExactRatio],
    soft_limits: &[Option<u64>],
    mut trace: Option<&mut ForecastTrace>,
    mut business_surplus: Option<&mut [u64]>,
    mut milk_made: Option<MilkMade<'_>>,
    mut nominal: Option<&mut [BTreeMap<String, ExactRatio>]>,
    mut internal_consumed: Option<&mut [ExactRatio]>,
    mut cutting: Option<Cutting<'_>>,
    pure_milk_only: bool,
) -> Result<(), DataError> {
    crate::to_order::refuse_real(definition, &building.level_records);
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
            .is_some_and(|milk| milk.made.len() != rules.goods.len())
        || cutting.as_ref().is_some_and(|cutting| {
            let levels = building.level_records.len();
            cutting.made.len() != levels
                || cutting.speeds.is_some_and(|speeds| {
                    speeds.len() != levels || speeds.iter().any(|speed| *speed <= zero())
                })
        })
    {
        return Err(missing_data("recipe.mixed".into(), "invalid dimensions"));
    }
    let speeds = cutting.as_ref().and_then(|cutting| cutting.speeds);
    if let Some(trace) = trace.as_deref_mut() {
        trace.cutting_speeds = speeds.map(<[ExactRatio]>::to_vec);
    }
    let mut made_by_method = vec![BTreeMap::new(); definition.methods.len()];
    let mut output_attribution = (nominal.is_some() || cutting.is_some()).then(|| {
        let levels = building.level_records.len();
        OutputAttribution::new(definition.methods.len(), levels, speeds)
    });
    let mut attribution = BTreeMap::new();
    for (method_index, method) in definition.methods.iter().enumerate() {
        let made = &mut made_by_method[method_index];
        if method.recipes.is_empty()
            || (pure_milk_only
                && !method
                    .recipes
                    .iter()
                    .all(|recipe| matches!(recipe.input, RecipeInput::Milk(_))))
            || milk_made.as_ref().is_some_and(|milk| milk.alone) && !milks(method)
        {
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
                        days * ExactRatio::new(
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
            * ExactRatio::from_unsigned(
                u128::from(month_days) * u128::from(manager_pm),
                u128::from(day_scale) * 1000,
            );
        if let Some(mut work) = building.recipe_state.work_in_hand.remove(&method.id) {
            let total_work = exact_carcass_work(&work)? / BigInt::from(1000);
            let total_value = if trace.is_some() {
                carcass_value(rules, prices, &work)?
            } else {
                zero()
            };
            let spent = cut_carcass(
                &mut work,
                method_index,
                &mut capacity,
                made,
                output_attribution.as_mut(),
            )?;
            if let Some(trace) = trace.as_deref_mut()
                && spent > zero()
            {
                trace.consume_cut(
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
        if method.recipes.iter().any(|item| {
            matches!(item.input, RecipeInput::Class(_))
                || item.input_denominator != 1
                || !item.extra_inputs.is_empty()
                || !item.physical_byproducts.is_empty()
        }) {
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
                head_months,
                milk_made.as_mut().map(|milk| &mut *milk.made),
                slaughter,
                soft_limits,
                business_surplus.as_deref_mut(),
                internal_consumed.as_deref_mut(),
                cutting
                    .as_mut()
                    .and_then(|cutting| cutting.salting.as_deref_mut()),
            )?;
            continue;
        }
        let culture = building.recipe_state.culture.clone();
        let mut candidates = Vec::new();
        for recipe in &method.recipes {
            let work = ExactRatio::from_unsigned(
                u128::from(recipe.work_milli),
                1000_u128 * u128::from(recipe.input_units),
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
            let mut value = ExactRatio::ZERO;
            let denom_u128 = 1_000_000_u128.checked_mul(u128::from(recipe.input_units));
            let points = species_index.map_or(crate::herd_condition::FULL, |species| {
                building.recipe_state.conditions.points(species)
            });
            let gives = if matches!(recipe.input, RecipeInput::Butcher(_)) {
                std::borrow::Cow::Owned(crate::herd_condition::carcass_milli(
                    rules,
                    &recipe.outputs_milli,
                    points,
                ))
            } else {
                std::borrow::Cow::Borrowed(&recipe.outputs_milli)
            };
            for (id, amount) in gives.iter() {
                let good = rules
                    .good_index_by_id(id)
                    .ok_or_else(|| missing_data("recipe.mixed".into(), "unknown output"))?;
                let term = match (
                    u128::from(*amount)
                        .checked_mul(u128::from(share))
                        .and_then(|v| v.checked_mul(u128::from(prices[good]))),
                    denom_u128,
                ) {
                    (Some(num), Some(den)) if den > 0 => ExactRatio::from_unsigned(num, den),
                    _ => ExactRatio::new(
                        BigInt::from(*amount) * BigInt::from(share) * BigInt::from(prices[good]),
                        BigInt::from(1_000_000) * BigInt::from(recipe.input_units),
                    ),
                };
                value += term;
            }
            if let RecipeInput::Butcher(species) = &recipe.input {
                let animal = rules
                    .good_index_by_id(species)
                    .ok_or_else(|| missing_data("recipe.mixed".into(), "unknown animal"))?;
                if value <= ExactRatio::from(crate::herd_condition::worth(prices[animal], points)) {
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
                value *= ExactRatio::new(BigInt::from(fleece), BigInt::from(heads) * 12_000);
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
                        let pantry = ExactRatio::from(pantry_whole)
                            + fraction_value(building.recipe_state.pantry_fractions.get(id))?;
                        let physical = building
                            .storehouse_accounts
                            .as_ref()
                            .map_or(building.stock[good], |accounts| accounts.communal[good]);
                        let stock = if pantry_only { 0 } else { physical };
                        let available =
                            pantry.clone() + ExactRatio::from_integer(BigInt::from(stock) * 1000);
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
                        let condition = building.recipe_state.conditions.points(index);
                        let giving = crate::herd_condition::milk_share(&amount, condition);
                        if let Some(milk) = &mut milk_made {
                            for (id, quantity) in &recipe.outputs_milli {
                                let good = rules
                                    .goods
                                    .iter()
                                    .position(|good| good.id == *id)
                                    .ok_or_else(|| {
                                        missing_data("recipe.output".into(), "unknown output")
                                    })?;
                                milk.made[good] += &giving
                                    * ExactRatio::new(
                                        BigInt::from(*quantity) * BigInt::from(*share),
                                        1_000_000.into(),
                                    );
                            }
                        }
                        if let Some(trace) = trace.as_deref_mut() {
                            trace.consume(
                                method_index,
                                &(&amount * work),
                                &(&giving * value),
                                &zero(),
                            )?;
                        }
                        let prior = output_attribution.as_ref().map(|_| made.clone());
                        credit_recipe_amount(made, recipe, &giving, *share);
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
                        let condition = building.recipe_state.conditions.points(index);
                        let gives = crate::herd_condition::carcass_milli(
                            rules,
                            &recipe.outputs_milli,
                            condition,
                        );
                        // Batch complete carcasses in O(1) when running untraced business-surplus forecasts.
                        if trace.is_none()
                            && output_attribution.is_none()
                            && recipe.work_milli > 0
                            && building.herds[index] > 0
                            && capacity > zero()
                            && let Some(surplus) = business_surplus.as_deref_mut()
                            && surplus[index] > 0
                        {
                            let work_per_head =
                                ExactRatio::from_unsigned(u128::from(recipe.work_milli), 1000);
                            let whole_fit =
                                u64::try_from((&capacity / &work_per_head).to_integer())
                                    .unwrap_or(u64::MAX);
                            let whole_heads = whole_fit.min(surplus[index]);
                            if whole_heads > 0 {
                                surplus[index] -= whole_heads;
                                slaughter[index] =
                                    slaughter[index].checked_add(whole_heads).ok_or_else(|| {
                                        missing_data("recipe.mixed".into(), "slaughter overflow")
                                    })?;
                                capacity -= ExactRatio::from(whole_heads) * work_per_head;
                                for (id, &amount) in &gives {
                                    *made.entry(id.clone()).or_insert_with(zero) +=
                                        ExactRatio::from(
                                            u128::from(amount) * u128::from(whole_heads),
                                        );
                                }
                            }
                        }
                        while capacity > zero()
                            && building.herds[index] > 0
                            && business_surplus.as_ref().map_or_else(
                                || building.herds[index] > line,
                                |surplus| surplus[index] > 0,
                            )
                        {
                            let mut taken = 0;
                            if let Some(surplus) = business_surplus.as_deref_mut() {
                                surplus[index] -= 1;
                            } else {
                                let heads = building.herds[index];
                                if let Some(total) = building.recipe_state.fleece.get_mut(name) {
                                    taken = crate::herd::fleece_share(*total, heads, 1)?;
                                    *total -= taken;
                                }
                                building.herds[index] -= 1;
                                head_months[index] = head_months[index]
                                    .clone()
                                    .min(ExactRatio::from(building.herds[index]));
                            }
                            slaughter[index] =
                                slaughter[index].checked_add(1).ok_or_else(|| {
                                    missing_data("recipe.mixed".into(), "slaughter overflow")
                                })?;
                            let mut in_hand = WorkInHand {
                                species: name.clone(),
                                work_milli: recipe.work_milli,
                                outputs_milli: gives.clone(),
                                ..WorkInHand::default()
                            };
                            crate::daily_recipe::add_fleece(definition, &mut in_hand, taken)?;
                            let value = if taken == 0 {
                                value.clone()
                            } else {
                                carcass_value(rules, prices, &in_hand)?
                            };
                            let spent = cut_carcass(
                                &mut in_hand,
                                method_index,
                                &mut capacity,
                                made,
                                output_attribution.as_mut(),
                            )?;
                            if let Some(trace) = trace.as_deref_mut() {
                                let animal = rules
                                    .goods
                                    .iter()
                                    .position(|good| good.id == *name)
                                    .ok_or_else(|| {
                                    missing_data("recipe.forecast".into(), "unknown animal")
                                })?;
                                let fraction = &spent / work;
                                let price = ExactRatio::from(crate::herd_condition::worth(
                                    prices[animal],
                                    condition,
                                ));
                                let last = trace.consume_cut(
                                    method_index,
                                    &spent,
                                    &(&value * &fraction),
                                    &(&price * &fraction),
                                )?;
                                if (in_hand.work_milli > 0 || in_hand.work_fraction.is_some())
                                    && let Some(last) = last
                                {
                                    trace.values[last] -= price * (ExactRatio::ONE - fraction);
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
                        let full_work = ExactRatio::from(heads) * work;
                        let drained = (&capacity / &full_work * BigInt::from(fleece)).to_integer();
                        let drained = u64::try_from(drained).unwrap_or(u64::MAX).min(fleece);
                        building
                            .recipe_state
                            .fleece
                            .insert(name.clone(), fleece - drained);
                        let amount = ExactRatio::from_signed(i128::from(drained), 12_000);
                        let prior = output_attribution.as_ref().map(|_| made.clone());
                        credit_recipe_amount(made, recipe, &amount, 1000);
                        let spent =
                            ExactRatio::from_signed(i128::from(drained), i128::from(fleece))
                                * full_work;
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
    if let (Some(cutting), Some(attribution)) = (cutting, output_attribution.as_mut()) {
        for (target, cuts) in cutting.made.iter_mut().zip(&mut attribution.cuts) {
            for (id, amount) in std::mem::take(cuts) {
                *target.entry(id).or_insert_with(zero) += amount;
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
    if pure_milk_only
        && building.recipe_state.pantry_milli.is_empty()
        && building.recipe_state.pantry_fractions.is_empty()
    {
        return Ok(());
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
                .filter(|record| !record.paused || !crate::to_order::judges(definition, record))
                .any(|record| {
                    definition
                        .methods
                        .get(record.method as usize)
                        // What work to order has opened stays its own, though a forecast finds nothing of it (CK-877).
                        .map(|method| method.apart.as_deref().unwrap_or(method))
                        .is_some_and(|method| {
                            let include_recipes = !pure_milk_only
                                || (!method.recipes.is_empty()
                                    && method.recipes.iter().all(|recipe| {
                                        matches!(recipe.input, RecipeInput::Milk(_))
                                    }));
                            rules
                                .good_index_by_id(id)
                                .and_then(|index| rules.goods.get(index))
                                .is_some_and(|good| {
                                    if include_recipes {
                                        method_uses_input(method, good)
                                    } else {
                                        method_uses_non_recipe_input(method, good)
                                    }
                                })
                        })
                })
        })
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    if pure_milk_only {
        // Validate exact pantry-expiry error precedence without mutating `building`, allowing
        // `prime_forecast_milk` to run in place without cloning `BuildingState`.
        for id in expired {
            let amount = building
                .recipe_state
                .pantry_milli
                .get(&id)
                .copied()
                .unwrap_or(0);
            rules
                .good_index_by_id(&id)
                .and_then(|index| u32::try_from(index).ok())
                .ok_or_else(|| missing_data("recipe.loss".into(), "unknown pantry good"))?;
            let exact = fraction_value(building.recipe_state.pantry_fractions.get(&id))?
                + fraction_value(building.recipe_state.spoiled_fractions.get(&id))?;
            let (extra, _) = split_fraction(&exact)?;
            building
                .recipe_state
                .spoiled_milli
                .get(&id)
                .copied()
                .unwrap_or(0)
                .checked_add(amount)
                .and_then(|value| value.checked_add(extra))
                .ok_or_else(|| missing_data("recipe.loss".into(), "loss overflow"))?;
        }
        return Ok(());
    }
    for id in expired {
        let amount = building.recipe_state.pantry_milli.remove(&id).unwrap_or(0);
        let good = rules
            .good_index_by_id(&id)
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
    for species in &rules.herd_species {
        if species.shearing_months.last() == Some(&month) {
            building.recipe_state.fleece.remove(&species.animal);
        }
    }
    Ok(())
}

/// Non-recipe subset of [`method_uses_input`] (tools, containers, and gear classes), matching
/// `method_uses_input` on a method whose `recipes` list was cleared during milk priming.
fn method_uses_non_recipe_input(method: &crate::Method, good: &crate::Good) -> bool {
    (method.has_worker_tools() && good.category_supplied("tools", 1) > 0)
        || (!method.containers_per_output.is_empty() && good.category_supplied("container", 1) > 0)
        || method
            .gear_annual_milli
            .keys()
            .any(|class| good.category_supplied(class, 1) > 0)
}
