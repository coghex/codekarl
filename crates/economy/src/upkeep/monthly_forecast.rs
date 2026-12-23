//! Reserve protection and monthly projected upkeep and gear allocation.

use super::{
    Allocation, BigInt, BuildingState, DataError, ExactRatio, Need, ProductionToolRequest, Rules,
    allocate_building, allocate_building_production_tools, is_negative, level_factors,
    missing_data, zero_rational,
};

/// Remove survival and repair holds from a disposable forecast copy.
/// Survival takes unearmarked whole stock first; any later shortfall displaces
/// earmarks, just as the live draw does. Opened repair pantry remains protected.
pub(crate) fn protect_forecast_reserves(
    rules: &Rules,
    building: &mut BuildingState,
    survival: &[u64],
) -> Result<(), DataError> {
    let fail = || missing_data("upkeep.forecast".into(), "invalid forecast reservation");
    if survival.len() != rules.goods.len() || building.stock.len() != rules.goods.len() {
        return Err(fail());
    }
    let lots = building
        .condition
        .repair_reserve
        .get(&crate::building_condition::RepairSource::Building)
        .cloned()
        .unwrap_or_default();
    if building
        .storehouse_accounts
        .as_ref()
        .is_some_and(|accounts| accounts.communal.len() != rules.goods.len())
        || lots
            .keys()
            .any(|&good| usize::try_from(good).map_or(true, |index| index >= rules.goods.len()))
    {
        return Err(fail());
    }
    for (index, good) in rules.goods.iter().enumerate() {
        let key = u32::try_from(index).map_err(|_| fail())?;
        let lot = lots.get(&key);
        let physical = building
            .storehouse_accounts
            .as_ref()
            .map_or(building.stock[index], |accounts| accounts.communal[index]);
        let remaining = physical.checked_sub(survival[index]).ok_or_else(fail)?;
        let held = lot.map_or(0, |lot| lot.earmarked_units.min(remaining));
        let excluded = survival[index].checked_add(held).ok_or_else(fail)?;
        if excluded > 0 && crate::is_craft_workshop(&building.kind) {
            // It stays in the store, so it still takes room there (CK-657).
            let room = building.recipe_state.held_room.entry(key).or_default();
            *room = room.checked_add(excluded).ok_or_else(fail)?;
        }
        building.stock[index] = building.stock[index]
            .checked_sub(excluded)
            .ok_or_else(fail)?;
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.communal[index] = accounts.communal[index]
                .checked_sub(excluded)
                .ok_or_else(fail)?;
        }
        let pantry = lot.map_or(0, |lot| lot.pantry_milli);
        if pantry > 0 {
            let entry = building
                .recipe_state
                .pantry_milli
                .get_mut(&good.id)
                .ok_or_else(fail)?;
            *entry = entry.checked_sub(pantry).ok_or_else(fail)?;
        }
        if let Some(made) = building.monthly_make.get_mut(&key) {
            *made = (*made).min(remaining - held);
        }
    }
    building.condition.repair_reserve.clear();
    Ok(())
}

/// One month's projected output factors and physically opened input costs.
pub(crate) struct ForecastMonthUpkeep {
    pub(crate) factors: Vec<ExactRatio>,
    /// The part of each factor that the level's tools make.
    pub(crate) tools: Vec<ExactRatio>,
    pub(crate) costs: Vec<ExactRatio>,
}

impl ForecastMonthUpkeep {
    /// Leave the tools out of the factors, when the work has been slowed to them already (CK-657).
    pub(crate) fn without_tools(&mut self) {
        for (factor, tool) in self.factors.iter_mut().zip(&self.tools) {
            // A level without any tool factor does no work, so its factor reduces nothing.
            if *tool != ExactRatio::ZERO {
                *factor = &*factor / tool;
            }
        }
    }
}

// Forecasts cannot consume the goods and pantry fractions reserved for repair.
fn forecast_gear(
    rules: &Rules,
    prices: &[u64],
    building: &mut BuildingState,
    needs: &[Need],
) -> Result<Vec<Allocation>, DataError> {
    let fail = || missing_data("upkeep.forecast".into(), "invalid repair hold");
    let mut reserved = vec![0; rules.goods.len()];
    let mut pantry = vec![0; rules.goods.len()];
    if let Some(lots) = building
        .condition
        .repair_reserve
        .get(&crate::building_condition::RepairSource::Building)
    {
        for (&good, lot) in lots {
            let index = usize::try_from(good).map_err(|_| fail())?;
            *reserved.get_mut(index).ok_or_else(fail)? = lot.earmarked_units;
            *pantry.get_mut(index).ok_or_else(fail)? = lot.pantry_milli;
        }
    }
    for (good, &held) in pantry.iter().enumerate().filter(|(_, held)| **held > 0) {
        let entry = building
            .recipe_state
            .pantry_milli
            .get_mut(&rules.goods[good].id)
            .ok_or_else(fail)?;
        *entry = entry.checked_sub(held).ok_or_else(fail)?;
    }
    let allocated = allocate_building(rules, prices, building, &reserved, needs)?;
    for (good, held) in pantry.into_iter().enumerate().filter(|(_, held)| *held > 0) {
        let entry = building
            .recipe_state
            .pantry_milli
            .entry(rules.goods[good].id.clone())
            .or_default();
        *entry = entry.checked_add(held).ok_or_else(fail)?;
    }
    for (&good, made) in &mut building.monthly_make {
        let stock = *building
            .stock
            .get(usize::try_from(good).map_err(|_| fail())?)
            .ok_or_else(fail)?;
        *made = (*made).min(stock);
    }
    Ok(allocated)
}

/// Forecast the same shared production-tool choice used by the daily step.
/// Raw and reserved recipe values are measured before tool and condition factors.
///
/// # Errors
/// Rejects inconsistent needs, holds, values or stock without changing the building.
pub(crate) fn forecast_month_upkeep(
    rules: &Rules,
    prices: &[u64],
    building: &mut BuildingState,
    needs: &[Need],
    gross_by_level: &[ExactRatio],
) -> Result<ForecastMonthUpkeep, DataError> {
    validate_month_upkeep(rules, prices, building, gross_by_level)?;
    let mut staged = building.clone();
    let result = apply_month_upkeep(rules, prices, &mut staged, needs, gross_by_level)?;
    *building = staged;
    Ok(result)
}

/// Forecast directly on a disposable building already owned by a switching projection.
///
/// # Errors
/// Rejects the same invalid allocation as the atomic entry. Once validation passes,
/// the building may be partially changed on error; the caller must discard it.
pub(crate) fn forecast_month_upkeep_disposable(
    rules: &Rules,
    prices: &[u64],
    building: &mut BuildingState,
    needs: &[Need],
    gross_by_level: &[ExactRatio],
) -> Result<ForecastMonthUpkeep, DataError> {
    validate_month_upkeep(rules, prices, building, gross_by_level)?;
    apply_month_upkeep(rules, prices, building, needs, gross_by_level)
}

fn validate_month_upkeep(
    rules: &Rules,
    prices: &[u64],
    building: &BuildingState,
    gross_by_level: &[ExactRatio],
) -> Result<(), DataError> {
    let fail = || missing_data("upkeep.forecast".into(), "invalid monthly allocation");
    let levels = building.level_records.len();
    if gross_by_level.len() != levels
        || prices.len() != rules.goods.len()
        || gross_by_level.iter().any(is_negative)
    {
        return Err(fail());
    }
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "The monthly forecast settles gear, shared tools and containers in order."
)]
fn apply_month_upkeep(
    rules: &Rules,
    prices: &[u64],
    building: &mut BuildingState,
    needs: &[Need],
    gross_by_level: &[ExactRatio],
) -> Result<ForecastMonthUpkeep, DataError> {
    let fail = || missing_data("upkeep.forecast".into(), "invalid monthly allocation");
    let levels = building.level_records.len();
    // This disposable monthly projection does not simulate spoilage; its input
    // stock may already have been consumed by the projected recipe pass.
    building.recipe_state.stock_spoilage = crate::spoilage::Ages::default();
    building.recipe_state.communal_spoilage = crate::spoilage::Ages::default();
    building.recipe_state.pantry_spoilage = crate::spoilage::Ages::default();
    let mut tools = vec![0_u64; levels];
    let mut cordage = Vec::new();
    let mut containers = Vec::new();
    for need in needs {
        if need.level >= levels || is_negative(&need.amount) {
            return Err(fail());
        }
        match need.class.as_str() {
            "tools" => {
                let milli = &need.amount * ExactRatio::from(1000);
                if !milli.is_integer() {
                    return Err(fail());
                }
                let amount = u64::try_from(milli.to_integer()).map_err(|_| fail())?;
                tools[need.level] = tools[need.level].checked_add(amount).ok_or_else(fail)?;
            }
            "cordage" => cordage.push(need.clone()),
            "container" => containers.push(need.clone()),
            _ => return Err(fail()),
        }
    }
    let cordage_alloc = forecast_gear(rules, prices, building, &cordage)?;
    let cordage_factors = level_factors(levels, &cordage, &cordage_alloc)?;
    let condition = ExactRatio::new(building.condition.value.min(60_000).into(), 60_000.into());
    let output = gross_by_level
        .iter()
        .zip(&cordage_factors)
        .fold(zero_rational(), |sum, (gross, factor)| {
            sum + gross * factor * &condition
        });
    let zero = vec![0; rules.goods.len()];
    let mut locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    if let Some(lots) = building
        .condition
        .repair_reserve
        .get(&crate::building_condition::RepairSource::Building)
    {
        for (&good, lot) in lots {
            let index = usize::try_from(good).map_err(|_| fail())?;
            if index >= building.stock.len()
                || building
                    .storehouse_accounts
                    .as_ref()
                    .is_some_and(|accounts| index >= accounts.communal.len())
            {
                return Err(fail());
            }
            let physical = building
                .storehouse_accounts
                .as_ref()
                .map_or(building.stock[index], |accounts| accounts.communal[index]);
            let made = building.monthly_make.get(&good).copied().unwrap_or(0);
            locks[index] =
                crate::daily_production::split_hold(physical, made, 0, 0, lot.earmarked_units)
                    .ok_or_else(fail)?;
        }
    }
    let tool_alloc = allocate_building_production_tools(
        rules,
        building,
        &ProductionToolRequest {
            prices,
            reserved: &zero,
            reserved_pantry: &zero,
            locks: &locks,
            needs_milli: &tools,
            output_value_milli: &output,
        },
    )?;
    let container_alloc = forecast_gear(rules, prices, building, &containers)?;
    let container_factors = level_factors(levels, &containers, &container_alloc)?;
    let mut costs = vec![zero_rational(); levels];
    for (need, allocation) in cordage
        .iter()
        .zip(&cordage_alloc)
        .chain(containers.iter().zip(&container_alloc))
    {
        for (&count, &price) in allocation.opened.iter().zip(prices) {
            costs[need.level] += BigInt::from(count) * BigInt::from(price);
        }
    }
    let total = tools
        .iter()
        .try_fold(0_u64, |sum, &need| sum.checked_add(need))
        .ok_or_else(fail)?;
    if total != 0 {
        let value = tool_alloc
            .opened
            .iter()
            .zip(prices)
            .fold(BigInt::from(0), |sum, (&count, &price)| {
                sum + BigInt::from(count) * BigInt::from(price)
            });
        for (cost, &need) in costs.iter_mut().zip(&tools) {
            *cost += ExactRatio::new(&value * BigInt::from(need), total.into());
        }
    }
    let factors = cordage_factors
        .into_iter()
        .zip(container_factors)
        .zip(&tool_alloc.levels)
        .map(|((cordage, container), tool)| cordage.min(container) * &tool.factor * &condition)
        .collect();
    Ok(ForecastMonthUpkeep {
        factors,
        tools: tool_alloc
            .levels
            .into_iter()
            .map(|tool| tool.factor)
            .collect(),
        costs,
    })
}
