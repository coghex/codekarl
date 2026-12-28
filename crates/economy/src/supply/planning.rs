//! Annual supply plans, repair reservations, and spoilage-aware orders.

use super::{
    Alternative, Assignment, BigInt, Choice, DataError, ExactRatio, Input, Purpose, Rules,
    StockPlan, annual_targets_parts, assign, boat_purposes, group, missing_data, order, recipe,
};

pub(super) fn building_members(
    rules: &Rules,
    prices: &[u64],
    class: &str,
) -> Result<Vec<(usize, ExactRatio)>, DataError> {
    Ok(
        crate::building_condition::building_class_ranking(rules, prices, class)?
            .into_iter()
            .map(|index| {
                let supply = crate::building_condition::building_class_supply(
                    rules,
                    &rules.goods[index],
                    class,
                );
                (index, ExactRatio::from_unsigned(supply, 1000))
            })
            .collect(),
    )
}

/// Credit the backed repair reserve to its repair class before computing wants.
/// The supplied building is an inventory view whose reserved stock was already
/// removed; `physical` retains the saved reserve and intent.
pub(crate) fn credit_repair_reserve(
    rules: &Rules,
    view: &mut crate::BuildingState,
    physical: &crate::BuildingState,
) -> Result<(), DataError> {
    let Some(intent) = &mut view.condition.repair_intent else {
        return Ok(());
    };
    let Some(goods) = physical
        .condition
        .repair_reserve
        .get(&crate::building_condition::RepairSource::Building)
    else {
        return Ok(());
    };
    for (&index, lot) in goods {
        let good = rules
            .goods
            .get(
                usize::try_from(index)
                    .map_err(|_| missing_data("supply.repair".into(), "good index overflow"))?,
            )
            .ok_or_else(|| missing_data("supply.repair".into(), "unknown reserved good"))?;
        for (class, target) in &mut intent.remaining_materials {
            let supply = crate::building_condition::building_class_supply(rules, good, class);
            if supply == 0 {
                continue;
            }
            let credit =
                ExactRatio::new(BigInt::from(lot.reserved_milli) * supply, 1_000_000.into());
            target.0 = (target.0.clone() - credit).max(ExactRatio::default());
        }
    }
    Ok(())
}

pub(super) fn repair_daily_use(
    amount: &ExactRatio,
    condition: &crate::building_condition::StructuralCondition,
    intent: &crate::building_condition::RepairIntent,
) -> Option<ExactRatio> {
    let gap = ExactRatio::from(intent.target)
        - ExactRatio::from(condition.value)
        - &condition.recovery_carry;
    if gap <= ExactRatio::ZERO {
        return None;
    }
    Some(amount * gap.clone().min(ExactRatio::from(6_000)) / gap / BigInt::from(30))
}

/// Plan an already-unlocked order view with the physical repair reservation credited first.
pub(crate) fn plan_order_view_with_reserve(
    rules: &Rules,
    view: &crate::BuildingState,
    physical: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<StockPlan, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == view.kind)
        .ok_or_else(|| missing_data("supply.repair".into(), "unknown building"))?;
    let (targets, recipe_count) = order_purposes(rules, definition, view, physical, year, prices)?;
    let groups = group::groups(rules, definition, view, year, prices)?;
    grouped_plan(rules, view, prices, &targets, &groups, recipe_count)
}

/// What upkeep and repairs take of the order view's stock, and still lack, when everything it holds serves them first (CK-658).
///
/// The planner gives stock to the recipes first, so a building that also works with a repair good would lack it for repairs until
/// its whole year of work was in store.
pub(crate) fn repairs_first(
    rules: &Rules,
    view: &crate::BuildingState,
    physical: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<StockPlan, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == view.kind)
        .ok_or_else(|| missing_data("supply.repair".into(), "unknown building"))?;
    let (mut purposes, _) = order_purposes(rules, definition, view, physical, year, prices)?;
    purposes.retain(|purpose| matches!(purpose.input, Input::BuildingClass(_)));
    plan_stock(rules, view, prices, &purposes)
}

/// The purposes an order view buys for, recipes first, and how many of them are recipes.
fn order_purposes(
    rules: &Rules,
    definition: &crate::BuildingType,
    view: &crate::BuildingState,
    physical: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<(Vec<Purpose>, usize), DataError> {
    let (mut targets, upkeep) = annual_targets_parts(rules, definition, view, year, prices)?;
    let recipe_count = targets.len();
    targets.extend(upkeep);
    targets.extend(boat_purposes(rules, view)?);
    if let (Some(intent), Some(reserve)) = (
        physical.condition.repair_intent.as_ref(),
        physical
            .condition
            .repair_reserve
            .get(&crate::building_condition::RepairSource::Building),
    ) {
        for purpose in &mut targets {
            let Input::BuildingClass(class) = &purpose.input else {
                continue;
            };
            if purpose.daily_use.is_none() {
                continue;
            }
            let Some(original) = intent.remaining_materials.get(class) else {
                continue;
            };
            purpose.daily_use = repair_daily_use(&original.0, &physical.condition, intent);
            for (&index, lot) in reserve {
                let index = usize::try_from(index)
                    .map_err(|_| missing_data("supply.repair".into(), "good index overflow"))?;
                let item = rules
                    .goods
                    .get(index)
                    .ok_or_else(|| missing_data("supply.repair".into(), "unknown reserved good"))?;
                if crate::building_condition::building_class_supply(rules, item, class) != 0 {
                    purpose.backed.insert(
                        index,
                        ExactRatio::from_signed(i128::from(lot.reserved_milli), 1_000),
                    );
                }
            }
        }
    }
    Ok((targets, recipe_count))
}

/// What a building has opened of each good, in units.
pub(super) fn opened_goods(
    rules: &Rules,
    building: &crate::BuildingState,
) -> Result<Vec<ExactRatio>, DataError> {
    let state = &building.recipe_state;
    let opened = rules.goods.iter().map(|good| {
        let whole = state.pantry_milli.get(&good.id).copied().unwrap_or(0);
        let fraction = recipe::fraction_value(state.pantry_fractions.get(&good.id))?;
        Ok((ExactRatio::from(whole) + fraction) / BigInt::from(1000))
    });
    opened.collect()
}

/// Assign annual purposes once, then form whole wants.
///
/// # Errors
/// Returns an error for inconsistent dimensions, invalid pantry data or overflow.
pub fn plan_stock(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    purposes: &[Purpose],
) -> Result<StockPlan, DataError> {
    if building.stock.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.plan".into(),
            "stock dimensions differ",
        ));
    }
    let mut stock = building.stock.clone();
    let mut pantry = opened_goods(rules, building)?;
    let assigned = assign(rules, prices, &mut stock, &mut pantry, purposes)?;
    let mut wants = vec![0_u64; rules.goods.len()];
    let mut choices = Vec::new();
    for (purpose, assignment) in purposes.iter().zip(assigned) {
        let lots = order_lots(rules, building, prices, purpose, &assignment)?;
        choices.extend(choice(rules, prices, purpose, assignment, &lots)?);
        for (good, units) in lots {
            wants[good] = wants[good]
                .checked_add(units)
                .ok_or_else(|| missing_data("supply.plan".into(), "want overflow"))?;
        }
    }
    let protected = building
        .stock
        .iter()
        .zip(stock)
        .map(|(&held, free)| held - free)
        .collect();
    Ok(StockPlan {
        protected,
        wants,
        choices,
    })
}

pub(super) fn grouped_plan(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    purposes: &[Purpose],
    groups: &[group::Group],
    recipe_count: usize,
) -> Result<StockPlan, DataError> {
    if groups.is_empty() {
        return plan_stock(rules, building, prices, purposes);
    }
    if building.stock.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.plan".into(),
            "stock dimensions differ",
        ));
    }
    let mut stock = building.stock.clone();
    let mut pantry = opened_goods(rules, building)?;
    let mut wants = vec![0_u64; rules.goods.len()];
    let mut choices = Vec::new();
    let mut adjustment = ExactRatio::ZERO;
    let mut index = 0;
    while index < purposes.len() {
        if let Some(group) = groups.iter().find(|group| group.start == index) {
            let result = group::plan(rules, building, prices, &mut stock, &mut pantry, group)?;
            for (want, extra) in wants.iter_mut().zip(result.wants) {
                *want = want
                    .checked_add(extra)
                    .ok_or_else(|| missing_data("supply.plan".into(), "want overflow"))?;
            }
            adjustment += result.container_delta;
            index = group.end;
            continue;
        }
        let mut purpose = purposes[index].clone();
        if index >= recipe_count
            && matches!(&purpose.input, Input::Class { id, .. } if id == "container")
        {
            purpose.target += &adjustment;
        }
        let assignment = assign(
            rules,
            prices,
            &mut stock,
            &mut pantry,
            std::slice::from_ref(&purpose),
        )?
        .remove(0);
        let lots = order_lots(rules, building, prices, &purpose, &assignment)?;
        choices.extend(choice(rules, prices, &purpose, assignment, &lots)?);
        for (good, units) in lots {
            wants[good] = wants[good]
                .checked_add(units)
                .ok_or_else(|| missing_data("supply.plan".into(), "want overflow"))?;
        }
        index += 1;
    }
    let protected = building
        .stock
        .iter()
        .zip(stock)
        .map(|(&held, free)| held - free)
        .collect();
    Ok(StockPlan {
        protected,
        wants,
        choices,
    })
}

/// The rate at which a good spoils in a building, and whether it keeps for less than a year there.
pub(super) fn keeping(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    good: usize,
) -> Result<(u32, bool), DataError> {
    let item = &rules.goods[good];
    let modifier = crate::spoilage::multiplier(&definition.spoil_pm, item)
        .map_err(|problem| missing_data("supply.spoilage".into(), &problem))?;
    let rate = crate::spoilage::effective_rate(item.spoil_ppm, modifier, building.condition.value)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "invalid effective rate"))?;
    let perishable = matches!(crate::spoilage::keep_days(rate), Some(Some(days)) if days < 366);
    Ok((rate, perishable))
}

/// What a purpose still lacks of a class whose members may each fill it, with the `lots` the plan's wants have for it (CK-802).
fn choice(
    rules: &Rules,
    prices: &[u64],
    purpose: &Purpose,
    assignment: Assignment,
    lots: &[(usize, u64)],
) -> Result<Option<Choice>, DataError> {
    if lots.is_empty() || !has_alternatives(rules, &purpose.input) {
        return Ok(None);
    }
    let members = group::members(rules, prices, &purpose.input)?
        .into_iter()
        .map(|(good, supply)| Alternative {
            good,
            supply,
            wanted: lots
                .iter()
                .filter(|&&(lot, _)| lot == good)
                .map(|&(_, units)| units)
                .sum(),
        })
        .collect();
    Ok(Some(Choice {
        need: assignment.shortfall,
        members,
    }))
}

/// Whether the data mark a purpose's class as one whose members may each fill it.
fn has_alternatives(rules: &Rules, input: &Input) -> bool {
    matches!(input, Input::Class { id, .. } if rules.goods_class.get(id).is_some_and(|class| class.alternatives))
}

/// How much of `good` fills a purpose by itself, where the data mark the class so, and no more than the purpose uses in the days a
/// good of less than a year keeps (CK-802).
pub(super) fn units_alone(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    prices: &[u64],
    good: usize,
    purpose: &Purpose,
) -> Result<u64, DataError> {
    if !has_alternatives(rules, &purpose.input) {
        return Ok(0);
    }
    let members = group::members(rules, prices, &purpose.input)?;
    let Some((_, supply)) = members.into_iter().find(|&(index, _)| index == good) else {
        return Ok(0);
    };
    let (rate, _) = keeping(rules, definition, building, good)?;
    let daily = purpose
        .daily_use
        .clone()
        .unwrap_or_else(|| &purpose.target / BigInt::from(365));
    crate::spoilage::member_allowance(&purpose.target, &daily, &ExactRatio::ZERO, &supply, rate)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "invalid class allowance"))
}

pub(super) fn order_lots(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    purpose: &Purpose,
    assignment: &Assignment,
) -> Result<Vec<(usize, u64)>, DataError> {
    let members: Vec<(usize, ExactRatio)> = match &purpose.input {
        Input::Class { .. } => group::members(rules, prices, &purpose.input)?,
        Input::BuildingClass(id) => building_members(rules, prices, id)?,
        Input::Good(_) => {
            return Ok(
                order_with_spoilage(rules, building, prices, purpose, assignment)?
                    .into_iter()
                    .collect(),
            );
        }
    };
    if !members
        .iter()
        .any(|&(good, _)| rules.goods[good].spoil_ppm != 0)
    {
        return Ok(order(rules, prices, &purpose.input, &assignment.shortfall)?
            .into_iter()
            .collect());
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "unknown building"))?;
    let zero = ExactRatio::ZERO;
    let mut specs = Vec::with_capacity(members.len());
    let mut perishable_held = zero.clone();
    for (good, supply) in members {
        let (rate, perishable) = keeping(rules, definition, building, good)?;
        if perishable {
            perishable_held += (ExactRatio::from(assignment.stock[good])
                + &assignment.pantry[good]
                + purpose.backed.get(&good).cloned().unwrap_or_default())
                * &supply;
        }
        specs.push((good, supply, rate, perishable));
    }
    if !specs.iter().any(|(_, _, _, perishable)| *perishable) {
        return Ok(order(rules, prices, &purpose.input, &assignment.shortfall)?
            .into_iter()
            .collect());
    }
    let daily = purpose
        .daily_use
        .clone()
        .unwrap_or_else(|| &purpose.target / BigInt::from(365));
    let mut room = assignment.shortfall.clone();
    let mut lots = Vec::new();
    for (good, supply, rate, perishable) in specs {
        if room == zero {
            break;
        }
        let units =
            crate::spoilage::member_allowance(&room, &daily, &perishable_held, &supply, rate)
                .ok_or_else(|| missing_data("supply.spoilage".into(), "invalid class allowance"))?;
        if units == 0 {
            continue;
        }
        let amount = &supply * BigInt::from(units);
        room = (room - &amount).max(zero.clone());
        if perishable {
            perishable_held += amount;
        }
        lots.push((good, units));
    }
    Ok(lots)
}

/// Bound direct annual input orders by the amount that keeps long enough.
pub(super) fn order_with_spoilage(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    purpose: &Purpose,
    assignment: &Assignment,
) -> Result<Option<(usize, u64)>, DataError> {
    let Input::Good(index) = &purpose.input else {
        return order(rules, prices, &purpose.input, &assignment.shortfall);
    };
    let index = *index;
    let good = rules
        .goods
        .get(index)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "unknown good"))?;
    if good.spoil_ppm == 0 {
        return order(rules, prices, &purpose.input, &assignment.shortfall);
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "unknown building"))?;
    let modifier = crate::spoilage::multiplier(&definition.spoil_pm, good)
        .map_err(|problem| missing_data("supply.spoilage".into(), &problem))?;
    let rate = crate::spoilage::effective_rate(good.spoil_ppm, modifier, building.condition.value)
        .ok_or_else(|| missing_data("supply.spoilage".into(), "invalid effective rate"))?;
    let held = ExactRatio::from(assignment.stock[index]) + &assignment.pantry[index];
    let daily = purpose
        .daily_use
        .clone()
        .unwrap_or_else(|| &purpose.target / BigInt::from(365));
    let units = crate::spoilage::member_allowance(
        &assignment.shortfall,
        &daily,
        &held,
        &ExactRatio::ONE,
        rate,
    )
    .ok_or_else(|| missing_data("supply.spoilage".into(), "invalid target or allowance"))?;
    Ok((units != 0).then_some((index, units)))
}
