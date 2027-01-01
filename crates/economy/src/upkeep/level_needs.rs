//! Worker tool and container needs, output reduction, monthly level schedules, and forestry own-wood factors.

use super::{
    BTreeMap, BigInt, BuildingState, BuildingType, DataError, ExactRatio, JobPool, Need, Rules,
    attributed_job_days_exact, exact_micro_u128, floor_milli_u128, is_negative, is_zero,
    missing_data, rational_u128, zero_rational,
};
use crate::{Method, water};

/// The consumption and output factor for a single upkeep need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allocation {
    /// Physical units drawn, indexed by good.
    pub drawn: Vec<ExactRatio>,
    /// Whole stock units opened by this need, indexed by good.
    pub opened: Vec<u64>,
    /// Exact effective class units supplied before debit rounding.
    pub supplied: ExactRatio,
    /// Fraction of nominal output retained for this class, at least four fifths.
    pub factor: ExactRatio,
}

pub(super) fn need_order(needs: &[Need]) -> Result<Vec<usize>, DataError> {
    let priority = |class: &str| match class {
        "tools" => Some(0),
        "container" => Some(1),
        "cordage" => Some(2),
        _ => None,
    };
    if needs
        .iter()
        .any(|need| priority(&need.class).is_none() || need.amount < ExactRatio::ZERO)
    {
        return Err(missing_data("upkeep.need".into(), "invalid upkeep need"));
    }
    let mut order = (0..needs.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| (priority(&needs[index].class), needs[index].level));
    Ok(order)
}

/// Compute a worker's tool need from exact staffed days and the calendar year.
///
/// # Errors
/// Returns an error if the day count is negative or the year has no days.
pub fn tools_for_days(staffed_days: &ExactRatio, year_days: u64) -> Result<ExactRatio, DataError> {
    if staffed_days < &ExactRatio::ZERO || year_days == 0 {
        return Err(missing_data(
            "upkeep.tools".into(),
            "invalid staffed days or year",
        ));
    }
    Ok(staffed_days / (BigInt::from(year_days) * 10))
}

/// The goods a method's annual output makes that supply the `tools` class (CK-454, CK-498), in the rules' good order: its levels meet
/// their tools need from that nominal output first, counted once in forecasts, drawing the goods one after another in this order.
/// By-products do not count, and neither does a water method's catch, which is not debited from a nominal output.
pub(crate) fn tools_goods(rules: &Rules, method: &Method) -> Vec<usize> {
    rules
        .goods
        .iter()
        .enumerate()
        .filter(|(_, good)| {
            method.annual_output.contains_key(&good.id)
                && good.category_supplied("tools", 1) > 0
                && water::spread(&method.id).is_none()
        })
        .map(|(index, _)| index)
        .collect()
}

/// Round a level's exact nominal-output container need up to a milli-unit.
///
/// # Errors
/// Returns an error for negative output or a negative coefficient.
pub fn container_need(
    nominal_output: &ExactRatio,
    per_unit: &ExactRatio,
) -> Result<ExactRatio, DataError> {
    let zero = ExactRatio::ZERO;
    if nominal_output < &zero || per_unit < &zero {
        return Err(missing_data(
            "upkeep.container".into(),
            "negative output or coefficient",
        ));
    }
    let milli = (nominal_output * per_unit * ExactRatio::from(1000))
        .ceil()
        .to_integer();
    Ok(ExactRatio::new(milli, 1000.into()))
}

/// Derive container needs from each level's nominal output before shortages.
///
/// # Errors
/// Returns an error for an unknown level, output, or invalid coefficient.
pub fn container_needs(
    definition: &BuildingType,
    building: &BuildingState,
    nominal: &[BTreeMap<String, ExactRatio>],
) -> Result<Vec<Need>, DataError> {
    if nominal.len() != building.level_records.len() {
        return Err(missing_data(
            "upkeep.container".into(),
            "level dimensions differ",
        ));
    }
    let mut needs = Vec::new();
    for (level, (record, outputs)) in building.level_records.iter().zip(nominal).enumerate() {
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("upkeep.container".into(), "unknown method"))?;
        let mut exact = ExactRatio::ZERO;
        for (good, coefficient) in &method.containers_per_output {
            if let Some(amount) = outputs.get(good) {
                exact += amount
                    * ExactRatio::from_signed(
                        i128::from(coefficient.numerator),
                        i128::from(coefficient.denominator),
                    );
            }
        }
        if exact > ExactRatio::ZERO {
            needs.push(Need {
                level,
                class: "container".into(),
                amount: container_need(&exact, &ExactRatio::ONE)?,
            });
        }
    }
    Ok(needs)
}

/// Apply one shortage factor per level, rounding each good down once to milli-units.
///
/// # Errors
/// Returns an error for mismatched levels or a negative quantity.
pub fn reduce_outputs(
    nominal: &[BTreeMap<String, ExactRatio>],
    factors: &[ExactRatio],
) -> Result<BTreeMap<String, u64>, DataError> {
    if nominal.len() != factors.len() {
        return Err(missing_data(
            "upkeep.output".into(),
            "level dimensions differ",
        ));
    }
    let mut totals = BTreeMap::<String, u64>::new();
    for (outputs, factor) in nominal.iter().zip(factors) {
        if factor < &ExactRatio::ZERO || factor > &ExactRatio::ONE {
            return Err(missing_data("upkeep.output".into(), "invalid factor"));
        }
        for (id, amount) in outputs {
            if amount < &ExactRatio::ZERO {
                return Err(missing_data("upkeep.output".into(), "negative output"));
            }
            let milli = u64::try_from((amount * factor * ExactRatio::from(1000)).to_integer())
                .map_err(|_| missing_data("upkeep.output".into(), "output overflow"))?;
            let total = totals.entry(id.clone()).or_default();
            *total = total
                .checked_add(milli)
                .ok_or_else(|| missing_data("upkeep.output".into(), "output overflow"))?;
        }
    }
    Ok(totals)
}

/// Attribute staffed worker-days to level records and compute their tool needs.
///
/// `staffed` is expressed at `day_scale`; `month_days` expands that scale to
/// the calendar month, preserving fractions across shared job pools.
///
/// # Errors
/// Returns an error for inconsistent staffing or invalid calendar dimensions.
pub fn level_tool_needs(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[u64],
    day_scale: u64,
    month_days: u64,
    year_days: u64,
) -> Result<Vec<Need>, DataError> {
    let staffed = staffed
        .iter()
        .map(|amount| ExactRatio::from(*amount))
        .collect::<Vec<_>>();
    level_tool_needs_exact(
        definition, building, pools, &staffed, day_scale, month_days, year_days,
    )
}

/// Attribute exact forecast staffing to each level's tool requirement.
///
/// # Errors
/// Returns an error for inconsistent staffing or calendar dimensions.
pub fn level_tool_needs_exact(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    day_scale: u64,
    month_days: u64,
    year_days: u64,
) -> Result<Vec<Need>, DataError> {
    let mut needs = level_tool_needs_unscaled(
        definition, building, pools, staffed, day_scale, month_days, year_days,
    )?;
    for (need, record) in needs.iter_mut().zip(&building.level_records) {
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("upkeep.level".into(), "unknown method"))?;
        // The need before this is for the usual tenth of a tool a year for each worker.
        need.amount *= ExactRatio::from_unsigned(
            u128::from(record.ore_factor_pm) * u128::from(method.worker_tools_milli),
            1000 * u128::from(crate::method_rules::worker_tools_milli()),
        );
    }
    Ok(needs)
}

fn level_tool_needs_unscaled(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    day_scale: u64,
    month_days: u64,
    year_days: u64,
) -> Result<Vec<Need>, DataError> {
    if day_scale == 0 || year_days == 0 || pools.len() != staffed.len() {
        return Err(missing_data(
            "upkeep.tools".into(),
            "invalid staffing or calendar",
        ));
    }
    let mut totals = vec![ExactRatio::ZERO; building.level_records.len()];
    for pool in pools {
        let days = attributed_job_days_exact(definition, building, pools, staffed, &pool.job.id)?;
        for (total, amount) in totals.iter_mut().zip(days) {
            *total +=
                amount * ExactRatio::from_signed(i128::from(month_days), i128::from(day_scale));
        }
    }
    totals
        .iter()
        .enumerate()
        .map(|(level, days)| {
            Ok(Need {
                level,
                class: "tools".into(),
                amount: tools_for_days(days, year_days)?,
            })
        })
        .collect()
}

/// Calendar and staffing scale for one monthly settlement.
#[derive(Clone, Copy, Debug)]
pub struct Period {
    /// Scale used by the pooled staffing totals.
    pub day_scale: u64,
    /// Days in the month being settled.
    pub month_days: u64,
    /// Days in that month’s calendar year.
    pub year_days: u64,
    /// Whether this settlement closes the year.
    pub closes_year: bool,
}

/// Schedule upkeep from exact projected job staffing, using the saved baseline.
///
/// # Errors
/// Returns an error for invalid staffing, calendar or saved schedule data.
pub fn schedule_levels_exact(
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
    period: Period,
) -> Result<Vec<Need>, DataError> {
    let raw = level_tool_needs_unscaled(
        definition,
        building,
        pools,
        staffed,
        period.day_scale,
        period.month_days,
        period.year_days,
    )?;
    let mut needs = Vec::new();
    for (index, (record, worker_need)) in building.level_records.iter_mut().zip(raw).enumerate() {
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("upkeep.level".into(), "unknown method"))?;
        let workers = record
            .all_places(method)
            .ok_or_else(|| missing_data("upkeep.level".into(), "worker count overflow"))?;
        if workers == 0 {
            if period.closes_year {
                record.upkeep_year.clear();
            }
            continue;
        }
        let days = worker_need.amount * ExactRatio::from(period.year_days) * ExactRatio::from(10);
        for class in ["tools", "cordage"] {
            let gear = method.gear_annual_milli.get(class).copied().unwrap_or(0);
            let worker_tools = if class == "tools" {
                workers
                    .checked_mul(method.worker_tools_milli)
                    .ok_or_else(|| missing_data("upkeep.level".into(), "annual need overflow"))?
            } else {
                0
            };
            let annual_thousandths = u128::from(gear) * 1000
                + u128::from(worker_tools) * u128::from(record.ore_factor_pm);
            if annual_thousandths == 0 {
                continue;
            }
            let year = record.upkeep_year.entry(class.to_owned()).or_default();
            year.add_month(&days)?;
            let milli = year.schedule_weighted(annual_thousandths, workers, period.year_days)?;
            needs.push(Need {
                level: index,
                class: class.to_owned(),
                amount: ExactRatio::from_signed(i128::from(milli), 1000),
            });
        }
        if period.closes_year {
            record.upkeep_year.clear();
        }
    }
    Ok(needs)
}

/// Combine a level's upkeep factors by taking the lowest one.
///
/// # Errors
/// Returns an error when needs, allocations or level indices are inconsistent.
pub fn level_factors(
    level_count: usize,
    needs: &[Need],
    allocations: &[Allocation],
) -> Result<Vec<ExactRatio>, DataError> {
    if needs.len() != allocations.len() {
        return Err(missing_data(
            "upkeep.factor".into(),
            "allocation dimensions differ",
        ));
    }
    let mut factors = vec![ExactRatio::ONE; level_count];
    for (need, allocation) in needs.iter().zip(allocations) {
        let factor = factors
            .get_mut(need.level)
            .ok_or_else(|| missing_data("upkeep.factor".into(), "unknown level"))?;
        *factor = factor.clone().min(allocation.factor.clone());
    }
    Ok(factors)
}

/// Combine shortage factors after some tools were supplied by own forestry output.
///
/// # Errors
/// Returns an error when the inputs have inconsistent dimensions.
pub fn factors_after_own_wood(
    level_count: usize,
    original: &[Need],
    remaining: &[Need],
    allocations: &[Allocation],
) -> Result<Vec<ExactRatio>, DataError> {
    if original.len() != remaining.len() || original.len() != allocations.len() {
        return Err(missing_data(
            "upkeep.factor".into(),
            "allocation dimensions differ",
        ));
    }
    let mut factors_pm = vec![1000_u16; level_count];
    for ((need, rest), allocation) in original.iter().zip(remaining).zip(allocations) {
        if is_zero(&need.amount) || is_negative(&need.amount) {
            continue;
        }
        let slot = factors_pm
            .get_mut(need.level)
            .ok_or_else(|| missing_data("upkeep.factor".into(), "unknown level"))?;
        let pm = if let (Some(orig_micro), Some(rest_micro), Some(alloc_micro)) = (
            exact_micro_u128(&need.amount),
            exact_micro_u128(&rest.amount),
            exact_micro_u128(&allocation.supplied),
        ) && let Some(supplied_micro) = orig_micro
            .checked_sub(rest_micro)
            .and_then(|used| used.checked_add(alloc_micro))
            && let Some(scaled) = supplied_micro.checked_mul(1000)
        {
            u16::try_from((scaled / orig_micro).clamp(800, 1000)).unwrap_or(1000)
        } else {
            let supplied = &need.amount - &rest.amount + &allocation.supplied;
            let factor = (supplied / &need.amount).max(ExactRatio::from_signed(4, 5));
            let milli = (factor * ExactRatio::from(1000)).to_integer();
            u16::try_from(milli).map_or(1000, |v| v.min(1000))
        };
        *slot = (*slot).min(pm);
    }
    Ok(factors_pm
        .into_iter()
        .map(|pm| rational_u128(u128::from(pm), 1000))
        .collect())
}

/// Satisfy each forestry level's tool need from its own nominal output of the tools-class goods its method makes first, taking the
/// goods one after another in the rules' good order (hardwood only, in the shipped rules). The returned physical amounts, per level
/// and good, are withheld from that level's output.
///
/// # Errors
/// Returns an error for invalid dimensions.
pub fn forestry_own_wood(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    nominal: &[Vec<ExactRatio>],
    needs: &mut [Need],
) -> Result<Vec<Vec<ExactRatio>>, DataError> {
    let zero = zero_rational();
    if nominal.len() != building.level_records.len()
        || nominal.iter().any(|goods| goods.len() != rules.goods.len())
    {
        return Err(missing_data(
            "upkeep.forestry".into(),
            "level dimensions differ",
        ));
    }
    let mut used = vec![vec![zero.clone(); rules.goods.len()]; nominal.len()];
    if nominal.iter().flatten().all(is_zero) {
        return Ok(used);
    }
    for need in needs.iter_mut().filter(|need| need.class == "tools") {
        let record = building
            .level_records
            .get(need.level)
            .ok_or_else(|| missing_data("upkeep.forestry".into(), "unknown level"))?;
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("upkeep.forestry".into(), "unknown method"))?;
        if record.paused {
            continue;
        }
        for tools_good in tools_goods(rules, method) {
            if is_zero(&need.amount) {
                break;
            }
            let eff_pm = rules.goods[tools_good].category_supplied("tools", 1);
            if eff_pm > 0
                && let (Some(need_micro), Some(nom_milli), Some(used_micro)) = (
                    exact_micro_u128(&need.amount),
                    floor_milli_u128(&nominal[need.level][tools_good]),
                    exact_micro_u128(&used[need.level][tools_good]),
                )
                && used_micro % 1000 == 0
            {
                let used_milli = used_micro / 1000;
                let stock_milli = nom_milli.saturating_sub(used_milli);
                let required_milli = need_micro.div_ceil(eff_pm);
                let taken_milli = stock_milli.min(required_milli);
                if let (Some(supplied_micro), Some(next_used_milli)) = (
                    taken_milli.checked_mul(eff_pm),
                    used_milli.checked_add(taken_milli),
                ) {
                    need.amount =
                        rational_u128(need_micro.saturating_sub(supplied_micro), 1_000_000);
                    used[need.level][tools_good] = rational_u128(next_used_milli, 1000);
                    continue;
                }
            }
            // Exact ExactRatio fallback when outside the u128 micro fast path.
            let effective = rational_u128(eff_pm, 1000);
            let left = &nominal[need.level][tools_good] - &used[need.level][tools_good];
            let stock_milli = (left * ExactRatio::from(1000)).to_integer();
            let required_milli = (&need.amount / &effective * ExactRatio::from(1000))
                .ceil()
                .to_integer();
            let taken = ExactRatio::new(
                stock_milli.min(required_milli).max(BigInt::from(0)),
                1000.into(),
            );
            need.amount = (need.amount.clone() - &taken * &effective).max(zero.clone());
            used[need.level][tools_good] += taken;
        }
    }
    Ok(used)
}
