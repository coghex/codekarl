//! Daily tool draw debits, factor completion, and daily schedule updates.

use super::{
    BuildingState, BuildingType, DailyAllocation, DailyNeed, DataError, ExactRatio, JobPool, Rules,
    missing_data,
};

pub(super) fn debit_daily_draws(
    rules: &Rules,
    building: &mut BuildingState,
    reserved_pantry_milli: &[u64],
    available: &[u64],
    effective_locks: &[crate::daily_production::HoldSplit],
    used: &[u64],
) -> Result<Vec<u64>, DataError> {
    let fail = || missing_data("upkeep.daily".into(), "invalid building inventory");
    let count = rules.goods.len();
    if used.len() != count
        || available.len() != count
        || effective_locks.len() != count
        || reserved_pantry_milli.len() != count
        || used.iter().zip(available).any(|(&used, &free)| used > free)
    {
        return Err(fail());
    }
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |a| &a.communal);
    let mut opened = vec![0_u64; count];
    let mut remaining_pantry = Vec::with_capacity(count);
    for (good, item) in rules.goods.iter().enumerate() {
        let used = used[good];
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&item.id)
            .copied()
            .unwrap_or(0);
        let held_pantry = reserved_pantry_milli[good]
            .checked_add(
                crate::building_condition::reserved_building_pantry(building, good)
                    .ok_or_else(fail)?,
            )
            .ok_or_else(fail)?;
        let from_pantry = pantry.checked_sub(held_pantry).ok_or_else(fail)?.min(used);
        let needed = used - from_pantry;
        opened[good] = needed.div_ceil(1000);
        let left =
            u128::from(pantry - from_pantry) + u128::from(opened[good]) * 1000 - u128::from(needed);
        remaining_pantry.push(u64::try_from(left).map_err(|_| fail())?);
        let id = u32::try_from(good).map_err(|_| fail())?;
        let made = building.monthly_make.get(&id).copied().unwrap_or(0);
        crate::daily_production::draw_unlocked(
            physical[good],
            made,
            effective_locks[good].old,
            effective_locks[good].made,
            opened[good],
            crate::daily_production::DrawSource::Ordinary,
        )
        .ok_or_else(fail)?;
        building.stock[good]
            .checked_sub(opened[good])
            .ok_or_else(fail)?;
    }
    for (good, item) in rules.goods.iter().enumerate() {
        let physical = building
            .storehouse_accounts
            .as_ref()
            .map_or(building.stock[good], |accounts| accounts.communal[good]);
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&item.id)
            .copied()
            .unwrap_or(0);
        let key = u32::try_from(good).map_err(|_| fail())?;
        let (stock_age, pantry_age) = crate::spoilage::building_pantry_transition(
            building, key, physical, pantry, opened[good], remaining_pantry[good],
        ).ok_or_else(|| {
            let stock_age = if building.storehouse_accounts.is_some() {
                building.recipe_state.communal_spoilage.get(key)
            } else {
                building.recipe_state.stock_spoilage.get(key)
            };
            let pantry_age = building.recipe_state.pantry_spoilage.get(key);
            missing_data(format!("upkeep.daily.{}", item.id), &format!("invalid age in {}: stock={physical} age={stock_age}, opened={}, pantry={pantry} age={pantry_age}, remaining={}", building.kind, opened[good], remaining_pantry[good]))
        })?;
        crate::daily_production::debit_building(
            building,
            good,
            opened[good],
            effective_locks[good],
            crate::daily_production::DrawSource::Ordinary,
        )
        .ok_or_else(fail)?;
        crate::spoilage::commit_building_pantry_transition(building, stock_age, pantry_age);
        if remaining_pantry[good] == 0 {
            building.recipe_state.pantry_milli.remove(&item.id);
        } else {
            building
                .recipe_state
                .pantry_milli
                .insert(item.id.clone(), remaining_pantry[good]);
        }
    }
    Ok(opened)
}

/// Fix each level's daily factor and save the tools basis for monthly shearing.
///
/// # Errors
/// Returns an error for inconsistent allocation rows, level indexes or tool totals.
pub fn finish_daily(
    definition: &BuildingType,
    building: &mut BuildingState,
    needs: &[DailyNeed],
    allocations: &[DailyAllocation],
) -> Result<Vec<u16>, DataError> {
    let fail = || missing_data("upkeep.daily".into(), "invalid level factor");
    if needs.len() != allocations.len() {
        return Err(fail());
    }
    let mut factors = vec![1000_u16; building.level_records.len()];
    let mut shearing = building
        .level_records
        .iter()
        .map(|record| record.shear_month.clone())
        .collect::<Vec<_>>();
    for (need, allocation) in needs.iter().zip(allocations) {
        let record = building.level_records.get(need.level).ok_or_else(fail)?;
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(fail)?;
        if record.paused
            || allocation.factor_pm < 800
            || allocation.factor_pm > 1000
            || allocation.supplied_micro > u128::from(need.milli) * 1000
        {
            return Err(fail());
        }
        factors[need.level] = factors[need.level].min(allocation.factor_pm);
        if need.class == "tools"
            && method
                .recipes
                .iter()
                .any(|recipe| matches!(recipe.input, crate::RecipeInput::Shear(_)))
        {
            shearing[need.level].add_day(need.milli, allocation.supplied_micro)?;
        }
    }
    for (record, value) in building.level_records.iter_mut().zip(shearing) {
        record.shear_month = value;
    }
    Ok(factors)
}

/// Advance the accepted year-to-date upkeep schedule with today's effective days.
///
/// # Errors
/// Returns an error for inconsistent levels, staffing, calendar or saved schedules.
pub fn schedule_daily(
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[u64],
    year_days: u64,
) -> Result<Vec<DailyNeed>, DataError> {
    if year_days == 0 {
        return Err(missing_data("upkeep.year".into(), "invalid year"));
    }
    // Buildings without methods have no per-method levels or level upkeep.
    if definition.methods.is_empty() {
        return Ok(Vec::new());
    }
    let effective =
        crate::daily_production::level_staffed_micro(definition, building, pools, staffed)?;
    let mut needs = Vec::new();
    for (index, (record, days)) in building.level_records.iter_mut().zip(effective).enumerate() {
        if record.paused {
            continue;
        }
        record.add_boat_day(&ExactRatio::from_unsigned(days.into(), 1_000_000));
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("upkeep.level".into(), "unknown method"))?;
        let workers = record
            .all_places(method)
            .ok_or_else(|| missing_data("upkeep.level".into(), "worker count overflow"))?;
        if workers == 0 {
            continue;
        }
        for class in ["tools", "cordage"] {
            let gear = method.gear_annual_milli.get(class).copied().unwrap_or(0);
            let worker_tools = if class == "tools" {
                workers
                    .checked_mul(method.worker_tools_milli)
                    .ok_or_else(|| missing_data("upkeep.level".into(), "annual need overflow"))?
            } else {
                0
            };
            let annual_thousandths = u128::from(gear)
                .checked_mul(1000)
                .and_then(|n| {
                    n.checked_add(u128::from(worker_tools) * u128::from(record.ore_factor_pm))
                })
                .ok_or_else(|| missing_data("upkeep.level".into(), "annual need overflow"))?;
            if annual_thousandths == 0 {
                continue;
            }
            let year = record.upkeep_year.entry(class.to_owned()).or_default();
            year.add_day_micro(days)?;
            let milli = year.schedule_weighted(annual_thousandths, workers, year_days)?;
            if milli > 0 {
                needs.push(DailyNeed {
                    level: index,
                    class: class.to_owned(),
                    milli,
                    own_supply_micro: 0,
                });
            }
        }
    }
    Ok(needs)
}

/// Advance the same year-to-date schedule with exact remaining work after repair.
///
/// # Errors
/// Rejects inconsistent levels, staffing, calendar or saved schedules.
pub fn schedule_daily_exact(
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    year_days: u64,
) -> Result<Vec<DailyNeed>, DataError> {
    let fail = || missing_data("upkeep.year".into(), "invalid exact daily schedule");
    if year_days == 0 {
        return Err(fail());
    }
    if definition.methods.is_empty() {
        return Ok(Vec::new());
    }
    let effective =
        crate::daily_production::level_staffed_exact(definition, building, pools, staffed)?;
    let mut needs = Vec::new();
    for (index, (record, days)) in building.level_records.iter_mut().zip(effective).enumerate() {
        if record.paused {
            continue;
        }
        record.add_boat_day(&days);
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(fail)?;
        let workers = record.all_places(method).ok_or_else(fail)?;
        if workers == 0 {
            continue;
        }
        for class in ["tools", "cordage"] {
            let gear = method.gear_annual_milli.get(class).copied().unwrap_or(0);
            let worker_tools = if class == "tools" {
                workers
                    .checked_mul(method.worker_tools_milli)
                    .ok_or_else(fail)?
            } else {
                0
            };
            let annual_thousandths = u128::from(gear)
                .checked_mul(1000)
                .and_then(|n| {
                    n.checked_add(u128::from(worker_tools) * u128::from(record.ore_factor_pm))
                })
                .ok_or_else(fail)?;
            if annual_thousandths == 0 {
                continue;
            }
            let year = record.upkeep_year.entry(class.to_owned()).or_default();
            year.add_day_exact(&days)?;
            let milli = year.schedule_weighted(annual_thousandths, workers, year_days)?;
            if milli > 0 {
                needs.push(DailyNeed {
                    level: index,
                    class: class.to_owned(),
                    milli,
                    own_supply_micro: 0,
                });
            }
        }
    }
    Ok(needs)
}

/// Whether the work of a level wears tools at all. A day's or a month's wear can still round to nothing.
pub(crate) fn wears_tools(method: &crate::Method, record: &crate::LevelRecord) -> bool {
    let gear = method.gear_annual_milli.get("tools").copied().unwrap_or(0);
    let workers = record.all_places(method).unwrap_or(0);
    workers > 0 && (gear > 0 || (method.worker_tools_milli > 0 && record.ore_factor_pm > 0))
}

/// Preview today's scheduled tool milliunits per level without advancing the year.
/// The actual daily schedule advances once when the raw stage settles.
///
/// # Errors
/// Rejects inconsistent work, levels, year or saved schedule.
pub fn preview_daily_tool_needs(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    year_days: u64,
) -> Result<Vec<u64>, DataError> {
    let fail = || missing_data("upkeep.year".into(), "invalid preview of daily tools");
    if year_days == 0 {
        return Err(fail());
    }
    let effective =
        crate::daily_production::level_staffed_exact(definition, building, pools, staffed)?;
    building
        .level_records
        .iter()
        .zip(effective)
        .map(|(record, days)| {
            if record.paused {
                return Ok(0);
            }
            let method = definition
                .methods
                .get(record.method as usize)
                .ok_or_else(fail)?;
            let workers = record.all_places(method).ok_or_else(fail)?;
            if workers == 0 {
                return Ok(0);
            }
            let gear = method.gear_annual_milli.get("tools").copied().unwrap_or(0);
            let annual = u128::from(gear)
                .checked_mul(1000)
                .and_then(|n| {
                    n.checked_add(
                        u128::from(workers)
                            * u128::from(method.worker_tools_milli)
                            * u128::from(record.ore_factor_pm),
                    )
                })
                .ok_or_else(fail)?;
            if annual == 0 {
                return Ok(0);
            }
            let mut year = record.upkeep_year.get("tools").cloned().unwrap_or_default();
            year.add_day_exact(&days)?;
            year.schedule_weighted(annual, workers, year_days)
        })
        .collect()
}
