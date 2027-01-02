//! Morning planners, stock-backed recipe requirements, and prepaid recipe planning.

use super::{
    DataError, Fraction, Input, MorningPlan, MorningRecipe, Ordering, Plan, Requirement, Rules,
    keeping::{Hour, Keeper},
    missing_data,
};

/// Reserve the morning's stock-backed recipes in method and value order. The keeping recipes are left for the evening (CK-792).
/// The saved rounding bases are previewed on a private copy; no building state
/// changes until processing. Herd-backed recipes are handled in their own path.
///
/// # Errors
/// Returns an error for invalid state or a method mixing herd and stock recipes.
pub fn plan_morning(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    prices: &[u64],
    month: u8,
    estate: &[crate::daily_production::HoldSplit],
    work_days: &[Fraction],
) -> Result<MorningPlan, DataError> {
    let planned = std::collections::BTreeMap::new();
    plan_after(
        rules, definition, building, prices, month, estate, work_days, &planned, None,
    )
}

/// Plan as [`plan_morning`] does, for a craft workshop whose store must also take the main goods already `planned` today,
/// in thousandths by good (CK-657). With a `keeper` it is after supper: its keeping recipes alone are planned, as far as what they make finds
/// room (CK-822).
///
/// # Errors
/// Returns an error for invalid state or a method mixing herd and stock recipes.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
pub(crate) fn plan_after(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    prices: &[u64],
    month: u8,
    estate: &[crate::daily_production::HoldSplit],
    work_days: &[Fraction],
    planned: &std::collections::BTreeMap<u32, u64>,
    mut keeper: Option<Keeper<'_>>,
) -> Result<MorningPlan, DataError> {
    let fail = || missing_data("production.recipe".into(), "invalid morning recipe plan");
    let hour = if keeper.is_some() {
        Hour::Evening
    } else {
        Hour::Noon
    };
    if !(1..=12).contains(&month)
        || prices.len() != rules.goods.len()
        || estate.len() != rules.goods.len()
        || work_days.len() != definition.methods.len()
    {
        return Err(fail());
    }
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |accounts| &accounts.communal);
    if physical.len() != rules.goods.len() {
        return Err(fail());
    }
    let mut available = Vec::with_capacity(physical.len());
    for (good, item) in rules.goods.iter().enumerate() {
        let held = estate[good]
            .old
            .checked_add(estate[good].made)
            .ok_or_else(fail)?;
        let free = physical[good].checked_sub(held).ok_or_else(fail)?;
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&item.id)
            .copied()
            .unwrap_or(0)
            .checked_sub(
                crate::building_condition::reserved_building_pantry(building, good)
                    .ok_or_else(fail)?,
            )
            .ok_or_else(fail)?;
        available.push(
            free.checked_mul(1000)
                .and_then(|n| n.checked_add(pantry))
                .ok_or_else(fail)?,
        );
    }
    let mut rounding = crate::RecipeState::default();
    rounding
        .monthly_inputs
        .clone_from(&building.recipe_state.monthly_inputs);
    let mut totals = vec![0_u64; rules.goods.len()];
    // What the work to order takes of them. It is done before all other work, so only the sacks that it opens itself make room for it.
    let mut for_orders = totals.clone();
    let mut remaining_work = work_days.to_vec();
    let mut planned_milli = planned.clone();
    let mut spare_fuel = building.recipe_state.spare_fuel.clone();
    let mut spare_tallow = building.recipe_state.spare_tallow;
    let mut recipes = Vec::new();
    let mut room = None;
    let zero = Fraction::integer(0);
    for (method_index, method) in definition.methods.iter().enumerate() {
        let stock_backed = |item: &crate::Recipe| {
            matches!(
                item.input,
                crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
            )
        };
        if method.fuel_after_homes && spare_fuel.is_none() {
            continue;
        }
        for task in crate::to_order::tasks(rules, prices, method, building)? {
            let recipe_index = task.recipe;
            let item = &method.recipes[recipe_index];
            if !stock_backed(item)
                || remaining_work[method_index] == zero
                || !hour.works(rules, item)
            {
                continue;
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
            let mut work_limit = task.within(item, remaining_work[method_index].clone());
            if keeper.is_none()
                && let Some(room) =
                    crate::workshop_store::work_for_room(rules, building, item, &planned_milli)?
            {
                work_limit = work_limit.min(&room);
            }
            // The place salts no more meat than it wants, and pays for nothing past that (CK-835).
            if let Some(wanted) = keeper.as_ref().and_then(|k| k.wanted_work(method, item)) {
                work_limit = work_limit.min(&wanted);
                if work_limit == zero {
                    continue;
                }
            }
            let method_id = u32::try_from(method_index).map_err(|_| fail())?;
            let allowed = allowed_stock(
                rules,
                prices,
                method,
                item,
                spare_fuel.as_ref(),
                spare_tallow.as_ref(),
                &available,
            );
            let within = |work: &Fraction| {
                plan_recipe_prepaid(
                    rules, prices, method, item, &allowed, work, &rounding, method_id,
                )
            };
            let (mut inputs, mut selected) = within(&work_limit)?;
            if selected.batches == zero {
                continue;
            }
            let left = |plan: &Plan| {
                let debits = plan.preview_debits(&rounding, method_id);
                left_in_store(rules, building, estate, &for_orders, debits.as_deref())
            };
            let again = |work: &Fraction| within(&work_limit.min(work));
            let chosen = (inputs, selected);
            let Some(cut) = crate::to_order::fit_task(
                rules,
                building,
                &mut room,
                &task,
                item.work_milli,
                chosen,
                left,
                again,
            )?
            else {
                continue;
            };
            (inputs, selected) = cut;
            if let Some(keeper) = &mut keeper {
                // The whole units that a plan opens in the store beside those of the recipes before it.
                let opened = |plan: &Plan| {
                    let debits = plan.preview_debits(&rounding, method_id).ok_or_else(fail)?;
                    let all = debits
                        .iter()
                        .zip(&totals)
                        .map(|(debit, total)| debit.checked_add(*total).ok_or_else(fail))
                        .collect::<Result<Vec<_>, _>>()?;
                    let [all, before] = [&all, &totals].map(|debits| {
                        crate::daily_stage::reserve_inputs(rules, building, estate, debits)
                    });
                    let opened = all?.stock.into_iter().zip(before?.stock);
                    Ok(opened.map(|(all, before)| all - before).collect())
                };
                let again = |work: &Fraction| within(&work_limit.min(work));
                let Some(cut) = keeper.fit(item, (inputs, selected), again, opened)? else {
                    continue;
                };
                (inputs, selected) = cut;
                keeper.plan(method, item, &selected.batches);
            }
            let debits = selected
                .post_debits(&mut rounding, method_id)
                .ok_or_else(fail)?;
            for good in 0..available.len() {
                available[good] = available[good].checked_sub(debits[good]).ok_or_else(fail)?;
                if task.order.is_some() {
                    for_orders[good] = for_orders[good]
                        .checked_add(debits[good])
                        .ok_or_else(fail)?;
                }
                totals[good] = totals[good].checked_add(debits[good]).ok_or_else(fail)?;
            }
            spend_fuel(&mut spare_fuel, &mut spare_tallow, method, &debits);
            let work = selected
                .batches
                .mul(&Fraction::ratio(u128::from(item.work_milli), 1000));
            remaining_work[method_index] =
                remaining_work[method_index].sub(&work).ok_or_else(fail)?;
            if keeper.is_none() && crate::is_craft_workshop(&building.kind) {
                crate::workshop_store::add_planned(
                    rules,
                    item,
                    &selected.batches,
                    &mut planned_milli,
                )?;
            }
            recipes.push(MorningRecipe {
                method: method_index,
                recipe: recipe_index,
                order: task.order.map(|order| order.index),
                plan: selected,
                inputs,
            });
        }
    }
    let reservation = crate::daily_stage::reserve_inputs(rules, building, estate, &totals)?;
    Ok(MorningPlan {
        reservation,
        recipes,
        remaining_work,
        planned_milli,
        spare_fuel,
        spare_tallow,
    })
}

/// The building's stock once the inputs of the work to order before this are opened, `totals` in thousandths, and with them these `debits` of
/// one more.
pub(super) fn left_in_store(
    rules: &Rules,
    building: &crate::BuildingState,
    estate: &[crate::daily_production::HoldSplit],
    totals: &[u64],
    debits: Option<&[u64]>,
) -> Result<Vec<u64>, DataError> {
    let fail = || missing_data("production.recipe".into(), "invalid morning recipe plan");
    let all = totals.iter().zip(debits.ok_or_else(fail)?);
    let all = all.map(|(total, debit)| total.checked_add(*debit));
    let all = all.collect::<Option<Vec<_>>>().ok_or_else(fail)?;
    let reserved = crate::daily_stage::reserve_inputs(rules, building, estate, &all)?;
    crate::to_order::without(&building.stock, &reserved.stock)
}

/// What `method` may take of the building's free stock: all of it, or for one that burns only what the homes leave, no more fuel
/// than is left for it and pays, plus tallow within its daily soap allowance (CK-809, CK-820).
pub(super) fn allowed_stock<'a>(
    rules: &Rules,
    prices: &[u64],
    method: &crate::Method,
    recipe: &crate::Recipe,
    spare: Option<&crate::state_records::fuel::SpareFuel>,
    spare_tallow: Option<&crate::state_records::fuel::SpareTallow>,
    available: &'a [u64],
) -> std::borrow::Cow<'a, [u64]> {
    match spare {
        Some(spare) if method.fuel_after_homes => crate::ledger_ops::within_spare_for(
            rules,
            spare,
            spare_tallow,
            method,
            recipe,
            prices,
            available,
        )
        .into(),
        _ => available.into(),
    }
}

/// Take a recipe's debits, in thousandths by good, out of the accounts of spare fuel and soap tallow.
pub(super) fn spend_fuel(
    spare: &mut Option<crate::state_records::fuel::SpareFuel>,
    spare_tallow: &mut Option<crate::state_records::fuel::SpareTallow>,
    method: &crate::Method,
    debits: &[u64],
) {
    for (good, &milli) in debits.iter().enumerate().filter(|(_, milli)| **milli > 0) {
        if let Some(spare) = spare.as_mut() {
            crate::ledger_ops::spend(spare, good, milli, method.fuel_after_homes);
        }
        crate::ledger_ops::spend_tallow(
            spare_tallow.as_mut(),
            good,
            milli,
            method.fuel_after_homes,
        );
    }
}

/// Read a stock-backed recipe's authored requirements without rational arithmetic.
///
/// # Errors
/// Returns an error for invalid coefficients or non-stock inputs.
pub fn requirements(
    rules: &Rules,
    method: &crate::Method,
    item: &crate::Recipe,
) -> Result<Vec<Requirement>, DataError> {
    let fail = || missing_data("production.recipe".into(), "invalid recipe input");
    let one = |input: &crate::RecipeInput, n: u64, d: u64| -> Result<Requirement, DataError> {
        if n == 0 || d == 0 {
            return Err(fail());
        }
        let (input, denominator) = match input {
            crate::RecipeInput::Good(id) => (
                Input::Good(
                    rules
                        .goods
                        .iter()
                        .position(|good| &good.id == id)
                        .ok_or_else(fail)?,
                ),
                u128::from(d),
            ),
            crate::RecipeInput::Class(id) => (
                Input::Class {
                    id: id.clone(),
                    quality: method.input_quality_pm.clone(),
                },
                u128::from(d) * 1000,
            ),
            _ => return Err(fail()),
        };
        Ok(Requirement {
            input,
            per_batch: Fraction::ratio(u128::from(n), denominator),
        })
    };
    let mut result = vec![one(&item.input, item.input_units, item.input_denominator)?];
    for extra in &item.extra_inputs {
        result.push(one(
            &extra.input,
            extra.quantity.numerator,
            extra.quantity.denominator,
        )?);
    }
    Ok(result)
}

fn members(
    rules: &Rules,
    prices: &[u64],
    input: &Input,
    home_fuels_only: bool,
) -> Result<Vec<(usize, Fraction)>, DataError> {
    let fail = || missing_data("production.recipe".into(), "invalid recipe members");
    match input {
        Input::Good(good) if *good < rules.goods.len() => Ok(vec![(*good, Fraction::integer(1))]),
        Input::Good(_) | Input::BuildingClass(_) => Err(fail()),
        Input::Class { id, quality } => {
            let mut order = crate::rules_data::class_ranking(rules, prices, id, quality, false)?;
            if home_fuels_only && id == "fuel" {
                order.retain(|&index| crate::rules_data::is_home_fuel(&rules.goods[index]));
            }
            Ok(order
                .into_iter()
                .map(|index| (index, measure(rules, input, index)))
                .collect())
        }
    }
}

/// How much one unit of a good counts for in a recipe's own measure of an input.
pub(super) fn measure(rules: &Rules, input: &Input, good: usize) -> Fraction {
    let Input::Class { id, quality } = input else {
        return Fraction::integer(1);
    };
    let good = &rules.goods[good];
    let potency =
        good.category_supplied(id, 1) * u128::from(quality.get(&good.id).copied().unwrap_or(1000));
    Fraction::ratio(potency, 1_000_000)
}

/// Plan a stock-backed recipe from exact daily work-days and morning inventory.
///
/// # Errors
/// Returns an error for invalid data or an inconsistent pooled allocation.
pub fn plan_recipe(
    rules: &Rules,
    prices: &[u64],
    method: &crate::Method,
    item: &crate::Recipe,
    available_milli: &[u64],
    work_days: &Fraction,
) -> Result<(Vec<Requirement>, Plan), DataError> {
    if item.work_milli == 0 {
        return Err(missing_data("production.recipe".into(), "zero recipe work"));
    }
    let inputs = requirements(rules, method, item)?;
    let limit = work_days.mul(&Fraction::ratio(1000, u128::from(item.work_milli)));
    let stock = available_milli
        .iter()
        .map(|&amount| Fraction::ratio(u128::from(amount), 1000))
        .collect::<Vec<_>>();
    let result = plan_with_stock_for(
        rules,
        prices,
        &stock,
        &inputs,
        &limit,
        method.fuel_after_homes,
    )?;
    Ok((inputs, result))
}

/// Plan against physical stock plus this method's own already-debited rounding excess.
#[expect(
    clippy::too_many_arguments,
    reason = "The planner needs stock, work and the method's saved rounding basis."
)]
pub(super) fn plan_recipe_prepaid(
    rules: &Rules,
    prices: &[u64],
    method: &crate::Method,
    item: &crate::Recipe,
    available_milli: &[u64],
    work_days: &Fraction,
    rounding: &crate::RecipeState,
    method_id: u32,
) -> Result<(Vec<Requirement>, Plan), DataError> {
    let fail = || missing_data("production.recipe".into(), "invalid prepaid input basis");
    if item.work_milli == 0 {
        return Err(fail());
    }
    let inputs = requirements(rules, method, item)?;
    let limit = work_days.mul(&Fraction::ratio(1000, u128::from(item.work_milli)));
    let mut stock = Vec::with_capacity(available_milli.len());
    for (good, &available) in available_milli.iter().enumerate() {
        // A method on spare fuel burns home fuels that pay alone; tallow keeps any credit for soap's named input (CK-809, CK-820).
        let barred = method.fuel_after_homes && rules.goods.get(good).is_some_and(|good_item| {
            if good_item.category_supplied("fuel", 1) == 0 {
                return false;
            }
            if !crate::rules_data::is_home_fuel(good_item) {
                return !matches!(&item.input, crate::RecipeInput::Good(id) if id == &good_item.id);
            }
            !crate::ledger_ops::fuel_margin_allows(rules, prices, method, item, good)
        });
        let credit = rounding
            .monthly_inputs
            .get(&method_id)
            .and_then(|goods| u32::try_from(good).ok().and_then(|id| goods.get(&id)))
            .filter(|_| !barred)
            .map_or_else(
                || Some(Fraction::integer(0)),
                crate::daily_rounding::MonthlyRound::prepaid,
            )
            .ok_or_else(fail)?;
        stock.push(
            Fraction::integer(u128::from(available))
                .add(&credit)
                .div(&Fraction::integer(1000)),
        );
    }
    let result = plan_with_stock_for(
        rules,
        prices,
        &stock,
        &inputs,
        &limit,
        method.fuel_after_homes,
    )?;
    Ok((inputs, result))
}

/// Plan ingredients from the day's available pantry and stock, using the same
/// price order and pooling as the monthly planner. Two ingredients may overlap;
/// a larger set must be disjoint.
///
/// # Errors
/// Returns an error for invalid dimensions, inputs or an inconsistent allocation.
pub fn plan(
    rules: &Rules,
    prices: &[u64],
    available_milli: &[u64],
    inputs: &[Requirement],
    work_limit: &Fraction,
) -> Result<Plan, DataError> {
    let stock = available_milli
        .iter()
        .map(|&amount| Fraction::ratio(u128::from(amount), 1000))
        .collect::<Vec<_>>();
    plan_with_stock_for(rules, prices, &stock, inputs, work_limit, false)
}

fn plan_with_stock_for(
    rules: &Rules,
    prices: &[u64],
    stock: &[Fraction],
    inputs: &[Requirement],
    work_limit: &Fraction,
    home_fuels_only: bool,
) -> Result<Plan, DataError> {
    let fail = || missing_data("production.recipe".into(), "invalid pooled recipe plan");
    let zero = Fraction::integer(0);
    if prices.len() != rules.goods.len()
        || stock.len() != rules.goods.len()
        || inputs.is_empty()
        || inputs
            .iter()
            .any(|input| input.per_batch.cmp(&zero) != Ordering::Greater)
    {
        return Err(fail());
    }
    let sources = inputs
        .iter()
        .map(|input| members(rules, prices, &input.input, home_fuels_only))
        .collect::<Result<Vec<_>, _>>()?;
    // The general three-input shipped recipe has disjoint fish, salt and fuel.
    // Retain the existing joint solver for the two-input overlap case.
    if sources.len() > 2
        && sources.iter().enumerate().any(|(index, source)| {
            sources[index + 1..].iter().any(|other| {
                source
                    .iter()
                    .any(|(good, _)| other.iter().any(|(candidate, _)| good == candidate))
            })
        })
    {
        return Err(fail());
    }
    let capacity = sources
        .iter()
        .map(|source| {
            source.iter().fold(zero.clone(), |sum, (good, value)| {
                sum.add(&stock[*good].mul(value))
            })
        })
        .collect::<Vec<_>>();
    let mut limit = work_limit.clone();
    for (amount, input) in capacity.iter().zip(inputs) {
        limit = limit.min(&amount.div(&input.per_batch));
    }
    if inputs.len() == 2 && limit.cmp(&zero) == Ordering::Greater {
        let mut second_value = vec![zero.clone(); stock.len()];
        for (good, value) in &sources[1] {
            second_value[*good] = value.clone();
        }
        let (mut prior_a, mut prior_b, mut feasible) = (zero.clone(), zero.clone(), zero.clone());
        for (good, value_a) in &sources[0] {
            if stock[*good] == zero {
                continue;
            }
            let value_b = &second_value[*good];
            let low = prior_a.div(&inputs[0].per_batch);
            if low.cmp(&limit) == Ordering::Greater {
                break;
            }
            let high = prior_a
                .add(&stock[*good].mul(value_a))
                .div(&inputs[0].per_batch);
            let numerator = capacity[1]
                .sub(&prior_b)
                .ok_or_else(fail)?
                .add(&prior_a.mul(value_b).div(value_a));
            let denominator = inputs[1]
                .per_batch
                .add(&inputs[0].per_batch.mul(value_b).div(value_a));
            let candidate = limit.min(&high).min(&numerator.div(&denominator));
            if candidate.cmp(&low) != Ordering::Less
                && candidate.cmp(&feasible) == Ordering::Greater
            {
                feasible = candidate;
            }
            prior_a = prior_a.add(&stock[*good].mul(value_a));
            prior_b = prior_b.add(&stock[*good].mul(value_b));
        }
        limit = feasible;
    }
    let mut remaining = stock.to_vec();
    let mut physical = Vec::with_capacity(inputs.len());
    for (input, source) in inputs.iter().zip(&sources) {
        let mut need = limit.mul(&input.per_batch);
        let mut drawn = vec![zero.clone(); remaining.len()];
        for (good, value) in source {
            if need == zero {
                break;
            }
            let amount = remaining[*good].min(&need.div(value));
            remaining[*good] = remaining[*good].sub(&amount).ok_or_else(fail)?;
            need = need.sub(&amount.mul(value)).ok_or_else(fail)?;
            drawn[*good] = amount;
        }
        if need != zero {
            return Err(fail());
        }
        physical.push(drawn);
    }
    Ok(Plan {
        batches: limit,
        physical,
    })
}
