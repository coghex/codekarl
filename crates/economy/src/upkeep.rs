//! Exact allocation of a building's remaining inputs to monthly upkeep.

use std::collections::BTreeMap;

use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::BigInt;
use num_rational::BigRational;

use crate::{
    BuildingState, BuildingType, DataError, JobPool, Rules, attributed_job_days_exact,
    missing_data, recipe,
};

/// A level's scheduled upkeep and staffed time in the current calendar year.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct YearToDate {
    /// Staffed worker-days, in millionths, rounded down each month.
    pub worker_days_micro: u64,
    /// Need already scheduled, in thousandths of a class unit.
    pub scheduled_milli: u64,
}

impl Canonical for YearToDate {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.worker_days_micro.encode(out)?;
        self.scheduled_milli.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            worker_days_micro: u64::decode(input)?,
            scheduled_milli: u64::decode(input)?,
        })
    }
}

impl YearToDate {
    /// Add a month's exact pooled staffing share, rounded down to a millionth.
    ///
    /// # Errors
    /// Returns an error for negative or overflowing staffed time.
    pub fn add_month(&mut self, days: &BigRational) -> Result<(), DataError> {
        if days < &BigRational::from_integer(0.into()) {
            return Err(missing_data("upkeep.year".into(), "negative staffed time"));
        }
        let micro = u64::try_from((days * BigInt::from(1_000_000)).to_integer())
            .map_err(|_| missing_data("upkeep.year".into(), "staffed time overflow"))?;
        self.worker_days_micro = self
            .worker_days_micro
            .checked_add(micro)
            .ok_or_else(|| missing_data("upkeep.year".into(), "staffed time overflow"))?;
        Ok(())
    }

    /// Schedule this month's need, independently of any earlier shortage.
    ///
    /// # Errors
    /// Returns an error for invalid calendar or inconsistent saved totals.
    pub fn schedule(
        &mut self,
        annual_milli: u64,
        workers: u64,
        year_days: u64,
    ) -> Result<u64, DataError> {
        let denominator = u128::from(workers)
            .checked_mul(u128::from(year_days))
            .and_then(|n| n.checked_mul(1_000_000))
            .filter(|n| *n > 0)
            .ok_or_else(|| missing_data("upkeep.year".into(), "invalid annual basis"))?;
        let numerator = u128::from(annual_milli)
            .checked_mul(u128::from(self.worker_days_micro))
            .ok_or_else(|| missing_data("upkeep.year".into(), "need overflow"))?;
        let scheduled = u64::try_from(numerator.div_ceil(denominator))
            .map_err(|_| missing_data("upkeep.year".into(), "need overflow"))?;
        let need = scheduled
            .checked_sub(self.scheduled_milli)
            .ok_or_else(|| missing_data("upkeep.year".into(), "scheduled total decreased"))?;
        self.scheduled_milli = scheduled;
        Ok(need)
    }
}

/// A level's nominal need, in units of its upkeep class.
#[derive(Clone, Debug)]
pub struct Need {
    /// Index in the building's level-record order.
    pub level: usize,
    /// `tools`, `container` or `cordage`.
    pub class: String,
    /// Need before any output is reduced by shortages.
    pub amount: BigRational,
}

/// The consumption and output factor for a single upkeep need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allocation {
    /// Physical units drawn, indexed by good.
    pub drawn: Vec<BigRational>,
    /// Whole stock units opened by this need, indexed by good.
    pub opened: Vec<u64>,
    /// Exact effective class units supplied before debit rounding.
    pub supplied: BigRational,
    /// Fraction of nominal output retained for this class, at least four fifths.
    pub factor: BigRational,
}

fn need_order(needs: &[Need]) -> Result<Vec<usize>, DataError> {
    let priority = |class: &str| match class {
        "tools" => Some(0),
        "container" => Some(1),
        "cordage" => Some(2),
        _ => None,
    };
    if needs.iter().any(|need| {
        priority(&need.class).is_none() || need.amount < BigRational::from_integer(0.into())
    }) {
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
pub fn tools_for_days(
    staffed_days: &BigRational,
    year_days: u64,
) -> Result<BigRational, DataError> {
    if staffed_days < &BigRational::from_integer(0.into()) || year_days == 0 {
        return Err(missing_data(
            "upkeep.tools".into(),
            "invalid staffed days or year",
        ));
    }
    Ok(staffed_days / (BigInt::from(year_days) * 10))
}

/// Round a level's exact nominal-output container need up to a milli-unit.
///
/// # Errors
/// Returns an error for negative output or a negative coefficient.
pub fn container_need(
    nominal_output: &BigRational,
    per_unit: &BigRational,
) -> Result<BigRational, DataError> {
    let zero = BigRational::from_integer(0.into());
    if nominal_output < &zero || per_unit < &zero {
        return Err(missing_data(
            "upkeep.container".into(),
            "negative output or coefficient",
        ));
    }
    let milli = (nominal_output * per_unit * BigInt::from(1000))
        .ceil()
        .to_integer();
    Ok(BigRational::new(milli, 1000.into()))
}

/// Derive container needs from each level's nominal output before shortages.
///
/// # Errors
/// Returns an error for an unknown level, output, or invalid coefficient.
pub fn container_needs(
    definition: &BuildingType,
    building: &BuildingState,
    nominal: &[BTreeMap<String, BigRational>],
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
        let mut exact = BigRational::from_integer(0.into());
        for (good, coefficient) in &method.containers_per_output {
            if let Some(amount) = outputs.get(good) {
                exact += amount
                    * BigRational::new(
                        coefficient.numerator.into(),
                        coefficient.denominator.into(),
                    );
            }
        }
        if exact > BigRational::from_integer(0.into()) {
            needs.push(Need {
                level,
                class: "container".into(),
                amount: container_need(&exact, &BigRational::from_integer(1.into()))?,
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
    nominal: &[BTreeMap<String, BigRational>],
    factors: &[BigRational],
) -> Result<BTreeMap<String, u64>, DataError> {
    if nominal.len() != factors.len() {
        return Err(missing_data(
            "upkeep.output".into(),
            "level dimensions differ",
        ));
    }
    let mut totals = BTreeMap::<String, u64>::new();
    for (outputs, factor) in nominal.iter().zip(factors) {
        if factor < &BigRational::from_integer(0.into())
            || factor > &BigRational::from_integer(1.into())
        {
            return Err(missing_data("upkeep.output".into(), "invalid factor"));
        }
        for (id, amount) in outputs {
            if amount < &BigRational::from_integer(0.into()) {
                return Err(missing_data("upkeep.output".into(), "negative output"));
            }
            let milli = u64::try_from((amount * factor * BigInt::from(1000)).to_integer())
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
        .map(|amount| BigRational::from_integer((*amount).into()))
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
    staffed: &[BigRational],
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
    let mut totals = vec![BigRational::from_integer(0.into()); building.level_records.len()];
    for pool in pools {
        let days = attributed_job_days_exact(definition, building, pools, staffed, &pool.job.id)?;
        for (total, amount) in totals.iter_mut().zip(days) {
            *total += amount * BigRational::new(BigInt::from(month_days), BigInt::from(day_scale));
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

/// Schedule each level's worker tools and crew gear using its saved baseline.
///
/// # Errors
/// Returns an error for invalid staffing, calendar or saved schedule data.
pub fn schedule_levels(
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[u64],
    period: Period,
) -> Result<Vec<Need>, DataError> {
    let staffed = staffed
        .iter()
        .map(|amount| BigRational::from_integer((*amount).into()))
        .collect::<Vec<_>>();
    schedule_levels_exact(definition, building, pools, &staffed, period)
}

/// Schedule upkeep from exact projected job staffing, using the saved baseline.
///
/// # Errors
/// Returns an error for invalid staffing, calendar or saved schedule data.
pub fn schedule_levels_exact(
    definition: &BuildingType,
    building: &mut BuildingState,
    pools: &[JobPool],
    staffed: &[BigRational],
    period: Period,
) -> Result<Vec<Need>, DataError> {
    let raw = level_tool_needs_exact(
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
        let workers = method
            .jobs
            .iter()
            .try_fold(0_u64, |sum, job| sum.checked_add(u64::from(job.places)))
            .ok_or_else(|| missing_data("upkeep.level".into(), "worker count overflow"))?;
        if workers == 0 {
            if period.closes_year {
                record.upkeep_year.clear();
            }
            continue;
        }
        let days = worker_need.amount * BigInt::from(period.year_days) * BigInt::from(10);
        for class in ["tools", "cordage"] {
            let gear = method.gear_annual_milli.get(class).copied().unwrap_or(0);
            let worker_tools = if class == "tools" {
                workers
                    .checked_mul(100)
                    .ok_or_else(|| missing_data("upkeep.level".into(), "annual need overflow"))?
            } else {
                0
            };
            let annual = gear
                .checked_add(worker_tools)
                .ok_or_else(|| missing_data("upkeep.level".into(), "annual need overflow"))?;
            if annual == 0 {
                continue;
            }
            let year = record.upkeep_year.entry(class.to_owned()).or_default();
            year.add_month(&days)?;
            let milli = year.schedule(annual, workers, period.year_days)?;
            needs.push(Need {
                level: index,
                class: class.to_owned(),
                amount: BigRational::new(milli.into(), 1000.into()),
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
) -> Result<Vec<BigRational>, DataError> {
    if needs.len() != allocations.len() {
        return Err(missing_data(
            "upkeep.factor".into(),
            "allocation dimensions differ",
        ));
    }
    let mut factors = vec![BigRational::from_integer(1.into()); level_count];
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
) -> Result<Vec<BigRational>, DataError> {
    if original.len() != remaining.len() || original.len() != allocations.len() {
        return Err(missing_data(
            "upkeep.factor".into(),
            "allocation dimensions differ",
        ));
    }
    let mut factors = vec![BigRational::from_integer(1.into()); level_count];
    for ((need, rest), allocation) in original.iter().zip(remaining).zip(allocations) {
        if need.amount <= BigRational::from_integer(0.into()) {
            continue;
        }
        let supplied = &need.amount - &rest.amount + &allocation.supplied;
        let factor = (supplied / &need.amount).max(BigRational::new(4.into(), 5.into()));
        let factor = BigRational::new((factor * BigInt::from(1000)).to_integer(), 1000.into());
        let level = factors
            .get_mut(need.level)
            .ok_or_else(|| missing_data("upkeep.factor".into(), "unknown level"))?;
        *level = level.clone().min(factor);
    }
    Ok(factors)
}

/// Satisfy each forestry level's tool need from its own nominal hardwood first.
/// The returned physical amounts are withheld from that level's output.
///
/// # Errors
/// Returns an error for invalid dimensions or a missing hardwood good.
pub fn forestry_own_wood(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    nominal: &[BigRational],
    needs: &mut [Need],
) -> Result<Vec<BigRational>, DataError> {
    if nominal.len() != building.level_records.len() {
        return Err(missing_data(
            "upkeep.forestry".into(),
            "level dimensions differ",
        ));
    }
    let mut used = vec![BigRational::from_integer(0.into()); nominal.len()];
    if nominal
        .iter()
        .all(|amount| amount == &BigRational::from_integer(0.into()))
    {
        return Ok(used);
    }
    let wood = rules
        .goods
        .iter()
        .find(|good| good.id == "hardwood")
        .ok_or_else(|| missing_data("upkeep.forestry".into(), "missing hardwood"))?;
    let effective = BigRational::new(wood.category_supplied("tools", 1).into(), 1000.into());
    if effective <= BigRational::from_integer(0.into()) {
        return Err(missing_data(
            "upkeep.forestry".into(),
            "hardwood does not supply tools",
        ));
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
        if method.id != "wood_focus" || record.paused {
            continue;
        }
        let stock_milli = (&nominal[need.level] * BigInt::from(1000)).to_integer();
        let required_milli = (&need.amount / &effective * BigInt::from(1000))
            .ceil()
            .to_integer();
        let taken = BigRational::new(
            stock_milli.min(required_milli).max(BigInt::from(0)),
            1000.into(),
        );
        need.amount =
            (need.amount.clone() - &taken * &effective).max(BigRational::from_integer(0.into()));
        used[need.level] += taken;
    }
    Ok(used)
}

/// Allocate needs by class then level, taking the cheapest available member first.
///
/// The caller supplies the stock remaining after recipes.
/// Stock and output retain exact fractions; opening whole goods into a pantry is
/// the caller's responsibility.
///
/// # Errors
/// Returns an error for inconsistent dimensions, unknown classes or negative amounts.
pub fn allocate(
    rules: &Rules,
    prices: &[u64],
    stock: &mut [BigRational],
    needs: &[Need],
) -> Result<Vec<Allocation>, DataError> {
    let zero = BigRational::from_integer(0.into());
    if stock.len() != rules.goods.len() || stock.iter().any(|n| n < &zero) {
        return Err(missing_data("upkeep.stock".into(), "invalid stock"));
    }
    let order = need_order(needs)?;
    let mut result = vec![
        Allocation {
            drawn: vec![zero.clone(); rules.goods.len()],
            opened: vec![0; rules.goods.len()],
            supplied: zero.clone(),
            factor: BigRational::from_integer(1.into()),
        };
        needs.len()
    ];
    for index in order {
        let need = &needs[index];
        if need.amount == zero {
            continue;
        }
        // A debit is posted in milli-units; fractional residues below one milli
        // cannot be spent by this level and remain available in the pantry.
        let mut available = stock
            .iter()
            .map(|amount| BigRational::new((amount * BigInt::from(1000)).to_integer(), 1000.into()))
            .collect::<Vec<_>>();
        let exact = recipe::draw_class(
            rules,
            prices,
            &mut available,
            &need.class,
            &BTreeMap::new(),
            &need.amount,
        )?;
        let supplied = exact
            .iter()
            .zip(&rules.goods)
            .fold(zero.clone(), |sum, (amount, good)| {
                sum + amount
                    * BigRational::new(
                        BigInt::from(good.category_supplied(&need.class, 1)),
                        1000.into(),
                    )
            });
        for (good, amount) in exact.iter().enumerate() {
            let debit = BigRational::new(
                (amount * BigInt::from(1000)).ceil().to_integer(),
                1000.into(),
            );
            stock[good] -= &debit;
            result[index].drawn[good] = debit;
        }
        result[index].supplied = supplied.clone();
        let factor = (supplied / &need.amount).max(BigRational::new(4.into(), 5.into()));
        result[index].factor =
            BigRational::new((factor * BigInt::from(1000)).to_integer(), 1000.into());
    }
    Ok(result)
}

/// Allocate from the building's pantry and unreserved whole stock, opening
/// only the whole units needed and retaining the fractional remainder.
///
/// # Errors
/// Returns an error for inconsistent stock or an invalid allocation.
pub fn allocate_building(
    rules: &Rules,
    prices: &[u64],
    building: &mut BuildingState,
    reserved: &[u64],
    needs: &[Need],
) -> Result<Vec<Allocation>, DataError> {
    if building.stock.len() != rules.goods.len() || reserved.len() != rules.goods.len() {
        return Err(missing_data(
            "upkeep.stock".into(),
            "invalid stock dimensions",
        ));
    }
    let mut available = Vec::with_capacity(rules.goods.len());
    for (index, good) in rules.goods.iter().enumerate() {
        let whole = building.stock[index]
            .checked_sub(reserved[index])
            .ok_or_else(|| missing_data("upkeep.stock".into(), "survival reserve exceeds stock"))?;
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        let fraction =
            recipe::fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
        available.push(
            BigRational::from_integer(whole.into())
                + (BigRational::from_integer(pantry.into()) + fraction) / BigInt::from(1000),
        );
    }
    let mut allocations = allocate(rules, prices, &mut available, needs)?;
    for allocation_index in need_order(needs)? {
        for (index, good) in rules.goods.iter().enumerate() {
            let debit = &allocations[allocation_index].drawn[index] * BigInt::from(1000);
            if debit == BigRational::from_integer(0.into()) {
                continue;
            }
            let old =
                BigRational::from_integer(
                    building
                        .recipe_state
                        .pantry_milli
                        .get(&good.id)
                        .copied()
                        .unwrap_or(0)
                        .into(),
                ) + recipe::fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
            let from_stock = (debit.clone() - old.clone()).max(BigRational::from_integer(0.into()));
            let units = u64::try_from((from_stock / BigInt::from(1000)).ceil().to_integer())
                .map_err(|_| missing_data("upkeep.stock".into(), "opening overflow"))?;
            building.stock[index] = building.stock[index]
                .checked_sub(units)
                .ok_or_else(|| missing_data("upkeep.stock".into(), "stock underflow"))?;
            allocations[allocation_index].opened[index] = units;
            let remainder = old + BigInt::from(units) * 1000 - debit;
            let (milli, fraction) = recipe::split_fraction(&remainder)?;
            building
                .recipe_state
                .pantry_milli
                .insert(good.id.clone(), milli);
            if let Some(fraction) = fraction {
                building
                    .recipe_state
                    .pantry_fractions
                    .insert(good.id.clone(), fraction);
            } else {
                building.recipe_state.pantry_fractions.remove(&good.id);
            }
        }
    }
    Ok(allocations)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn q(n: i64, d: i64) -> BigRational {
        BigRational::new(n.into(), d.into())
    }

    #[test]
    fn tool_need_follows_staffed_days_and_the_calendar() {
        assert_eq!(tools_for_days(&q(3650, 1), 365).unwrap(), q(1, 1));
        assert_eq!(tools_for_days(&q(3660, 1), 366).unwrap(), q(1, 1));
        assert_eq!(tools_for_days(&q(155, 1), 365).unwrap(), q(31, 730));
        assert!(tools_for_days(&q(1, 1), 0).is_err());
    }

    #[test]
    fn containers_round_after_the_recipe_and_find_only_what_remains() {
        let rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let mut stock = vec![q(0, 1); rules.goods.len()];
        // A 63.5-milli recipe commitment has rounded up to all 64 milli in the pantry.
        let rounded_fuel = q(64, 1000);
        let available = q(64, 1000);
        stock[wood] = available - rounded_fuel;
        let need = container_need(&q(1, 1), &q(1, 2000)).unwrap();
        assert_eq!(need, q(1, 1000));
        let result = allocate(
            &rules,
            &prices,
            &mut stock,
            &[Need {
                level: 0,
                class: "container".into(),
                amount: need,
            }],
        )
        .unwrap();
        assert_eq!(result[0].factor, q(4, 5));
        stock[wood] = q(1, 1000);
        let needs = [
            Need {
                level: 0,
                class: "tools".into(),
                amount: q(1, 2000),
            },
            Need {
                level: 0,
                class: "container".into(),
                amount: q(1, 1000),
            },
        ];
        let result = allocate(&rules, &prices, &mut stock, &needs).unwrap();
        assert_eq!(result[0].drawn[wood], q(1, 1000));
        assert_eq!(result[0].factor, q(1, 1));
        assert_eq!(result[1].factor, q(4, 5));
    }

    #[test]
    fn containers_use_nominal_output_and_outputs_round_per_level() {
        let mut rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let building = &mut state.places[0].buildings[0];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        let butter = definition
            .methods
            .iter()
            .position(|method| method.id == "butter_making")
            .unwrap();
        building.level_records[0].method = u32::try_from(butter).unwrap();
        let nominal = vec![BTreeMap::from([("butter".to_owned(), q(501, 1000))])];
        let need = container_needs(definition, building, &nominal).unwrap();
        assert_eq!(need[0].amount, q(1, 1000));
        let totals = reduce_outputs(&nominal, &[q(4, 5)]).unwrap();
        assert_eq!(totals["butter"], 400);
        let two = vec![BTreeMap::from([("butter".to_owned(), q(1, 2000))]); 2];
        assert_eq!(
            reduce_outputs(&two, &[q(1, 1), q(1, 1)]).unwrap()["butter"],
            0
        );
    }

    #[test]
    fn scheduled_tool_needs_sum_to_a_year_without_shortage_arrears() {
        let mut year = YearToDate::default();
        let mut needs = Vec::new();
        for days in [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
            year.add_month(&q(10 * days, 1)).unwrap();
            needs.push(year.schedule(1000, 10, 365).unwrap());
        }
        assert_eq!(needs, [85, 77, 85, 82, 85, 82, 85, 85, 82, 85, 83, 84]);
        assert_eq!(year.scheduled_milli, 1000);
        let mut shared = YearToDate::default();
        shared.add_month(&q(1, 1)).unwrap();
        assert_eq!(shared.worker_days_micro, 1_000_000);
        shared.add_month(&q(1, 3)).unwrap();
        assert_eq!(shared.worker_days_micro, 1_333_333);
        let mut shortage = YearToDate::default();
        shortage.add_month(&q(310, 1)).unwrap();
        assert_eq!(shortage.schedule(1000, 10, 365).unwrap(), 85);
        shortage.add_month(&q(280, 1)).unwrap();
        assert_eq!(shortage.schedule(1000, 10, 365).unwrap(), 77);
    }

    #[test]
    fn level_tool_need_uses_the_actual_staffed_share() {
        let mut rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        crate::tests::flatten_pasture(&mut rules);
        let state = crate::tests::shipped_production_fixture(&rules);
        let building = &state.places[0].buildings[0];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
        assert_eq!(pools.len(), 1);
        let full = level_tool_needs(definition, building, &pools, &[10], 1, 31, 365).unwrap();
        let half = level_tool_needs(definition, building, &pools, &[5], 1, 31, 365).unwrap();
        assert_eq!(full[0].amount, q(31, 365));
        assert_eq!(half[0].amount, q(31, 730));
    }

    #[test]
    fn projected_fractional_staffing_uses_the_same_monthly_baseline() {
        let mut rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let building = &mut state.places[0].buildings[0];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
        let needs = schedule_levels_exact(
            definition,
            building,
            &pools,
            &[q(1, 3)],
            Period {
                day_scale: 1,
                month_days: 31,
                year_days: 365,
                closes_year: false,
            },
        )
        .unwrap();
        assert_eq!(needs[0].amount, q(3, 1000));
        assert_eq!(
            building.level_records[0].upkeep_year["tools"].worker_days_micro,
            10_333_333
        );
    }

    #[test]
    fn paused_level_adds_no_need_and_retains_its_scheduled_baseline() {
        let mut rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let building = &mut state.places[0].buildings[0];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
        schedule_levels(
            definition,
            building,
            &pools,
            &[10],
            Period {
                day_scale: 1,
                month_days: 31,
                year_days: 365,
                closes_year: false,
            },
        )
        .unwrap();
        let baseline = building.level_records[0].upkeep_year["tools"].clone();
        building.level_records[0].paused = true;
        let working = crate::working_method_levels(building).unwrap();
        let paused_pools = crate::building_job_pools(definition, &working).unwrap();
        let paused_staff = vec![0; paused_pools.len()];
        let needs = schedule_levels(
            definition,
            building,
            &paused_pools,
            &paused_staff,
            Period {
                day_scale: 1,
                month_days: 28,
                year_days: 365,
                closes_year: false,
            },
        )
        .unwrap();
        assert_eq!(needs[0].amount, q(0, 1));
        assert_eq!(building.level_records[0].upkeep_year["tools"], baseline);
    }

    #[test]
    fn scheduled_levels_keep_the_year_baseline_until_december_settles() {
        let mut rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let building = &mut state.places[0].buildings[0];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
        let january = schedule_levels(
            definition,
            building,
            &pools,
            &[10],
            Period {
                day_scale: 1,
                month_days: 31,
                year_days: 365,
                closes_year: false,
            },
        )
        .unwrap();
        assert_eq!(january[0].amount, q(85, 1000));
        let february = schedule_levels(
            definition,
            building,
            &pools,
            &[10],
            Period {
                day_scale: 1,
                month_days: 28,
                year_days: 365,
                closes_year: false,
            },
        )
        .unwrap();
        assert_eq!(february[0].amount, q(77, 1000));
        schedule_levels(
            definition,
            building,
            &pools,
            &[10],
            Period {
                day_scale: 1,
                month_days: 31,
                year_days: 365,
                closes_year: true,
            },
        )
        .unwrap();
        assert!(building.level_records[0].upkeep_year.is_empty());
    }

    #[test]
    fn a_sea_fishing_crew_schedules_tools_and_cordage() {
        let mut rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let building = &mut state.places[0].buildings[0];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        let sea = definition
            .methods
            .iter()
            .position(|method| method.id == "sea_fishing")
            .unwrap();
        building.method_levels.fill(0);
        building.method_levels[sea] = 1;
        building.level_records[0].method = u32::try_from(sea).unwrap();
        building.level_records[0].ground = None;
        let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
        let needs = schedule_levels(
            definition,
            building,
            &pools,
            &[6],
            Period {
                day_scale: 1,
                month_days: 31,
                year_days: 365,
                closes_year: false,
            },
        )
        .unwrap();
        assert_eq!(
            needs
                .iter()
                .find(|need| need.class == "tools")
                .unwrap()
                .amount,
            q(306, 1000)
        );
        assert_eq!(
            needs
                .iter()
                .find(|need| need.class == "cordage")
                .unwrap()
                .amount,
            q(1699, 1000)
        );
    }

    #[test]
    fn tools_take_remaining_stock_first_and_shortage_has_a_floor() {
        let rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let mut stock = vec![q(0, 1); rules.goods.len()];
        // The recipe has already taken 0.6 of the only load.
        stock[wood] = q(2, 5);
        let needs = [
            Need {
                level: 0,
                class: "container".into(),
                amount: q(1, 10),
            },
            Need {
                level: 1,
                class: "tools".into(),
                amount: q(1, 2),
            },
        ];
        let allocation = allocate(&rules, &prices, &mut stock, &needs).unwrap();
        assert_eq!(allocation[1].drawn[wood], q(2, 5));
        assert_eq!(allocation[1].factor, q(4, 5));
        assert_eq!(allocation[0].drawn[wood], q(0, 1));
        assert_eq!(allocation[0].factor, q(4, 5));
        assert_eq!(
            level_factors(2, &needs, &allocation).unwrap(),
            [q(4, 5), q(4, 5)]
        );
        stock[wood] = q(2, 5);
        let exact = allocate(
            &rules,
            &prices,
            &mut stock,
            &[Need {
                level: 0,
                class: "tools".into(),
                amount: q(2, 5),
            }],
        )
        .unwrap();
        assert_eq!(exact[0].factor, q(1, 1));
        stock[wood] = q(8999, 10000);
        let partial = allocate(
            &rules,
            &prices,
            &mut stock,
            &[Need {
                level: 0,
                class: "tools".into(),
                amount: q(1, 1),
            }],
        )
        .unwrap();
        assert_eq!(partial[0].factor, q(899, 1000));
    }

    #[test]
    fn building_allocation_uses_the_pantry_and_preserves_survival_stock() {
        let mut rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let building = &mut state.places[0].buildings[0];
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        let prices = rules
            .goods
            .iter()
            .map(|good| good.base_price)
            .collect::<Vec<_>>();
        building.stock.fill(0);
        building.stock[wood] = 2;
        building
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 400);
        let mut reserved = vec![0; rules.goods.len()];
        reserved[wood] = 1;
        let needs = [Need {
            level: 0,
            class: "tools".into(),
            amount: q(1, 2),
        }];
        let result = allocate_building(&rules, &prices, building, &reserved, &needs).unwrap();
        assert_eq!(result[0].factor, q(1, 1));
        assert_eq!(building.stock[wood], 1);
        assert_eq!(building.recipe_state.pantry_milli["hardwood"], 900);
        let result = allocate_building(&rules, &prices, building, &reserved, &needs).unwrap();
        assert_eq!(result[0].factor, q(1, 1));
        assert_eq!(building.stock[wood], 1);
        assert_eq!(building.recipe_state.pantry_milli["hardwood"], 400);
        let result = allocate_building(&rules, &prices, building, &reserved, &needs).unwrap();
        assert_eq!(result[0].factor, q(4, 5));
        assert_eq!(building.stock[wood], 1);
        assert_eq!(building.recipe_state.pantry_milli["hardwood"], 0);
        building.stock[wood] = 2;
        let two = [
            Need {
                level: 1,
                class: "tools".into(),
                amount: q(2, 5),
            },
            Need {
                level: 0,
                class: "tools".into(),
                amount: q(2, 5),
            },
        ];
        let result = allocate_building(&rules, &prices, building, &reserved, &two).unwrap();
        assert_eq!((result[0].opened[wood], result[1].opened[wood]), (0, 1));
        assert_eq!(building.recipe_state.pantry_milli["hardwood"], 200);
    }
}
