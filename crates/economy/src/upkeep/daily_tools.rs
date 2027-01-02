//! Daily upkeep need records, production-tool class draws, and building daily allocation.

use super::{
    BTreeMap, BigInt, BuildingState, BuildingType, DataError, ExactRatio, Rules, debit_daily_draws,
    missing_data,
};

/// A level's nominal need, in units of its upkeep class.
#[derive(Clone, Debug)]
pub struct Need {
    /// Index in the building's level-record order.
    pub level: usize,
    /// `tools`, `container` or `cordage`.
    pub class: String,
    /// Need before any output is reduced by shortages.
    pub amount: ExactRatio,
}

/// A whole-milliunit tools or gear need scheduled for one level today.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyNeed {
    /// Index of the level in the building's ordered records.
    pub level: usize,
    /// The upkeep class (`tools` or `cordage`).
    pub class: String,
    /// Today's scheduled need, in thousandths of a class unit.
    pub milli: u64,
    /// Exact class supply from this level's own nominal output, in thousandths of a milliunit.
    pub own_supply_micro: u128,
}

/// Today's whole-milliunit debits and the resulting factor for one need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyAllocation {
    /// Physical thousandths consumed, in goods order.
    pub drawn_milli: Vec<u64>,
    /// Exact supplied class milliunits, in thousandths of a milliunit.
    pub supplied_micro: u128,
    /// Output factor in per-mille, bounded below at 800.
    pub factor_pm: u16,
}

/// Apply forestry's own nominal hardwood before drawing tools from stock.
/// Returns physical milliunits used by each level, and adds their exact class supply to its need.
///
/// # Errors
/// Returns an error for invalid levels, class data or arithmetic overflow.
pub fn forestry_own_wood_daily(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    nominal_milli: &[Vec<u64>],
    needs: &mut [DailyNeed],
) -> Result<Vec<Vec<u64>>, DataError> {
    let fail = || missing_data("upkeep.forestry".into(), "invalid daily own output");
    if nominal_milli.len() != building.level_records.len()
        || nominal_milli
            .iter()
            .any(|row| row.len() != rules.goods.len())
    {
        return Err(fail());
    }
    let mut used = vec![vec![0_u64; rules.goods.len()]; nominal_milli.len()];
    let mut next = needs.to_vec();
    for need in next.iter_mut().filter(|need| need.class == "tools") {
        let record = building.level_records.get(need.level).ok_or_else(fail)?;
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(fail)?;
        if record.paused {
            continue;
        }
        for good in crate::tools_goods(rules, method) {
            let remaining = u128::from(need.milli)
                .checked_mul(1000)
                .and_then(|total| total.checked_sub(need.own_supply_micro))
                .ok_or_else(fail)?;
            if remaining == 0 {
                break;
            }
            let quality = rules.tools_supply(good);
            let available = nominal_milli[need.level][good]
                .checked_sub(used[need.level][good])
                .ok_or_else(fail)?;
            let take = u64::try_from(u128::from(available).min(remaining.div_ceil(quality)))
                .map_err(|_| fail())?;
            let supplied = u128::from(take)
                .checked_mul(quality)
                .ok_or_else(fail)?
                .min(remaining);
            used[need.level][good] = used[need.level][good].checked_add(take).ok_or_else(fail)?;
            need.own_supply_micro = need
                .own_supply_micro
                .checked_add(supplied)
                .ok_or_else(fail)?;
        }
    }
    needs.clone_from_slice(&next);
    Ok(used)
}

/// Allocate daily worker and crew needs from unreserved milliunits.
/// Needs are processed by class and then level, with the accepted cheapest-good ranking.
///
/// # Errors
/// Returns an error for invalid dimensions, an unknown class or arithmetic overflow.
pub fn allocate_daily(
    rules: &Rules,
    prices: &[u64],
    available_milli: &mut [u64],
    needs: &[DailyNeed],
) -> Result<Vec<DailyAllocation>, DataError> {
    let fail = || missing_data("upkeep.daily".into(), "invalid daily allocation");
    if available_milli.len() != rules.goods.len() || prices.len() != rules.goods.len() {
        return Err(fail());
    }
    let priority = |class: &str| match class {
        "tools" => Some(0),
        "cordage" => Some(1),
        "container" => Some(2),
        _ => None,
    };
    if needs.iter().any(|need| priority(&need.class).is_none()) {
        return Err(fail());
    }
    let mut order = (0..needs.len()).collect::<Vec<_>>();
    order.sort_by_key(|&i| (priority(&needs[i].class), needs[i].level));
    let mut stock = available_milli.to_vec();
    let mut result = vec![
        DailyAllocation {
            drawn_milli: vec![0; rules.goods.len()],
            supplied_micro: 0,
            factor_pm: 1000
        };
        needs.len()
    ];
    for index in order {
        let need = &needs[index];
        let wanted = u128::from(need.milli) * 1000;
        if need.own_supply_micro > wanted {
            return Err(fail());
        }
        if wanted == 0 {
            continue;
        }
        let ranking =
            crate::rules_data::class_ranking(rules, prices, &need.class, &BTreeMap::new(), false)?;
        let mut left = wanted.checked_sub(need.own_supply_micro).ok_or_else(fail)?;
        for good in ranking {
            if left == 0 {
                break;
            }
            let supply = rules.goods[good].category_supplied(&need.class, 1);
            if supply == 0 {
                return Err(fail());
            }
            let amount = u128::from(stock[good]).min(left.div_ceil(supply));
            let amount = u64::try_from(amount).map_err(|_| fail())?;
            let supplied = u128::from(amount)
                .checked_mul(supply)
                .ok_or_else(fail)?
                .min(left);
            stock[good] -= amount;
            result[index].drawn_milli[good] = amount;
            left -= supplied;
        }
        let supplied = wanted - left;
        result[index].supplied_micro = supplied;
        result[index].factor_pm =
            u16::try_from((supplied * 1000 / wanted).max(800)).map_err(|_| fail())?;
    }
    available_milli.copy_from_slice(&stock);
    Ok(result)
}

/// Read the pantry and whole-stock milliunits available to production tools.
/// Recipe reservations, repair backing and estate locks are excluded.
///
/// # Errors
/// Returns an error for inconsistent inventory, locks, reservations or arithmetic.
pub fn production_tool_inventory(
    rules: &Rules,
    building: &BuildingState,
    reserved: &[u64],
    reserved_pantry_milli: &[u64],
    locks: &[crate::daily_production::HoldSplit],
) -> Result<Vec<u64>, DataError> {
    production_tool_snapshot(rules, building, reserved, reserved_pantry_milli, locks)
        .map(|(available, _)| available)
}

/// Read the exact class-milliunits in one available inventory snapshot.
/// This is a single-class capacity: alternatives that share a physical good
/// must still be checked together against the same inventory before debit.
///
/// # Errors
/// Rejects mismatched inventories, prices or invalid class data.
pub fn production_class_capacity(
    rules: &Rules,
    prices: &[u64],
    available_milli: &[u64],
    class: &str,
) -> Result<ExactRatio, DataError> {
    let fail = || missing_data("upkeep.daily".into(), "invalid production class inventory");
    if available_milli.len() != rules.goods.len() || prices.len() != rules.goods.len() {
        return Err(fail());
    }
    let mut total = ExactRatio::default();
    let _ = rules.for_each_building_class_member::<()>(class, |index, quality| {
        let available = available_milli[index];
        if available != 0 {
            total += ExactRatio::from_unsigned(u128::from(available) * quality, 1000);
        }
        Ok(())
    });
    Ok(total)
}

/// A ranked physical draw from one production-tool class, in milliunits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionClassDraw {
    /// Physical good milliunits taken in rules order.
    pub drawn_milli: Vec<u64>,
    /// Class milliunits supplied, capped at the requested amount.
    pub supplied: ExactRatio,
    /// Value of physical goods drawn at opening prices, in milli-value.
    pub cost_milli: ExactRatio,
}

/// Plan one ranked class draw without changing the shared physical inventory.
/// A later class must plan against the inventory left after this draw; the
/// combined vector can then be committed atomically.
///
/// # Errors
/// Rejects invalid inventory, prices, class data or a negative request.
pub fn plan_production_class_draw(
    rules: &Rules,
    prices: &[u64],
    available_milli: &[u64],
    class: &str,
    wanted: &ExactRatio,
) -> Result<ProductionClassDraw, DataError> {
    let fail = || missing_data("upkeep.daily".into(), "invalid production class draw");
    if available_milli.len() != rules.goods.len()
        || prices.len() != rules.goods.len()
        || wanted < &ExactRatio::default()
    {
        return Err(fail());
    }
    if wanted == &ExactRatio::default() {
        return Ok(ProductionClassDraw {
            drawn_milli: vec![0; rules.goods.len()],
            supplied: ExactRatio::default(),
            cost_milli: ExactRatio::default(),
        });
    }
    let ranking = crate::building_condition::building_class_ranking(rules, prices, class)?;
    let mut remaining = wanted.clone();
    let mut drawn = vec![0; rules.goods.len()];
    let mut cost = ExactRatio::default();
    for good in ranking {
        if remaining == ExactRatio::default() {
            break;
        }
        let quality = crate::building_condition::building_class_supply(
            rules,
            rules.goods.get(good).ok_or_else(fail)?,
            class,
        );
        if quality == 0 {
            return Err(fail());
        }
        let needed = (&remaining * ExactRatio::from(1000) / BigInt::from(quality))
            .ceil()
            .to_integer();
        let take = if needed > BigInt::from(available_milli[good]) {
            available_milli[good]
        } else {
            u64::try_from(needed).map_err(|_| fail())?
        };
        drawn[good] = take;
        let contributed = ExactRatio::new(BigInt::from(take) * quality, 1000.into());
        remaining -= remaining.clone().min(contributed);
        cost += ExactRatio::new(BigInt::from(take) * prices[good], 1000.into());
    }
    Ok(ProductionClassDraw {
        drawn_milli: drawn,
        supplied: wanted - remaining,
        cost_milli: cost,
    })
}

/// Frozen daily tool demand, stock reservations and nominal output value.
#[derive(Clone, Copy)]
pub struct ProductionToolRequest<'a> {
    /// Opening prices, in rules good order.
    pub prices: &'a [u64],
    /// Recipe-reserved whole stock, in rules good order.
    pub reserved: &'a [u64],
    /// Recipe-reserved pantry milliunits, in rules good order.
    pub reserved_pantry: &'a [u64],
    /// Estate and repair whole-stock holds, in rules good order.
    pub locks: &'a [crate::daily_production::HoldSplit],
    /// Today's scheduled milliunits, in level-record order.
    pub needs_milli: &'a [u64],
    /// Full nominal morning output at opening prices, in milli-value.
    pub output_value_milli: &'a ExactRatio,
    /// The working levels whose work wears tools, in level-record order; empty if none is told (CK-778).
    pub working: &'a [bool],
    /// Whether the building uses its iron before it makes do with a stone and a stick, whatever that earns: a level shears.
    pub iron_first: bool,
}

/// The same building-wide tool shares for each level and the physical openings.
pub struct ProductionToolAllocation {
    /// Exact level needs and shared factor, in level-record order.
    pub levels: Vec<crate::building_condition::ProductionTools>,
    /// The tools that each level works with. They are those of `levels`, but a working level whose wear rounds to nothing has the
    /// share of one thousandth of a tool here (CK-778). Nothing is drawn for that thousandth.
    pub effective: Vec<crate::building_condition::ProductionTools>,
    /// Whole goods opened for the raw-stage stock ledger.
    pub opened: Vec<u64>,
}

/// Whether the day's output decides between iron and a stone and a stick: both can be had, and some level uses tools.
///
/// # Errors
/// Rejects invalid inventory or holds.
pub fn tools_compete(
    rules: &Rules,
    building: &BuildingState,
    request: &ProductionToolRequest<'_>,
) -> Result<bool, DataError> {
    if request.iron_first
        || !building.local_tools.both()
        || (request.needs_milli.iter().all(|&need| need == 0) && !request.working.contains(&true))
    {
        return Ok(false);
    }
    let available = production_tool_inventory(
        rules,
        building,
        request.reserved,
        request.reserved_pantry,
        request.locks,
    )?;
    Ok(
        production_class_capacity(rules, request.prices, &available, "tools")?
            > ExactRatio::default(),
    )
}

/// Choose one full-day alternative, allocate its shares to levels, and debit it atomically.
///
/// # Errors
/// Leaves the building unchanged on invalid prices, inventory, holds or arithmetic.
pub fn allocate_building_production_tools(
    rules: &Rules,
    building: &mut BuildingState,
    request: &ProductionToolRequest<'_>,
) -> Result<ProductionToolAllocation, DataError> {
    let plan = plan_building_production_tools(rules, building, request)?;
    let opened = if plan.used.iter().all(|&amount| amount == 0) {
        vec![0; rules.goods.len()]
    } else {
        commit_production_tool_draws(
            rules,
            building,
            request.reserved,
            request.reserved_pantry,
            request.locks,
            &plan.used,
        )?
    };
    Ok(ProductionToolAllocation {
        levels: plan.levels,
        effective: plan.effective,
        opened,
    })
}

/// The part of its work that each level gets through when it cuts carcasses with the tools it has (CK-783). A level that is none of
/// the `cutters` has 1.
#[must_use]
pub fn cutting_speeds(
    cutters: &[bool],
    effective: &[crate::building_condition::ProductionTools],
) -> Vec<ExactRatio> {
    let speed = |(level, tools): (usize, &crate::building_condition::ProductionTools)| {
        if cutters.get(level) == Some(&true) {
            tools.factor.clone()
        } else {
            ExactRatio::ONE
        }
    };
    effective.iter().enumerate().map(speed).collect()
}

/// One building's choice of tools and what it takes from the store.
struct ToolPlan {
    levels: Vec<crate::building_condition::ProductionTools>,
    effective: Vec<crate::building_condition::ProductionTools>,
    /// Thousandths of each good drawn.
    used: Vec<u64>,
}

/// Share what the building gets of tools among its levels by their needs. A level without a need works at full speed.
fn share_tools(
    needs_milli: &[u64],
    total_milli: u64,
    total: &crate::building_condition::ProductionTools,
) -> Vec<crate::building_condition::ProductionTools> {
    needs_milli
        .iter()
        .map(|&need| {
            if need == 0 {
                return crate::building_condition::ProductionTools::unused();
            }
            let share = ExactRatio::from_signed(i128::from(need), i128::from(total_milli));
            crate::building_condition::ProductionTools {
                iron: &total.iron * &share,
                pairs: &total.pairs * &share,
                missing: &total.missing * share,
                factor: total.factor.clone(),
            }
        })
        .collect()
}

/// Choose one full-day alternative and its shares by level. The working levels whose wear rounds to nothing are tried with one
/// thousandth of a tool each, and follow the choice of the real draw where there is one.
fn plan_building_production_tools(
    rules: &Rules,
    building: &BuildingState,
    request: &ProductionToolRequest<'_>,
) -> Result<ToolPlan, DataError> {
    use crate::building_condition::{
        PreferredTool, ProductionTools, allocate_production_tools, class_reference_price,
        preferred_production_tool,
    };
    let fail = || missing_data("upkeep.daily".into(), "invalid production tool allocation");
    if request.needs_milli.len() != building.level_records.len()
        || request.output_value_milli < &ExactRatio::default()
    {
        return Err(fail());
    }
    let sum = |needs: &[u64]| {
        needs
            .iter()
            .try_fold(0_u64, |sum, &need| sum.checked_add(need))
            .ok_or_else(fail)
    };
    let trial = request
        .needs_milli
        .iter()
        .enumerate()
        .map(|(level, &need)| need.max(u64::from(request.working.get(level) == Some(&true))))
        .collect::<Vec<_>>();
    let total_milli = sum(request.needs_milli)?;
    let trial_milli = sum(&trial)?;
    if trial_milli == 0 {
        let unused = vec![ProductionTools::unused(); trial.len()];
        return Ok(ToolPlan {
            levels: unused.clone(),
            effective: unused,
            used: vec![0; rules.goods.len()],
        });
    }
    let units = |milli: u64| ExactRatio::from_signed(i128::from(milli), 1000);
    let available = production_tool_inventory(
        rules,
        building,
        request.reserved,
        request.reserved_pantry,
        request.locks,
    )?;
    let iron = production_class_capacity(rules, request.prices, &available, "tools")?
        / ExactRatio::from(1000);
    let local = building.local_tools.both();
    let preferred = if !local || request.iron_first || iron == ExactRatio::default() {
        PreferredTool::Iron
    } else {
        let need = units(if total_milli == 0 {
            trial_milli
        } else {
            total_milli
        });
        let cost = need * class_reference_price(rules, request.prices, "tools")?;
        preferred_production_tool(request.output_value_milli, &cost).map_err(|_| fail())?
    };
    let allocate = |milli: u64| {
        allocate_production_tools(&units(milli), &iron, local, preferred).map_err(|_| fail())
    };
    let total = allocate(total_milli)?;
    let levels = share_tools(request.needs_milli, total_milli, &total);
    let mut effective = levels.clone();
    if trial.as_slice() != request.needs_milli {
        let tried = share_tools(&trial, trial_milli, &allocate(trial_milli)?);
        for ((row, tried), &need) in effective.iter_mut().zip(tried).zip(request.needs_milli) {
            if need == 0 {
                *row = tried;
            }
        }
    }
    let used = plan_production_class_draw(
        rules,
        request.prices,
        &available,
        "tools",
        &(&total.iron * ExactRatio::from(1000)),
    )?
    .drawn_milli;
    Ok(ToolPlan {
        levels,
        effective,
        used,
    })
}

fn production_tool_snapshot(
    rules: &Rules,
    building: &BuildingState,
    reserved: &[u64],
    reserved_pantry_milli: &[u64],
    locks: &[crate::daily_production::HoldSplit],
) -> Result<(Vec<u64>, Vec<crate::daily_production::HoldSplit>), DataError> {
    let fail = || missing_data("upkeep.daily".into(), "invalid building inventory");
    let count = rules.goods.len();
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |accounts| &accounts.communal);
    if building.stock.len() != count
        || physical.len() != count
        || reserved.len() != count
        || reserved_pantry_milli.len() != count
        || locks.len() != count
    {
        return Err(fail());
    }
    let mut available = Vec::with_capacity(count);
    let mut effective_locks = Vec::with_capacity(count);
    for (good, item) in rules.goods.iter().enumerate() {
        let id = u32::try_from(good).map_err(|_| fail())?;
        let made = building.monthly_make.get(&id).copied().unwrap_or(0);
        let reservation = crate::daily_production::split_hold(
            physical[good],
            made,
            locks[good].old,
            locks[good].made,
            reserved[good],
        )
        .ok_or_else(fail)?;
        let effective = crate::daily_production::HoldSplit {
            old: locks[good]
                .old
                .checked_add(reservation.old)
                .ok_or_else(fail)?,
            made: locks[good]
                .made
                .checked_add(reservation.made)
                .ok_or_else(fail)?,
        };
        let held = effective.old.checked_add(effective.made).ok_or_else(fail)?;
        effective_locks.push(effective);
        let free = physical[good].checked_sub(held).ok_or_else(fail)?;
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&item.id)
            .copied()
            .unwrap_or(0);
        let protected = reserved_pantry_milli[good]
            .checked_add(
                crate::building_condition::reserved_building_pantry(building, good)
                    .ok_or_else(fail)?,
            )
            .ok_or_else(fail)?;
        let free_pantry = pantry.checked_sub(protected).ok_or_else(fail)?;
        available.push(
            free.checked_mul(1000)
                .and_then(|v| v.checked_add(free_pantry))
                .ok_or_else(fail)?,
        );
    }
    Ok((available, effective_locks))
}

/// Allocate and debit a building's pantry and unreserved, unlocked stock for today's upkeep.
/// Returns each need's allocation and the whole units opened, both in rules order.
///
/// # Errors
/// Returns an error for inconsistent inventory, locks, reservations or arithmetic.
pub fn allocate_building_daily(
    rules: &Rules,
    prices: &[u64],
    building: &mut BuildingState,
    reserved: &[u64],
    reserved_pantry_milli: &[u64],
    locks: &[crate::daily_production::HoldSplit],
    needs: &[DailyNeed],
) -> Result<(Vec<DailyAllocation>, Vec<u64>), DataError> {
    let fail = || missing_data("upkeep.daily".into(), "invalid building inventory");
    let count = rules.goods.len();
    if building.stock.len() != count
        || reserved.len() != count
        || reserved_pantry_milli.len() != count
        || locks.len() != count
    {
        return Err(fail());
    }
    let (mut available, effective_locks) =
        production_tool_snapshot(rules, building, reserved, reserved_pantry_milli, locks)?;
    let before = available.clone();
    let allocations = allocate_daily(rules, prices, &mut available, needs)?;
    let used = before
        .iter()
        .zip(&available)
        .map(|(&a, &b)| a.checked_sub(b).ok_or_else(fail))
        .collect::<Result<Vec<_>, _>>()?;
    let opened = debit_daily_draws(
        rules,
        building,
        reserved_pantry_milli,
        &before,
        &effective_locks,
        &used,
    )?;
    Ok((allocations, opened))
}

/// Debit a previously planned set of physical milliunit draws atomically.
/// Returns the whole units opened for the daily stock ledger.
///
/// # Errors
/// Rejects draws that exceed recipe- and repair-unreserved inventory or estate locks.
pub fn commit_production_tool_draws(
    rules: &Rules,
    building: &mut BuildingState,
    reserved: &[u64],
    reserved_pantry_milli: &[u64],
    locks: &[crate::daily_production::HoldSplit],
    used: &[u64],
) -> Result<Vec<u64>, DataError> {
    let (available, effective_locks) =
        production_tool_snapshot(rules, building, reserved, reserved_pantry_milli, locks)?;
    let mut staged = building.clone();
    let opened = debit_daily_draws(
        rules,
        &mut staged,
        reserved_pantry_milli,
        &available,
        &effective_locks,
        used,
    )?;
    *building = staged;
    Ok(opened)
}
