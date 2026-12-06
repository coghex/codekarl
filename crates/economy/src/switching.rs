use super::bigint::Big;
use std::cmp::Ordering;

/// A nonnegative exact quantity, reduced to lowest terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fraction {
    /// Numerator in lowest terms.
    pub numerator: Big,
    /// Positive denominator in lowest terms.
    pub denominator: Big,
}
impl Fraction {
    #[expect(
        clippy::needless_pass_by_value,
        reason = "Callers construct these integers for reduction and hand ownership to the fraction."
    )]
    fn new(numerator: Big, denominator: Big) -> Self {
        assert_ne!(denominator, Big::default());
        // Most quantities fit 128 bits, where the reduction is a few machine divisions.
        if let (Some(n), Some(d)) = (numerator.to_u128(), denominator.to_u128()) {
            let (mut a, mut b) = (n, d);
            while b != 0 {
                (a, b) = (b, a % b);
            }
            return Self {
                numerator: Big::new(n / a),
                denominator: Big::new(d / a),
            };
        }
        let mut a = numerator.clone();
        let mut b = denominator.clone();
        while b != Big::default() {
            let r = a.divmod(&b).1;
            a = b;
            b = r;
        }
        Self {
            numerator: numerator.divmod(&a).0,
            denominator: denominator.divmod(&a).0,
        }
    }
    fn integer(n: u128) -> Self {
        Self {
            numerator: Big::new(n),
            denominator: Big::new(1),
        }
    }
    fn ratio(n: u128, d: u128) -> Self {
        Self::new(Big::new(n), Big::new(d))
    }
    fn add(&self, other: &Self) -> Self {
        Self::new(
            self.numerator
                .mul(&other.denominator)
                .add(&other.numerator.mul(&self.denominator)),
            self.denominator.mul(&other.denominator),
        )
    }
    fn sub(&self, other: &Self) -> Option<Self> {
        self.numerator
            .mul(&other.denominator)
            .sub(&other.numerator.mul(&self.denominator))
            .map(|n| Self::new(n, self.denominator.mul(&other.denominator)))
    }
    fn mul(&self, other: &Self) -> Self {
        Self::new(
            self.numerator.mul(&other.numerator),
            self.denominator.mul(&other.denominator),
        )
    }
    fn div(&self, other: &Self) -> Self {
        Self::new(
            self.numerator.mul(&other.denominator),
            self.denominator.mul(&other.numerator),
        )
    }
    fn cmp(&self, other: &Self) -> Ordering {
        self.numerator
            .mul(&other.denominator)
            .cmp(&other.numerator.mul(&self.denominator))
    }
    fn min(&self, other: &Self) -> Self {
        if self.cmp(other) == Ordering::Greater {
            other.clone()
        } else {
            self.clone()
        }
    }
    fn saturating_sub(&self, other: &Self) -> Self {
        self.sub(other).unwrap_or_else(|| Self::integer(0))
    }
}

/// An exact signed difference, with a single representation of zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedFraction {
    /// Whether the value is below zero.
    pub negative: bool,
    /// Absolute value.
    pub magnitude: Fraction,
}
impl SignedFraction {
    fn from_rational(value: &num_rational::BigRational) -> Self {
        let (sign, numerator) = value.numer().to_bytes_le();
        let (_, denominator) = value.denom().to_bytes_le();
        Self {
            negative: sign == num_bigint::Sign::Minus,
            magnitude: Fraction::new(
                Big::from_le_bytes(&numerator),
                Big::from_le_bytes(&denominator),
            ),
        }
    }
    fn add(&self, other: &Self) -> Self {
        match (self.negative, other.negative) {
            (false, false) => {
                Self::difference(&self.magnitude.add(&other.magnitude), &Fraction::integer(0))
            }
            (true, true) => {
                Self::difference(&Fraction::integer(0), &self.magnitude.add(&other.magnitude))
            }
            (false, true) => Self::difference(&self.magnitude, &other.magnitude),
            (true, false) => Self::difference(&other.magnitude, &self.magnitude),
        }
    }
    fn difference(a: &Fraction, b: &Fraction) -> Self {
        if let Some(magnitude) = a.sub(b) {
            Self {
                negative: false,
                magnitude,
            }
        } else {
            Self {
                negative: true,
                magnitude: b.sub(a).expect("ordered"),
            }
        }
    }
    fn positive(&self) -> bool {
        !self.negative && self.magnitude.numerator != Big::default()
    }
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (true, true) => other.magnitude.cmp(&self.magnitude),
            (false, false) => self.magnitude.cmp(&other.magnitude),
        }
    }
}

use super::{
    BuildingState, BuildingType, DataError, Date, LandCounts, LevelRecord, LookCadence, Method,
    PlaceState, PopState, Rules,
};
use super::{
    add_counter_units, building_job_pools, choose_terrain, derive_level_sums, give, good_staffing,
    herd_supplies, manager_factor, mean_fertility, method_suitability_pm, missing_data,
    mul_div_floor, pool_staffing, seasonal_accounts, settle_overflow,
};
use std::collections::BTreeMap;

fn look_on_day(
    cadence: LookCadence,
    place_id: &str,
    building_index: usize,
    date: Date,
) -> Result<bool, DataError> {
    let (first, last) = match cadence {
        LookCadence::Winter if date.month >= 11 => (11, 12),
        LookCadence::Winter if date.month == 1 => (1, 1),
        LookCadence::None | LookCadence::Winter => return Ok(false),
        LookCadence::Quarterly => {
            if !(1..=12).contains(&date.month) {
                return Err(missing_data("look.date".into(), "invalid month"));
            }
            let first = ((date.month - 1) / 3) * 3 + 1;
            (first, first + 2)
        }
    };
    let length = |year, month| {
        super::days_in_month(year, month)
            .map(u64::from)
            .map_err(|error| missing_data("look.date".into(), &error.to_string()))
    };
    let month_length = length(date.year, date.month)?;
    if date.day == 0 || u64::from(date.day) > month_length {
        return Err(missing_data("look.date".into(), "invalid day"));
    }
    let (offset, total) = if cadence == LookCadence::Winter {
        let offset = match date.month {
            11 => 0,
            12 => 30,
            1 => 61,
            _ => unreachable!(),
        };
        (offset + u64::from(date.day - 1), 92)
    } else {
        let mut before = 0;
        let mut total = 0;
        for month in first..=last {
            let days = length(date.year, month)?;
            total += days;
            if month < date.month {
                before += days;
            }
        }
        (before + u64::from(date.day - 1), total)
    };
    let key = format!("{place_id}/{building_index}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    Ok(key % total == offset)
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// One possible move and its exact score.
pub struct MoveLook {
    /// Stable level number.
    pub level: u32,
    /// Target method index.
    pub method: usize,
    /// Target ground, or none at sea.
    pub ground: Option<String>,
    /// Multiple-source or multi-level transition, when not a one-for-one move.
    pub plan: Option<MovePlan>,
    /// Value of the current method.
    pub staying: Fraction,
    /// Value of the alternative.
    pub switching: Fraction,
    /// Value of work lost.
    pub unpaid: Fraction,
    /// Value lost during the first year.
    pub slow_start: Fraction,
    /// Net loss of animals or founder cost.
    pub herd_cost: Fraction,
    /// Gain after losses and the margin.
    pub surplus: SignedFraction,
}
#[derive(Clone, Debug, PartialEq, Eq)]
/// The sources removed and destination grounds created by a capacity move.
pub struct MovePlan {
    /// Existing record numbers to remove.
    pub sources: Vec<u32>,
    /// Ground for each newly created level.
    pub grounds: Vec<Option<String>>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
/// Every tried move and the index of the best passing move, if any.
pub struct Look {
    /// Moves tried, in tie-break order.
    pub moves: Vec<MoveLook>,
    /// Index of the best passing move.
    pub answer: Option<usize>,
}

fn definition<'a>(
    rules: &'a Rules,
    building: &BuildingState,
) -> Result<&'a BuildingType, DataError> {
    rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data(format!("buildings.{}", building.kind), "definition missing"))
}
fn staffing(
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
) -> Result<(u64, u64, u64), DataError> {
    let positions = super::working_method_levels(building)?
        .into_iter()
        .map(u64::from)
        .sum();
    let workers = building
        .employment
        .iter()
        .try_fold(0_u64, |sum, entry| sum.checked_add(entry.workers))
        .ok_or_else(|| missing_data("employment".into(), "worker count overflow"))?;
    let efficiency = manager_factor(def, building, &vec![0; place.pops.len()], 1)?;
    Ok((workers, positions, efficiency))
}
fn amount(n: &[u128], d: &[u128]) -> Fraction {
    Fraction::new(super::bigint::product(n), super::bigint::product(d))
}
fn forecast_staffing(
    def: &BuildingType,
    building: &BuildingState,
    method: &Method,
    good: &str,
    levels: &[u32],
) -> Result<(u64, u64), DataError> {
    let current = building_job_pools(def, &super::working_method_levels(building)?)?;
    let future = building_job_pools(def, levels)?;
    let staffed = pool_staffing(
        &current,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?;
    if let Some(id) = method.made_by.get(good) {
        if let Some(target) = future.iter().find(|pool| pool.job.id == *id)
            && let Some(index) = current.iter().position(|pool| pool.job.id == *id)
        {
            return Ok((staffed[index].min(target.places), target.places));
        }
    } else {
        let capacity = future
            .iter()
            .filter(|pool| !pool.job.manager)
            .try_fold(0_u64, |sum, pool| sum.checked_add(pool.places))
            .ok_or_else(|| missing_data("look.jobs".into(), "capacity overflow"))?;
        let filled = current
            .iter()
            .zip(&staffed)
            .filter(|(pool, _)| !pool.job.manager)
            .try_fold(0_u64, |sum, (_, count)| sum.checked_add(*count))
            .ok_or_else(|| missing_data("look.jobs".into(), "staffing overflow"))?;
        return Ok((filled.min(capacity), capacity));
    }
    let ordinary = current
        .iter()
        .zip(&staffed)
        .filter(|(pool, _)| !pool.job.manager)
        .try_fold((0_u64, 0_u64), |(filled, places), (pool, count)| {
            Some((
                filled.checked_add(*count)?,
                places.checked_add(pool.places)?,
            ))
        })
        .ok_or_else(|| missing_data("look.jobs".into(), "staffing overflow"))?;
    Ok(ordinary)
}

// Forecast only hires into jobs new to the building; transfers themselves are exact.
#[cfg(test)]
fn projected_staffing(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    levels: &[u32],
) -> Result<(Vec<super::JobPool>, Vec<Fraction>, Fraction), DataError> {
    let mut before = building.clone();
    before.method_levels.resize(def.methods.len(), 0);
    let mut exact = before.clone();
    exact.method_levels = levels.to_vec();
    exact.method_levels.resize(def.methods.len(), 0);
    let mut pops = place.pops.clone();
    trim_jobs(rules, &place.prices_milli, &mut pops, &mut exact, def, 0)?;
    projected_staffing_candidate(place, &before, def, &exact)
}

fn projected_staffing_candidate(
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    exact: &BuildingState,
) -> Result<(Vec<super::JobPool>, Vec<Fraction>, Fraction), DataError> {
    let before = building_job_pools(def, &super::working_method_levels(building)?)?;
    let current = pool_staffing(
        &before,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?;
    let (filled, places) = before
        .iter()
        .zip(&current)
        .filter(|(p, _)| !p.job.manager)
        .try_fold((0_u64, 0_u64), |(f, p), (pool, count)| {
            Some((f.checked_add(*count)?, p.checked_add(pool.places)?))
        })
        .ok_or_else(|| missing_data("look.jobs".into(), "staffing overflow"))?;
    let levels = super::working_method_levels(exact)?;
    let pools = building_job_pools(def, &levels)?;
    let counts = pool_staffing(
        &pools,
        &exact.employment,
        &vec![0; exact.employment.len()],
        1,
    )?;
    let mut forecast = pools
        .iter()
        .zip(&counts)
        .map(|(pool, &count)| {
            let actual = Fraction::integer(u128::from(count));
            if places > 0 && !before.iter().any(|old| old.job.id == pool.job.id) {
                actual.add(&Fraction::ratio(
                    u128::from(pool.places - count) * u128::from(filled),
                    u128::from(places),
                ))
            } else {
                actual
            }
        })
        .collect::<Vec<_>>();
    if places == 0 {
        let mut unemployed = place
            .pops
            .iter()
            .enumerate()
            .map(|(index, pop)| {
                let all = pop
                    .employment
                    .iter()
                    .fold(0_u64, |sum, entry| sum.saturating_add(entry.workers));
                let old = building
                    .employment
                    .get(index)
                    .map_or(0, |entry| entry.workers);
                let after = exact.employment.get(index).map_or(0, |entry| entry.workers);
                pop.workers
                    .saturating_sub(all.saturating_sub(old).saturating_add(after))
            })
            .collect::<Vec<_>>();
        for (index, pool) in pools.iter().enumerate() {
            let mut open = pool.places.saturating_sub(counts[index]);
            for kind in &pool.job.pop_types {
                for (pop_index, pop) in place.pops.iter().enumerate() {
                    if &pop.kind == kind {
                        let take = open.min(unemployed[pop_index]);
                        unemployed[pop_index] -= take;
                        open -= take;
                        forecast[index] = forecast[index].add(&Fraction::integer(u128::from(take)));
                    }
                }
            }
        }
    }
    let managers = pools
        .iter()
        .zip(&forecast)
        .filter(|(pool, _)| pool.job.manager)
        .fold(Fraction::integer(0), |sum, (_, count)| sum.add(count));
    let total_levels = levels
        .iter()
        .zip(&def.methods)
        .filter(|(_, method)| method.jobs.iter().any(|job| job.manager))
        .map(|(&count, _)| u64::from(count))
        .sum::<u64>();
    let factor = if pools.iter().any(|pool| pool.job.manager) && total_levels > 0 {
        let missing = Fraction::integer(u128::from(total_levels)).saturating_sub(&managers);
        let penalty = missing.mul(&Fraction::ratio(
            u128::from(def.penalty_pm),
            u128::from(total_levels),
        ));
        let rounded = penalty.numerator.divmod(&penalty.denominator).0;
        Fraction::integer(1000).saturating_sub(&Fraction::new(rounded, Big::new(1)))
    } else {
        Fraction::integer(1000)
    };
    Ok((pools, forecast, factor))
}

#[expect(
    clippy::too_many_arguments,
    reason = "The formula needs the place, level and alternative at a stated moment."
)]
#[expect(
    clippy::too_many_lines,
    reason = "The output and the fixed by-products share one staffing and seasonal projection."
)]
fn output(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    method: &Method,
    ground: Option<&str>,
    paydays: u8,
    month: u8,
    quality: u16,
    full: bool,
    candidate: Option<&BuildingState>,
) -> Result<Vec<Fraction>, DataError> {
    let mut values = vec![Fraction::integer(0); rules.goods.len()];
    let (_, _, efficiency) = staffing(place, building, def)?;
    let projection = candidate
        .map(|exact| projected_staffing_candidate(place, building, def, exact))
        .transpose()?;
    // The annual output, then the fixed by-products (CK-495), which no ground, fertility or water changes.
    let entries = method
        .annual_output
        .iter()
        .map(|(good, annual)| (good, annual, false))
        .chain(
            method
                .byproducts
                .iter()
                .map(|(good, annual)| (good, annual, true)),
        );
    for (good, annual, fixed) in entries {
        let (workers, positions, factor) = if let Some((pools, forecast, factor)) = &projection {
            let selected = pools
                .iter()
                .zip(forecast)
                .filter(|(pool, _)| {
                    method
                        .made_by
                        .get(good)
                        .map_or(!pool.job.manager, |id| *id == pool.job.id)
                })
                .collect::<Vec<_>>();
            let workers = selected
                .iter()
                .fold(Fraction::integer(0), |sum, (_, count)| sum.add(count));
            let places = selected
                .iter()
                .try_fold(0_u64, |sum, (pool, _)| sum.checked_add(pool.places))
                .ok_or_else(|| missing_data("look.jobs".into(), "capacity overflow"))?;
            (workers, places, factor.clone())
        } else {
            let (workers, places) = forecast_staffing(
                def,
                building,
                method,
                good,
                &super::working_method_levels(building)?,
            )?;
            (
                Fraction::integer(u128::from(workers)),
                places,
                Fraction::integer(u128::from(efficiency)),
            )
        };
        if positions == 0 {
            continue;
        }
        if herd_supplies(rules, def, good) {
            continue;
        }
        let index = rules
            .goods
            .iter()
            .position(|g| g.id == *good)
            .ok_or_else(|| missing_data(format!("goods.{good}"), "missing good"))?;
        let key = if ["oats", "barley", "peas_beans"].contains(&good.as_str()) {
            "grain"
        } else {
            good.as_str()
        };
        let season = rules
            .seasons
            .get(key)
            .ok_or_else(|| missing_data(format!("seasons.{key}"), "season missing"))?;
        let mut seasonal_weight = 0u128;
        for next in 1..=12u8 {
            let count = if full {
                13
            } else {
                paydays.saturating_add(next).min(13)
            };
            let m = usize::from((month - 1 + (next - 1)) % 12);
            seasonal_weight += u128::from(count - 1) * u128::from(season[m]);
        }
        let suitability = if fixed {
            1000
        } else {
            method_suitability_pm(rules, def, method, good, ground)
        };
        let (q, reference) = if method.resource == "usable_land" && !fixed {
            (quality, rules.fertility_reference_pm)
        } else {
            (1, 1)
        };
        let (annual_numerator, annual_denominator) = if fixed {
            (u128::from(*annual), 1)
        } else {
            super::water::annual_mean(&method.id, good, *annual, &place.waters)
        };
        values[index] = amount(
            &[
                annual_numerator,
                u128::from(suitability),
                1,
                1,
                u128::from(q),
                seasonal_weight,
            ],
            &[
                1000,
                u128::from(positions),
                1000,
                u128::from(reference),
                12,
                1000,
                annual_denominator,
            ],
        )
        .mul(&workers)
        .mul(&factor);
    }
    add_weight_byproducts(rules, method, &mut values)?;
    Ok(values)
}

/// The goods a method makes of the weight of the grain it harvests (CK-495: straw), added to the values of its output: the weight of each
/// grain's value at the ratio, in units of the good.
fn add_weight_byproducts(
    rules: &Rules,
    method: &Method,
    values: &mut [Fraction],
) -> Result<(), DataError> {
    for byproduct in &method.weight_byproducts {
        let index = rules
            .goods
            .iter()
            .position(|good| good.id == byproduct.good)
            .ok_or_else(|| missing_data(format!("goods.{}", byproduct.good), "missing good"))?;
        let weight = u128::from(rules.goods[index].weight_g);
        if weight == 0 {
            continue;
        }
        for from in &byproduct.from {
            let from_index = rules
                .goods
                .iter()
                .position(|good| good.id == *from)
                .ok_or_else(|| missing_data(format!("goods.{from}"), "missing good"))?;
            let made = values[from_index].mul(&Fraction::ratio(
                u128::from(rules.goods[from_index].weight_g) * u128::from(byproduct.ratio_pm),
                1000 * weight,
            ));
            values[index] = values[index].add(&made);
        }
    }
    Ok(())
}
#[expect(
    clippy::unnecessary_wraps,
    reason = "Forecast callers share a fallible interface"
)]
fn herd_output(
    rules: &Rules,
    _place: &PlaceState,
    _building: &BuildingState,
    _def: &BuildingType,
    _heads: &[u64],
    _candidate_factor: Option<&Fraction>,
) -> Result<Vec<Fraction>, DataError> {
    Ok(vec![Fraction::integer(0); rules.goods.len()])
}

/// Project whole-head natural change over the next twelve paydays.
#[cfg(test)]
fn natural_herd_value(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    month: u8,
    prices: &[u64],
) -> Result<SignedFraction, DataError> {
    let rooms = super::herd_rooms(rules, building)?;
    let limits = super::herd_maximums(rules, building)?;
    let pools = building_job_pools(def, &super::working_method_levels(building)?)?;
    let staffed = pool_staffing(
        &pools,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?;
    let manager = manager_factor(def, building, &vec![0; place.pops.len()], 1)?;
    let season = rules
        .seasons
        .get("herd_births")
        .ok_or_else(|| missing_data("seasons.herd_births".into(), "missing season"))?;
    let mut heads = building.herds.clone();
    let mut births = building.herd_birth_carries.clone();
    let mut deaths = building.herd_death_carries.clone();
    let mut gain = Fraction::integer(0);
    let mut loss = Fraction::integer(0);
    for offset in 0..12_u8 {
        let settled_month = (month - 1 + offset) % 12;
        for (index, species) in rules.herd_species.iter().enumerate() {
            let Some(room) = rooms[index] else { continue };
            let old = *heads
                .get(index)
                .ok_or_else(|| missing_data("look.herds".into(), "head dimensions do not match"))?;
            let standing = building
                .level_records
                .iter()
                .filter(|record| {
                    def.methods
                        .get(record.method as usize)
                        .is_some_and(|method| {
                            method.herding.as_deref() == Some(species.animal.as_str())
                        })
                })
                .count() as u64;
            let grazing = if standing == 0 {
                0
            } else {
                building.herd_grazing_sums[index] / standing
            };
            let care =
                super::herding_care(def, building, &pools, &staffed, &species.animal, 1, manager)?;
            let result = super::herd::step(&super::herd::Step {
                heads: old,
                room,
                soft_limit: limits[index].unwrap_or(0),
                births_pm_year: species.births_pm_year,
                deaths_pm_year: species.deaths_pm_year,
                grazing_pm: grazing,
                birth_season_pm: u64::from(season[usize::from(settled_month)]),
                care: &care,
                birth_carry: births[index],
                death_carry: deaths[index],
            })?;
            let good = rules
                .goods
                .iter()
                .position(|good| good.id == species.animal)
                .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
            let price = *prices
                .get(good)
                .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
            gain = gain.add(&Fraction::integer(
                u128::from(result.births) * u128::from(price),
            ));
            loss = loss.add(&Fraction::integer(
                u128::from(result.deaths) * u128::from(price),
            ));
            heads[index] = result.heads;
            births[index] = result.birth_carry;
            deaths[index] = result.death_carry;
        }
    }
    Ok(SignedFraction::difference(&gain, &loss))
}

#[derive(Clone)]
struct JointProjection {
    output: Vec<Fraction>,
    lost_mature: Vec<Fraction>,
    lost_mature_by_level: Vec<Vec<Fraction>>,
    lost_ramped: Vec<Fraction>,
    lost_ramped_by_level: Vec<Vec<Fraction>>,
    debit: Fraction,
    growth: SignedFraction,
}

struct LookUpkeep<'a> {
    place: &'a PlaceState,
    quality: u16,
    reserved: &'a [u64],
}

#[expect(
    clippy::too_many_arguments,
    reason = "A look month uses the frozen candidate's staffing and level maturity."
)]
fn look_month_output(
    rules: &Rules,
    place: &PlaceState,
    def: &BuildingType,
    record: &LevelRecord,
    pools: &[super::JobPool],
    staffed: &[num_rational::BigRational],
    manager: u64,
    month: u8,
    quality: u16,
    count: u8,
) -> Result<Vec<Fraction>, DataError> {
    let mut values = vec![Fraction::integer(0); rules.goods.len()];
    let method = def
        .methods
        .get(record.method as usize)
        .ok_or_else(|| missing_data("look.upkeep".into(), "unknown method"))?;
    if record.paused {
        return Ok(values);
    }
    // The annual output, then the fixed by-products (CK-495), which an upkeep shortage reduces with the rest of the level's output.
    let entries = method
        .annual_output
        .iter()
        .map(|(good, annual)| (good, annual, false))
        .chain(
            method
                .byproducts
                .iter()
                .map(|(good, annual)| (good, annual, true)),
        );
    for (good, annual, fixed) in entries {
        if herd_supplies(rules, def, good) {
            continue;
        }
        let index = rules
            .goods
            .iter()
            .position(|item| item.id == *good)
            .ok_or_else(|| missing_data("look.upkeep".into(), "unknown output"))?;
        let selected = method.made_by.get(good);
        let mut workers = num_rational::BigRational::from_integer(0.into());
        let mut places = 0_u64;
        for (pool, count) in pools.iter().zip(staffed) {
            if selected.map_or(!pool.job.manager, |id| *id == pool.job.id) {
                workers += count;
                places = places
                    .checked_add(pool.places)
                    .ok_or_else(|| missing_data("look.upkeep".into(), "capacity overflow"))?;
            }
        }
        if places == 0 {
            continue;
        }
        let key = if ["oats", "barley", "peas_beans"].contains(&good.as_str()) {
            "grain"
        } else {
            good.as_str()
        };
        let share = *rules
            .seasons
            .get(key)
            .and_then(|values| values.get(usize::from(month - 1)))
            .ok_or_else(|| missing_data("look.upkeep".into(), "missing output season"))?;
        let suitability = if fixed {
            1000
        } else {
            method_suitability_pm(rules, def, method, good, record.ground.as_deref())
        };
        let (q, reference) = if method.resource == "usable_land" && !fixed {
            (quality, rules.fertility_reference_pm)
        } else {
            (1, 1)
        };
        let (annual_numerator, annual_denominator) = if fixed {
            (u128::from(*annual), 1)
        } else {
            super::water::annual_mean(&method.id, good, *annual, &place.waters)
        };
        values[index] = amount(
            &[
                annual_numerator,
                u128::from(suitability),
                u128::from(q),
                u128::from(count.saturating_sub(1)),
                u128::from(share),
            ],
            &[
                1000,
                u128::from(places),
                1000,
                u128::from(reference),
                12,
                1000,
                annual_denominator,
            ],
        )
        .mul(&SignedFraction::from_rational(&workers).magnitude)
        .mul(&Fraction::integer(u128::from(manager)));
    }
    add_weight_byproducts(rules, method, &mut values)?;
    Ok(values)
}

fn as_rational(value: &Fraction) -> num_rational::BigRational {
    let n =
        num_bigint::BigInt::from_bytes_le(num_bigint::Sign::Plus, &value.numerator.to_le_bytes());
    let d =
        num_bigint::BigInt::from_bytes_le(num_bigint::Sign::Plus, &value.denominator.to_le_bytes());
    num_rational::BigRational::new(n, d)
}

#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "Tests exercise the joint projection without upkeep context."
)]
fn joint_projection(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    pools: &[super::JobPool],
    staffed: &[num_rational::BigRational],
    manager: u64,
    year: u16,
    month: u8,
    prices: &[u64],
) -> Result<JointProjection, DataError> {
    joint_projection_with_upkeep(
        rules, building, def, pools, staffed, manager, year, month, prices, None,
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The projection advances one frozen staffing, herd and input snapshot month by month."
)]
fn joint_projection_with_upkeep(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    pools: &[super::JobPool],
    staffed: &[num_rational::BigRational],
    manager: u64,
    mut year: u16,
    mut month: u8,
    prices: &[u64],
    upkeep: Option<&LookUpkeep<'_>>,
) -> Result<JointProjection, DataError> {
    let mut projected = building.clone();
    if let Some(context) = upkeep {
        if context.reserved.len() != projected.stock.len() {
            return Err(missing_data(
                "look.upkeep".into(),
                "reserve dimensions differ",
            ));
        }
        for (stock, &reserved) in projected.stock.iter_mut().zip(context.reserved) {
            *stock = stock.checked_sub(reserved).ok_or_else(|| {
                missing_data("look.upkeep".into(), "survival reserve exceeds stock")
            })?;
        }
    }
    projected.recipe_state.output_milli.clear();
    projected.recipe_state.output_fractions.clear();
    let rooms = super::herd_rooms(rules, &projected)?;
    let limits = super::herding_soft_maximums_exact(rules, def, &projected, pools, staffed)?;
    let season = rules
        .seasons
        .get("herd_births")
        .ok_or_else(|| missing_data("seasons.herd_births".into(), "missing season"))?;
    let mut output = vec![Fraction::integer(0); rules.goods.len()];
    let mut lost_mature = output.clone();
    let mut lost_mature_by_level = vec![output.clone(); projected.level_records.len()];
    let mut lost_ramped = output.clone();
    let mut lost_ramped_by_level = vec![output.clone(); projected.level_records.len()];
    let mut debit = Fraction::integer(0);
    let mut births_value = Fraction::integer(0);
    let mut deaths_value = Fraction::integer(0);
    // With no heads, unfinished carcass or ordinary-stock recipe, no animal product or growth can arise.
    if upkeep.is_none()
        && (1..=12).contains(&month)
        && (year < u16::MAX || month == 1)
        && season.len() == 12
        && projected.herds.len() == rules.herd_species.len()
        && projected.herd_birth_carries.len() == rules.herd_species.len()
        && projected.herd_death_carries.len() == rules.herd_species.len()
        && prices.len() == rules.goods.len()
        && rules
            .herd_species
            .iter()
            .all(|species| rules.goods.iter().any(|good| good.id == species.animal))
        && projected.herds.iter().all(|heads| *heads == 0)
        && projected.recipe_state.work_in_hand.is_empty()
        && def
            .methods
            .iter()
            .flat_map(|method| &method.recipes)
            .all(|recipe| {
                !matches!(
                    recipe.input,
                    super::RecipeInput::Good(_) | super::RecipeInput::Class(_)
                )
            })
    {
        return Ok(JointProjection {
            output,
            lost_mature,
            lost_mature_by_level,
            lost_ramped,
            lost_ramped_by_level,
            debit,
            growth: SignedFraction::difference(&births_value, &deaths_value),
        });
    }
    // Staffing, standing records and grazing do not change inside this projection.
    let mut herd_factors = Vec::with_capacity(rules.herd_species.len());
    for (index, species) in rules.herd_species.iter().enumerate() {
        if rooms[index].is_none() {
            herd_factors.push(None);
            continue;
        }
        let standing = projected
            .level_records
            .iter()
            .filter(|record| {
                def.methods
                    .get(record.method as usize)
                    .is_some_and(|method| {
                        method.herding.as_deref() == Some(species.animal.as_str())
                    })
            })
            .count() as u64;
        let grazing = if standing == 0 {
            0
        } else {
            projected.herd_grazing_sums[index] / standing
        };
        let care = super::herding_care_exact(
            def,
            &projected,
            pools,
            staffed,
            &species.animal,
            1,
            manager,
        )?;
        herd_factors.push(Some((grazing, care)));
    }
    for step in 0..12 {
        for (index, species) in rules.herd_species.iter().enumerate() {
            let Some(room) = rooms[index] else { continue };
            let heads = *projected
                .herds
                .get(index)
                .ok_or_else(|| missing_data("look.herds".into(), "head dimensions do not match"))?;
            let (grazing, care) = herd_factors[index].as_ref().expect("room has factors");
            let result = super::herd::step(&super::herd::Step {
                heads,
                room,
                soft_limit: limits[index].unwrap_or(0),
                births_pm_year: species.births_pm_year,
                deaths_pm_year: species.deaths_pm_year,
                grazing_pm: *grazing,
                birth_season_pm: u64::from(season[usize::from(month - 1)]),
                care,
                birth_carry: projected.herd_birth_carries[index],
                death_carry: projected.herd_death_carries[index],
            })?;
            let animal = rules
                .goods
                .iter()
                .position(|good| good.id == species.animal)
                .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
            let price = *prices
                .get(animal)
                .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
            births_value = births_value.add(&Fraction::integer(
                u128::from(result.births) * u128::from(price),
            ));
            deaths_value = deaths_value.add(&Fraction::integer(
                u128::from(result.deaths) * u128::from(price),
            ));
            if !species.shearing_months.is_empty() {
                let fleece = projected
                    .recipe_state
                    .fleece
                    .get(&species.animal)
                    .copied()
                    .unwrap_or(0);
                let fleece =
                    super::herd::grow_fleece(fleece, heads, &result, room, *grazing, care)?;
                projected
                    .recipe_state
                    .fleece
                    .insert(species.animal.clone(), fleece);
            }
            projected.herds[index] = result.heads;
            projected.herd_birth_carries[index] = result.birth_carry;
            projected.herd_death_carries[index] = result.death_carry;
        }
        let days = u64::from(
            ck_sim::days_in_month(year, month)
                .map_err(|error| missing_data("look.month".into(), &error.to_string()))?,
        );
        let mut made = vec![0_u64; rules.goods.len()];
        let mut opened = vec![0_u64; rules.goods.len()];
        let mut slaughter = vec![0_u64; rules.herd_species.len()];
        let mut head_months = (0..rules.herd_species.len())
            .map(|index| {
                num_rational::BigRational::from_integer(
                    projected.herds.get(index).copied().unwrap_or(0).into(),
                )
            })
            .collect::<Vec<_>>();
        let mut nominal = vec![BTreeMap::new(); projected.level_records.len()];
        super::recipe::settle_all_exact_with_nominal(
            rules,
            def,
            &mut projected,
            pools,
            staffed,
            1,
            days,
            manager,
            month,
            prices,
            &mut made,
            &mut opened,
            &mut slaughter,
            &mut head_months,
            &limits,
            None,
            None,
            None,
            upkeep.map(|_| nominal.as_mut_slice()),
        )?;
        if let Some(context) = upkeep {
            use num_rational::BigRational;
            let upkeep_month = month;
            let upkeep_year = year;
            let upkeep_days = u64::from(
                ck_sim::days_in_month(upkeep_year, upkeep_month)
                    .map_err(|error| missing_data("look.upkeep".into(), &error.to_string()))?,
            );
            let year_days = if ck_sim::days_in_month(upkeep_year, 2)
                .map_err(|error| missing_data("look.upkeep".into(), &error.to_string()))?
                == 29
            {
                366
            } else {
                365
            };
            if step == 0 && upkeep_month == 1 {
                for record in &mut projected.level_records {
                    record.upkeep_year.clear();
                }
            }
            let mut needs = super::upkeep::schedule_levels_exact(
                def,
                &mut projected,
                pools,
                staffed,
                super::upkeep::Period {
                    day_scale: 1,
                    month_days: upkeep_days,
                    year_days,
                    closes_year: upkeep_month == 12,
                },
            )?;
            needs.extend(super::upkeep::container_needs(def, &projected, &nominal)?);
            let original = needs.clone();
            let mut dated = projected.clone();
            for record in &mut dated.level_records {
                record.paydays = record
                    .paydays
                    .saturating_add(u8::try_from(step + 1).unwrap_or(u8::MAX))
                    .min(13);
            }
            let forestry_nominal = super::forestry_level_nominal_exact(
                rules,
                def,
                &dated,
                pools,
                staffed,
                1,
                manager,
                upkeep_month,
            )?;
            let own_wood = super::upkeep::forestry_own_wood(
                rules,
                def,
                &projected,
                &forestry_nominal,
                &mut needs,
            )?;
            let allocations = super::upkeep::allocate_building(
                rules,
                prices,
                &mut projected,
                &vec![0; rules.goods.len()],
                &needs,
            )?;
            let factors = super::upkeep::factors_after_own_wood(
                nominal.len(),
                &original,
                &needs,
                &allocations,
            )?;
            for (index, record) in projected.level_records.iter().enumerate() {
                let mature = look_month_output(
                    rules,
                    context.place,
                    def,
                    record,
                    pools,
                    staffed,
                    manager,
                    upkeep_month,
                    context.quality,
                    13,
                )?;
                let count = record
                    .paydays
                    .saturating_add(u8::try_from(step + 1).unwrap_or(u8::MAX))
                    .min(13);
                let ramped = look_month_output(
                    rules,
                    context.place,
                    def,
                    record,
                    pools,
                    staffed,
                    manager,
                    upkeep_month,
                    context.quality,
                    count,
                )?;
                let loss_factor = SignedFraction::from_rational(
                    &(BigRational::from_integer(1.into()) - &factors[index]),
                )
                .magnitude;
                for good in 0..rules.goods.len() {
                    let mature_loss = mature[good].mul(&loss_factor);
                    lost_mature[good] = lost_mature[good].add(&mature_loss);
                    lost_mature_by_level[index][good] =
                        lost_mature_by_level[index][good].add(&mature_loss);
                    let loss = ramped[good].mul(&loss_factor);
                    lost_ramped[good] = lost_ramped[good].add(&loss);
                    lost_ramped_by_level[index][good] =
                        lost_ramped_by_level[index][good].add(&loss);
                }
                if own_wood[index] > BigRational::from_integer(0.into()) {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| good.id == "hardwood")
                        .ok_or_else(|| missing_data("look.upkeep".into(), "missing hardwood"))?;
                    let own = SignedFraction::from_rational(&(&own_wood[index] * &factors[index]))
                        .magnitude;
                    lost_mature[good] = lost_mature[good].add(&own);
                    lost_mature_by_level[index][good] = lost_mature_by_level[index][good].add(&own);
                    lost_ramped[good] = lost_ramped[good].add(&own);
                    lost_ramped_by_level[index][good] = lost_ramped_by_level[index][good].add(&own);
                }
            }
            for allocation in &allocations {
                for (&count, &price) in allocation.opened.iter().zip(prices) {
                    debit = debit.add(&Fraction::integer(u128::from(count) * u128::from(price)));
                }
            }
            for (id, milli) in super::upkeep::reduce_outputs(&nominal, &factors)? {
                super::recipe::credit_output(rules, &mut projected, &mut made, &id, milli)?;
            }
        }
        for (index, quantity) in made.into_iter().enumerate() {
            output[index] = output[index].add(&Fraction::integer(u128::from(quantity)));
            projected.stock[index] = projected.stock[index]
                .checked_add(quantity)
                .ok_or_else(|| missing_data("look.stock".into(), "stock overflow"))?;
            debit = debit.add(&Fraction::integer(
                u128::from(opened[index]) * u128::from(prices[index]),
            ));
        }
        for (index, count) in slaughter.into_iter().enumerate() {
            let animal = rules
                .goods
                .iter()
                .position(|good| good.id == rules.herd_species[index].animal)
                .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
            debit = debit.add(&Fraction::integer(
                u128::from(count) * u128::from(prices[animal]),
            ));
        }
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("look.month".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    for (index, good) in rules.goods.iter().enumerate() {
        let carry = projected
            .recipe_state
            .output_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        output[index] = output[index].add(&Fraction::ratio(u128::from(carry), 1000));
        let exact =
            super::recipe::fraction_value(projected.recipe_state.output_fractions.get(&good.id))?
                / num_bigint::BigInt::from(1000);
        output[index] = output[index].add(&SignedFraction::from_rational(&exact).magnitude);
    }
    Ok(JointProjection {
        output,
        lost_mature,
        lost_mature_by_level,
        lost_ramped,
        lost_ramped_by_level,
        debit,
        growth: SignedFraction::difference(&births_value, &deaths_value),
    })
}

fn current_joint_projection(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    year: u16,
    month: u8,
    prices: &[u64],
    context: &LookUpkeep<'_>,
) -> Result<JointProjection, DataError> {
    let pools = building_job_pools(def, &super::working_method_levels(building)?)?;
    let staffed = pool_staffing(
        &pools,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?
    .into_iter()
    .map(|count| num_rational::BigRational::from_integer(count.into()))
    .collect::<Vec<_>>();
    let manager = manager_factor(def, building, &vec![0; context.place.pops.len()], 1)?;
    joint_projection_with_upkeep(
        rules,
        building,
        def,
        &pools,
        &staffed,
        manager,
        year,
        month,
        prices,
        Some(context),
    )
}

fn positive_difference(left: &SignedFraction, right: &SignedFraction) -> Fraction {
    let negated = SignedFraction::difference(&Fraction::integer(0), &right.magnitude);
    let negated = if right.negative {
        SignedFraction::difference(&right.magnitude, &Fraction::integer(0))
    } else {
        negated
    };
    let difference = left.add(&negated);
    if difference.negative {
        Fraction::integer(0)
    } else {
        difference.magnitude
    }
}

#[derive(Clone)]
struct Wanted {
    goods: Vec<Fraction>,
    jobs: Vec<Fraction>,
    heat: Fraction,
}
/// What a place wants before anyone's output is counted, and the output of every level and herd it has.
struct WantedBase {
    goods: Vec<Fraction>,
    shortages: Vec<Fraction>,
    heat: Fraction,
    produced: Vec<Fraction>,
    joint_by_building: Vec<Option<JointProjection>>,
    survival_reserves: Vec<Vec<u64>>,
}
fn wanted_base(
    rules: &Rules,
    place: &PlaceState,
    jobs: &BTreeMap<String, u64>,
    month: u8,
    quality: u16,
    year: u16,
    prices: &[u64],
) -> Result<WantedBase, DataError> {
    let zero = Fraction::integer(0);
    let mut goods = vec![zero.clone(); rules.goods.len()];
    let mut shortages = vec![zero.clone(); rules.goods.len()];
    let mut heat = zero.clone();
    for pop in &place.pops {
        heat = heat.add(&amount(
            &[super::fuel::fuel_year_target(rules, place, pop)?],
            &[1000],
        ));
        let pop_orders = super::projected_pop_orders(rules, pop)?;
        for (i, good) in rules.goods.iter().enumerate() {
            if good.category_supplied("fuel", 1) == 0 {
                goods[i] = goods[i].add(&Fraction::integer(pop_orders[i]));
            }
        }
    }
    for (i, good) in rules.goods.iter().enumerate() {
        let job = Fraction::integer(u128::from(jobs.get(&good.id).copied().unwrap_or(0)));
        if good.category_supplied("fuel", 1) > 0 {
            shortages[i] = job;
        } else {
            goods[i] = goods[i].add(&job);
        }
    }
    let mut produced = vec![zero; rules.goods.len()];
    let mut joint_by_building = Vec::with_capacity(place.buildings.len());
    let reserves = super::no_building_fuel_reserves(rules, place, prices);
    for (building_index, building) in place.buildings.iter().enumerate() {
        let def = definition(rules, building)?;
        for record in building
            .level_records
            .iter()
            .filter(|record| !record.paused)
        {
            let method = &def.methods[record.method as usize];
            let made = output(
                rules,
                place,
                building,
                def,
                method,
                record.ground.as_deref(),
                record.paydays,
                month,
                quality,
                false,
                None,
            )?;
            for (total, item) in produced.iter_mut().zip(made) {
                *total = total.add(&item);
            }
        }
        let herd = herd_output(rules, place, building, def, &building.herds, None)?;
        for (total, item) in produced.iter_mut().zip(herd) {
            *total = total.add(&item);
        }
        if building.level_records.iter().any(|record| !record.paused) {
            let upkeep = LookUpkeep {
                place,
                quality,
                reserved: &reserves[building_index],
            };
            let recipe =
                current_joint_projection(rules, building, def, year, month, prices, &upkeep)?;
            add_quantities(&mut produced, &recipe.output);
            for (total, loss) in produced.iter_mut().zip(&recipe.lost_ramped) {
                *total = total.saturating_sub(loss);
            }
            joint_by_building.push(Some(recipe));
        } else {
            joint_by_building.push(None);
        }
    }
    Ok(WantedBase {
        goods,
        shortages,
        heat,
        produced,
        joint_by_building,
        survival_reserves: reserves,
    })
}
/// What the place wants of each good, of each job's fuel and of heat once everyone's output but `own` (the output of the level
/// that is tried and of its building's herd) is counted.
fn wanted_without(rules: &Rules, base: &WantedBase, own: &[Fraction]) -> Wanted {
    let mut goods = base.goods.clone();
    let mut shortages = base.shortages.clone();
    let mut heat = base.heat.clone();
    let produced: Vec<Fraction> = base
        .produced
        .iter()
        .zip(own)
        .map(|(total, mine)| total.saturating_sub(mine))
        .collect();
    for (i, good) in rules.goods.iter().enumerate() {
        let fuel = good.category_supplied("fuel", 1);
        if fuel > 0 {
            let used = produced[i].min(&shortages[i]);
            shortages[i] = shortages[i].saturating_sub(&used);
            let rest = produced[i].saturating_sub(&used);
            heat = heat.saturating_sub(&rest.mul(&Fraction::ratio(fuel, 1000)));
        } else {
            goods[i] = goods[i].saturating_sub(&produced[i]);
        }
    }
    Wanted {
        goods,
        jobs: shortages,
        heat,
    }
}
/// The output of one level and of its building's herd, which the want leaves out when that level is tried.
fn own_output(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    record: &LevelRecord,
    month: u8,
    quality: u16,
) -> Result<Vec<Fraction>, DataError> {
    let mut own = if record.paused {
        vec![Fraction::integer(0); rules.goods.len()]
    } else {
        output(
            rules,
            place,
            building,
            def,
            &def.methods[record.method as usize],
            record.ground.as_deref(),
            record.paydays,
            month,
            quality,
            false,
            None,
        )?
    };
    for (total, item) in own.iter_mut().zip(herd_output(
        rules,
        place,
        building,
        def,
        &building.herds,
        None,
    )?) {
        *total = total.add(&item);
    }
    Ok(own)
}
#[cfg(test)]
fn wanted(
    rules: &Rules,
    place: &PlaceState,
    jobs: &BTreeMap<String, u64>,
    excluded: usize,
    level: u32,
    month: u8,
    quality: u16,
) -> Result<Wanted, DataError> {
    let base = wanted_base(rules, place, jobs, month, quality, 1, &place.prices_milli)?;
    let mut own = vec![Fraction::integer(0); rules.goods.len()];
    if let Some(building) = place.buildings.get(excluded) {
        let def = definition(rules, building)?;
        if let Some(record) = building.level_records.iter().find(|r| r.number == level) {
            own = own_output(rules, place, building, def, record, month, quality)?;
        } else {
            // A level that is not there takes only its building's herd with it.
            for (total, item) in own.iter_mut().zip(herd_output(
                rules,
                place,
                building,
                def,
                &building.herds,
                None,
            )?) {
                *total = total.add(&item);
            }
        }
        if let Some(joint) = &base.joint_by_building[excluded] {
            add_quantities(&mut own, &joint.output);
            if let Some(index) = building
                .level_records
                .iter()
                .position(|record| record.number == level)
            {
                for (amount, loss) in own.iter_mut().zip(&joint.lost_ramped_by_level[index]) {
                    *amount = amount.saturating_sub(loss);
                }
            }
        }
    }
    Ok(wanted_without(rules, &base, &own))
}
fn value(rules: &Rules, quantities: &[Fraction], want: &Wanted, prices: &[u64]) -> Fraction {
    let mut total = Fraction::integer(0);
    let mut heat = want.heat.clone();
    for (i, good) in rules.goods.iter().enumerate() {
        if quantities[i].numerator == Big::default() {
            continue;
        }
        let mut count;
        let fuel = good.category_supplied("fuel", 1);
        if fuel > 0 {
            let job = quantities[i].min(&want.jobs[i]);
            let rest = quantities[i].saturating_sub(&job);
            let supply = Fraction::ratio(fuel, 1000);
            let for_heat = rest.min(&heat.div(&supply));
            heat = heat.saturating_sub(&for_heat.mul(&supply));
            count = job.add(&for_heat);
        } else {
            count = quantities[i].min(&want.goods[i]);
        }
        count = count.mul(&Fraction::integer(u128::from(prices[i])));
        total = total.add(&count);
    }
    total
}
/// What the place's levels use, counted once for a look: the field room each ground gives up to usable-land levels (in
/// thousandths) and the cells each terrain gives up to forest and bog levels, whatever their methods are called. A level that is
/// tried leaves out its own.
#[derive(Clone)]
struct Usage {
    by_ground: BTreeMap<String, u64>,
    cells: BTreeMap<String, u64>,
}
/// The cells a forest or bog level takes.
fn cells_of(method: &Method) -> u64 {
    u64::from(method.cells_per_level.unwrap_or(1))
}
impl Usage {
    fn new(rules: &Rules, place: &PlaceState) -> Result<Self, DataError> {
        let mut by_ground = BTreeMap::<String, u64>::new();
        let mut cells = BTreeMap::<String, u64>::new();
        for building in &place.buildings {
            let def = definition(rules, building)?;
            for record in &building.level_records {
                let method = &def.methods[record.method as usize];
                if method.herding.is_some() {
                    if let Some(ground) = &record.ground {
                        *by_ground.entry(ground.clone()).or_default() +=
                            u64::from(method.herding_land_size.unwrap_or(0)) * 1000;
                    }
                } else if method.resource == "forest" || method.resource == "bog" {
                    *cells.entry(method.resource.clone()).or_default() += cells_of(method);
                }
                if method.herding.is_none()
                    && method.resource == "usable_land"
                    && let Some(ground) = &record.ground
                {
                    *by_ground.entry(ground.clone()).or_default() +=
                        u64::from(def.land_per_level) * 1000;
                }
            }
        }
        Ok(Self { by_ground, cells })
    }
}
/// A read-only place snapshot shared only until a switch changes that place.
struct PlaceLookContext {
    quality: u16,
    base: WantedBase,
    usage: Usage,
    eligibility: Option<(u16, u8)>,
}

impl PlaceLookContext {
    fn new(
        rules: &Rules,
        place: &PlaceState,
        land: &LandCounts,
        jobs: &BTreeMap<String, u64>,
        month: u8,
        year: Option<u16>,
        prices: &[u64],
    ) -> Result<Self, DataError> {
        let quality = mean_fertility(land)?;
        let base = wanted_base(
            rules,
            place,
            jobs,
            month,
            quality,
            year.unwrap_or(1).max(1),
            prices,
        )?;
        let usage = Usage::new(rules, place)?;
        Ok(Self {
            quality,
            base,
            usage,
            eligibility: year.map(|year| (year, month)),
        })
    }
}

/// Choose each destination after releasing all sources and reserving each earlier destination.
#[expect(
    clippy::too_many_lines,
    reason = "Ground selection shares one budget across the terrain types"
)]
fn capacity_grounds(
    rules: &Rules,
    def: &BuildingType,
    land: &LandCounts,
    usage: &Usage,
    sources: &[&LevelRecord],
    target: &Method,
    count: u64,
) -> Vec<Option<String>> {
    if !super::water_access(land, &target.id) {
        return Vec::new();
    }
    let mut usage = usage.clone();
    let joint = rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
        .any(|method| method.herding.is_some());
    for record in sources {
        let method = &def.methods[record.method as usize];
        if method.herding.is_some() {
            if let Some(ground) = &record.ground {
                let used = usage.by_ground.entry(ground.clone()).or_default();
                *used =
                    used.saturating_sub(u64::from(method.herding_land_size.unwrap_or(0)) * 1000);
            }
        } else if method.resource == "usable_land" {
            if let Some(ground) = &record.ground {
                let used = usage.by_ground.entry(ground.clone()).or_default();
                *used = used.saturating_sub(u64::from(def.land_per_level) * 1000);
            }
        } else if ["forest", "bog"].contains(&method.resource.as_str()) {
            let used = usage.cells.entry(method.resource.clone()).or_default();
            *used = used.saturating_sub(cells_of(method));
        }
    }
    let mut grounds = Vec::new();
    for _ in 0..count {
        if joint {
            let claim = |ground: &str| super::land_claims::TerrainClaims {
                cells: u64::from(land.land_cells.get(ground).copied().unwrap_or(0)),
                fertility: land.fertility_pm.get(ground).copied().unwrap_or(0),
                used_fertility: usage.by_ground.get(ground).copied().unwrap_or(0),
                extraction_cells: usage.cells.get(ground).copied().unwrap_or(0),
            };
            if let Some(species) = &target.herding {
                let cost = u64::from(target.herding_land_size.unwrap_or(0)) * 1000;
                let ground = rules
                    .terrain_order
                    .iter()
                    .enumerate()
                    .filter_map(|(index, ground)| {
                        if !target.herding_terrain.contains(ground)
                            || cost == 0
                            || !claim(ground).can_herd(cost)
                        {
                            return None;
                        }
                        let grazing = rules
                            .grazing
                            .get(ground)
                            .and_then(|values| values.get(species))
                            .copied()
                            .unwrap_or(0);
                        (grazing > 0).then_some((grazing, std::cmp::Reverse(index), ground.clone()))
                    })
                    .max()
                    .map(|(_, _, ground)| ground);
                let Some(ground) = ground else { break };
                *usage.by_ground.entry(ground.clone()).or_default() += cost;
                grounds.push(Some(ground));
                continue;
            }
            if target.resource == "forest" || target.resource == "bog" {
                let need = cells_of(target);
                if !claim(&target.resource).can_extract(need) {
                    break;
                }
                *usage.cells.entry(target.resource.clone()).or_default() += need;
                grounds.push(Some(target.resource.clone()));
                continue;
            }
            if target.resource == "usable_land" {
                let cost = u64::from(def.land_per_level) * 1000;
                let mut available = land.clone();
                for (ground, fertility) in &mut available.fertility_pm {
                    let terrain = claim(ground);
                    if terrain.can_crop(cost) {
                        *fertility = fertility.saturating_sub(terrain.used_fertility);
                    } else {
                        *fertility = 0;
                    }
                }
                let Some(ground) = choose_terrain(rules, target, &available, cost) else {
                    break;
                };
                *usage.by_ground.entry(ground.clone()).or_default() += cost;
                grounds.push(Some(ground));
                continue;
            }
        }
        let ground = match target.resource.as_str() {
            "none" => None,
            "sea" if land.sea > 0 => None,
            "forest" | "bog" => {
                let used = usage.cells.entry(target.resource.clone()).or_default();
                let need = cells_of(target);
                if used.saturating_add(need)
                    > u64::from(land.land_cells.get(&target.resource).copied().unwrap_or(0))
                {
                    break;
                }
                *used += need;
                Some(target.resource.clone())
            }
            "usable_land" => {
                let mut available = land.clone();
                for (ground, used) in &usage.by_ground {
                    let room = available.fertility_pm.entry(ground.clone()).or_default();
                    *room = room.saturating_sub(*used);
                }
                let Some(ground) = choose_terrain(
                    rules,
                    target,
                    &available,
                    u64::from(def.land_per_level) * 1000,
                ) else {
                    break;
                };
                *usage.by_ground.entry(ground.clone()).or_default() +=
                    u64::from(def.land_per_level) * 1000;
                Some(ground)
            }
            _ => break,
        };
        grounds.push(ground);
    }
    grounds
}

fn saved_grounds_fit(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    def: &BuildingType,
    sources: &[&LevelRecord],
    target: &Method,
    grounds: &[Option<String>],
) -> Result<bool, DataError> {
    if !super::water_access(land, &target.id) {
        return Ok(false);
    }
    let mut usage = Usage::new(rules, place)?;
    for source in sources {
        let method = &def.methods[source.method as usize];
        if method.herding.is_some() || method.resource == "usable_land" {
            if let Some(ground) = &source.ground {
                let cost = if method.herding.is_some() {
                    u64::from(method.herding_land_size.unwrap_or(0))
                } else {
                    u64::from(def.land_per_level)
                } * 1000;
                let used = usage.by_ground.entry(ground.clone()).or_default();
                *used = used.saturating_sub(cost);
            }
        } else if ["forest", "bog"].contains(&method.resource.as_str()) {
            let used = usage.cells.entry(method.resource.clone()).or_default();
            *used = used.saturating_sub(cells_of(method));
        }
    }
    let joint = rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
        .any(|method| method.herding.is_some());
    for ground in grounds {
        if target.herding.is_some() || target.resource == "usable_land" {
            let Some(ground) = ground else {
                return Ok(false);
            };
            if !rules.terrain_order.contains(ground) {
                return Ok(false);
            }
            if let Some(species) = &target.herding
                && (!target.herding_terrain.contains(ground)
                    || rules
                        .grazing
                        .get(ground)
                        .and_then(|g| g.get(species))
                        .copied()
                        .unwrap_or(0)
                        == 0)
            {
                return Ok(false);
            }
            let cost = if target.herding.is_some() {
                u64::from(target.herding_land_size.unwrap_or(0))
            } else {
                u64::from(def.land_per_level)
            } * 1000;
            let used = usage.by_ground.get(ground).copied().unwrap_or(0);
            let claim = super::land_claims::TerrainClaims {
                cells: u64::from(land.land_cells.get(ground).copied().unwrap_or(0)),
                fertility: land.fertility_pm.get(ground).copied().unwrap_or(0),
                used_fertility: used,
                extraction_cells: usage.cells.get(ground).copied().unwrap_or(0),
            };
            if cost == 0
                || if joint {
                    !claim.can_crop(cost)
                } else {
                    used.saturating_add(cost) > claim.fertility
                }
            {
                return Ok(false);
            }
            *usage.by_ground.entry(ground.clone()).or_default() += cost;
        } else if target.resource == "forest" || target.resource == "bog" {
            if ground.as_deref() != Some(target.resource.as_str()) {
                return Ok(false);
            }
            let used = usage.cells.get(&target.resource).copied().unwrap_or(0);
            let claim = super::land_claims::TerrainClaims {
                cells: u64::from(land.land_cells.get(&target.resource).copied().unwrap_or(0)),
                fertility: land
                    .fertility_pm
                    .get(&target.resource)
                    .copied()
                    .unwrap_or(0),
                used_fertility: usage.by_ground.get(&target.resource).copied().unwrap_or(0),
                extraction_cells: used,
            };
            let cost = cells_of(target);
            if if joint {
                !claim.can_extract(cost)
            } else {
                used.saturating_add(cost) > claim.cells
            } {
                return Ok(false);
            }
            *usage.cells.entry(target.resource.clone()).or_default() += cost;
        } else if ground.is_some()
            || (target.resource == "sea" && land.sea == 0)
            || !["sea", "none"].contains(&target.resource.as_str())
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn free_capacity(def: &BuildingType, building: &BuildingState) -> Result<u64, DataError> {
    if def.methods.len() != building.method_levels.len() {
        return Err(missing_data(
            "switch.capacity".into(),
            "method counts do not match",
        ));
    }
    let used = def
        .methods
        .iter()
        .zip(&building.method_levels)
        .try_fold(0_u64, |sum, (method, levels)| {
            sum.checked_add(u64::from(method.size_units) * u64::from(*levels))
        })
        .ok_or_else(|| missing_data("switch.capacity".into(), "capacity overflow"))?;
    u64::from(building.units)
        .checked_sub(used)
        .ok_or_else(|| missing_data("switch.capacity".into(), "used capacity exceeds units"))
}

#[expect(
    clippy::option_option,
    reason = "Outer none means no room; inner none means a valid sea method."
)]
fn target_ground(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    usage: &Usage,
    building_index: usize,
    level: &LevelRecord,
    method_index: usize,
) -> Result<Option<Option<String>>, DataError> {
    let building = &place.buildings[building_index];
    let def = definition(rules, building)?;
    let method = &def.methods[method_index];
    if !super::water_access(land, &method.id) {
        return Ok(None);
    }
    if method.resource == "none" {
        return Ok(Some(None));
    }
    if method.resource == "sea" {
        return Ok((land.sea > 0).then_some(None));
    }
    let own_method = &def.methods[level.method as usize];
    if rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
        .any(|method| method.herding.is_some())
    {
        return Ok(
            capacity_grounds(rules, def, land, usage, &[level], method, 1)
                .into_iter()
                .next(),
        );
    }
    if method.resource == "forest" || method.resource == "bog" {
        // The terrain's cells are shared by every method that takes them, whatever the method is called: the other levels' cells
        // are taken off, and the tried level gives back its own.
        let used = usage.cells.get(&method.resource).copied().unwrap_or(0)
            - if own_method.resource == method.resource {
                cells_of(own_method)
            } else {
                0
            };
        let supply = u64::from(land.land_cells.get(&method.resource).copied().unwrap_or(0));
        return Ok((used + cells_of(method) <= supply).then_some(Some(method.resource.clone())));
    }
    // The room every other usable-land level leaves: each ground's fertility less what they use, and no less than nothing.
    let mut remaining = land.clone();
    for (ground, used) in &usage.by_ground {
        let own = if own_method.resource == "usable_land" && level.ground.as_ref() == Some(ground) {
            u64::from(def.land_per_level) * 1000
        } else {
            0
        };
        let available = remaining.fertility_pm.entry(ground.clone()).or_default();
        *available = available.saturating_sub(used - own);
    }
    Ok(choose_terrain(
        rules,
        method,
        &remaining,
        u64::from(def.land_per_level) * 1000,
    )
    .map(Some))
}
#[cfg(test)]
fn rescale_carries(
    rules: &Rules,
    building: &mut BuildingState,
    definition: &BuildingType,
    levels: &[u32],
) -> Result<(), DataError> {
    let old = building_job_pools(definition, &building.method_levels)?;
    let new = building_job_pools(definition, levels)?;
    let old_zero = vec![0; old.len()];
    let new_zero = vec![0; new.len()];
    for (method_index, row) in building.production_carries.iter_mut().enumerate() {
        let method = definition.methods.get(method_index).ok_or_else(|| {
            missing_data(
                "production.carries".into(),
                "method dimensions do not match",
            )
        })?;
        for (index, carry) in row.iter_mut().enumerate() {
            let good = rules.goods.get(index).ok_or_else(|| {
                missing_data("production.carries".into(), "good dimensions do not match")
            })?;
            let (_, before) = good_staffing(method, &good.id, &old, &old_zero, 1)?;
            let (_, after) = good_staffing(method, &good.id, &new, &new_zero, 1)?;
            *carry = if before == 0 || after == 0 {
                0
            } else {
                mul_div_floor(*carry, u128::from(after), u128::from(before)).ok_or_else(|| {
                    missing_data("production.carries".into(), "carry rescale overflow")
                })?
            };
        }
    }
    Ok(())
}

#[cfg(test)]
fn trim_jobs(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    definition: &BuildingType,
    building_index: usize,
) -> Result<(), DataError> {
    let pools = building_job_pools(definition, &building.method_levels)?;
    if building.employment.len() != pops.len() {
        return Err(missing_data(
            "employment.jobs".into(),
            "employment dimensions do not match",
        ));
    }
    let mut released = vec![0_u64; pops.len()];
    let ids = building
        .employment
        .iter()
        .flat_map(|entry| entry.jobs.keys().cloned())
        .collect::<std::collections::BTreeSet<_>>();
    for id in ids {
        let counts = building
            .employment
            .iter()
            .map(|entry| entry.jobs.get(&id).copied().unwrap_or(0))
            .collect::<Vec<_>>();
        let total = counts
            .iter()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "job worker total overflow"))?;
        let places = pools
            .iter()
            .find(|pool| pool.job.id == id)
            .map_or(0, |pool| pool.places);
        let excess = give(total.saturating_sub(places), &counts)?;
        for (i, entry) in building.employment.iter_mut().enumerate() {
            released[i] = released[i]
                .checked_add(excess[i])
                .ok_or_else(|| missing_data("employment.jobs".into(), "release overflow"))?;
            let remaining = counts[i] - excess[i];
            if remaining == 0 {
                entry.jobs.remove(&id);
            } else {
                entry.jobs.insert(id.clone(), remaining);
            }
        }
    }
    for pool in &pools {
        let occupied = building
            .employment
            .iter()
            .map(|entry| entry.jobs.get(&pool.job.id).copied().unwrap_or(0))
            .try_fold(0_u64, u64::checked_add)
            .ok_or_else(|| missing_data("employment.jobs".into(), "job worker total overflow"))?;
        let eligible = released
            .iter()
            .zip(pops.iter())
            .map(|(&count, pop)| {
                let minimum = super::wages::pop_minimum_wage(rules, prices, pop, &pop.kind)
                    .ok_or_else(|| {
                        missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                    })?;
                let offer = building.wage_offers.get(&pool.job.id).copied().unwrap_or(0);
                Ok(
                    if pool.job.pop_types.contains(&pop.kind) && offer >= minimum {
                        count
                    } else {
                        0
                    },
                )
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let awards = give(pool.places.saturating_sub(occupied), &eligible)?;
        for (i, award) in awards.into_iter().enumerate() {
            if award > 0 {
                *building.employment[i]
                    .jobs
                    .entry(pool.job.id.clone())
                    .or_default() += award;
                released[i] -= award;
            }
        }
    }
    for (pop, entry) in pops.iter_mut().zip(&mut building.employment) {
        entry
            .jobs
            .retain(|id, _| pools.iter().any(|pool| pool.job.id == *id));
        entry.workers = entry
            .jobs
            .values()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "worker count overflow"))?;
        pop.employment[building_index] = entry.clone();
    }
    Ok(())
}

struct SettlementContext<'a> {
    trade: &'a mut super::trade::PlaceTrade,
    place: &'a str,
    when: ck_sim::GameTime,
    seed: u64,
}

/// Replace a set of levels and rebuild the pooled jobs once for the complete move.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The transition needs its source, destination, staffing and date together."
)]
fn replace_levels(
    rules: &Rules,
    pops: &mut [PopState],
    building: &mut BuildingState,
    def: &BuildingType,
    building_index: usize,
    sources: &[u32],
    target_index: usize,
    grounds: &[Option<String>],
    year: u16,
    month: u8,
    prices: &[u64],
    quality: u16,
    settlement: Option<SettlementContext<'_>>,
    waters: &super::PlaceWaters,
    forecast_place: Option<&PlaceState>,
) -> Result<(), DataError> {
    let old_working = super::working_method_levels(building)?;
    let target = def
        .methods
        .get(target_index)
        .ok_or_else(|| missing_data("switch.method".into(), "unknown method"))?;
    let records = &building.level_records;
    if sources
        .iter()
        .any(|number| !records.iter().any(|record| record.number == *number))
    {
        return Err(missing_data(
            "switch.level".into(),
            "a source level has no record",
        ));
    }
    let insertion = building
        .level_records
        .iter()
        .position(|record| sources.contains(&record.number))
        .unwrap_or(building.level_records.len());
    building.records_version = building
        .records_version
        .checked_add(1)
        .ok_or_else(|| missing_data("switch.records_version".into(), "version overflow"))?;
    building
        .level_records
        .retain(|record| !sources.contains(&record.number));
    for (offset, ground) in grounds.iter().enumerate() {
        building.level_records.insert(
            insertion + offset,
            LevelRecord {
                paused: false,
                number: 0,
                method: u32::try_from(target_index).map_err(|_| {
                    missing_data("switch.method".into(), "method index exceeds u32")
                })?,
                ground: ground.clone(),
                paydays: if target.grows { 0 } else { 13 },
                unpaid_work: seasonal_accounts(rules, def, target),
                upkeep_year: BTreeMap::new(),
                last_switch: Some((year, month)),
                byproduct_carries: BTreeMap::new(),
                paydays_at_pause: None,
                paused_month: None,
            },
        );
    }
    for (index, record) in building.level_records.iter_mut().enumerate() {
        record.number = u32::try_from(index)
            .map_err(|_| missing_data("switch.level".into(), "level count exceeds u32"))?;
    }
    building.levels = u32::try_from(building.level_records.len())
        .map_err(|_| missing_data("switch.level".into(), "level count exceeds u32"))?;
    let mut counts = vec![0_u32; def.methods.len()];
    for record in &building.level_records {
        counts[record.method as usize] += 1;
    }
    building.method_levels = counts;
    let new_working = super::working_method_levels(building)?;
    rescale_carries_between(rules, building, def, &old_working, &new_working)?;
    let forecast = if let Some(place) = forecast_place {
        let mut snapshot = place.clone();
        snapshot.pops = pops.to_vec();
        *snapshot
            .buildings
            .get_mut(building_index)
            .ok_or_else(|| missing_data("look.building".into(), "unknown index"))? =
            building.clone();
        snapshot.prices_milli = prices.to_vec();
        snapshot.supply_year = year;
        let days = u64::from(
            ck_sim::days_in_month(year.max(1), month)
                .map_err(|error| missing_data("employment.month".into(), &error.to_string()))?,
        );
        Some(monthly_forecast_values(
            rules,
            &snapshot,
            building_index,
            def,
            month,
            days,
            quality,
        )?)
    } else {
        None
    };
    if let Some(context) = settlement.filter(|_| {
        pops.iter()
            .any(|pop| !pop.disease_state.diseases.is_empty())
    }) {
        settle_sex_jobs(
            rules,
            prices,
            pops,
            building,
            context.trade,
            def,
            building_index,
            context.place,
            context.when,
            context.seed,
            month,
            quality,
            forecast.as_deref(),
            waters,
        )?;
    } else {
        trim_and_rank_jobs_for_days(
            rules,
            prices,
            pops,
            building,
            def,
            building_index,
            month,
            u64::from(
                ck_sim::days_in_month(year.max(1), month)
                    .map_err(|error| missing_data("employment.month".into(), &error.to_string()))?,
            ),
            quality,
            forecast.as_deref(),
            waters,
        )?;
    }
    let (suitability, grazing) = derive_level_sums(rules, def, &building.level_records)?;
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "A forecast carries the exact candidate transition inputs."
)]
fn candidate_for_move(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    building_index: usize,
    sources: &[u32],
    target: usize,
    grounds: &[Option<String>],
    year: u16,
    month: u8,
    prices: &[u64],
    quality: u16,
    when: ck_sim::GameTime,
    seed: u64,
) -> Result<BuildingState, DataError> {
    let mut exact = building.clone();
    let mut pops = place.pops.clone();
    let mut trade = place.trade.clone();
    replace_levels(
        rules,
        &mut pops,
        &mut exact,
        def,
        building_index,
        sources,
        target,
        grounds,
        year,
        month,
        prices,
        quality,
        Some(SettlementContext {
            trade: &mut trade,
            place: &place.id,
            when,
            seed,
        }),
        &place.waters,
        Some(place),
    )?;
    Ok(exact)
}

type HerdSwitch = (Vec<u64>, Vec<u64>, Vec<u64>, Vec<u64>);

fn switching_heads(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    level: &LevelRecord,
    target: &Method,
) -> Result<HerdSwitch, DataError> {
    let mut levels = building.method_levels.clone();
    levels[level.method as usize] = levels[level.method as usize].saturating_sub(1);
    if let Some(index) = def.methods.iter().position(|method| method.id == target.id) {
        levels[index] = levels[index].saturating_add(1);
    }
    switching_heads_for(
        rules,
        building,
        def,
        &levels,
        is_land(target),
        target.herding.as_deref().map(|species| (species, 1)),
    )
}

fn is_land(method: &Method) -> bool {
    ["usable_land", "forest", "bog"].contains(&method.resource.as_str())
}

fn switching_heads_for(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    levels: &[u32],
    creates_land: bool,
    created_herding: Option<(&str, u64)>,
) -> Result<HerdSwitch, DataError> {
    if !building.herds.is_empty()
        || def
            .methods
            .iter()
            .any(|method| method.herding.is_some() || !method.recipes.is_empty())
    {
        let rooms = super::herd_rooms(rules, building)?;
        let mut next = Vec::new();
        let mut gone = Vec::new();
        let mut founders = Vec::new();
        let mut dead = Vec::new();
        for (index, species) in rules.herd_species.iter().enumerate() {
            let current = building.herds.get(index).copied().unwrap_or(0);
            let room = rooms[index].unwrap_or(0);
            let lost = if room == 0 {
                0
            } else {
                current.saturating_sub(room.saturating_mul(2))
            };
            let created = if current == 0 {
                created_herding
                    .filter(|(name, _)| *name == species.animal)
                    .map_or(0, |(_, count)| count.saturating_mul(2))
            } else {
                0
            };
            let created = if room == 0 {
                created
            } else {
                created.min(room.saturating_mul(2))
            };
            next.push(current - lost + created);
            gone.push(0);
            founders.push(created);
            dead.push(lost);
        }
        return Ok((next, gone, founders, dead));
    }
    let keeping = def
        .methods
        .iter()
        .zip(levels)
        .filter(|(method, _)| is_land(method))
        .fold(0_u64, |sum, (_, levels)| {
            sum.saturating_add(u64::from(*levels))
        });
    let pools = building_job_pools(def, levels)?;
    let herder = pools.iter().find(|pool| pool.job.id == "herder");
    let has_butcher = pools.iter().any(|pool| pool.job.id == "butcher");
    let herders = herder.map_or(0, |pool| {
        building
            .employment
            .iter()
            .fold(0_u64, |sum, entry| {
                sum.saturating_add(entry.jobs.get("herder").copied().unwrap_or(0))
            })
            .min(pool.places)
    });
    let mut next = Vec::new();
    let mut gone = Vec::new();
    let mut founders = Vec::new();
    let mut dead = Vec::new();
    for (i, species) in rules.herd_species.iter().enumerate() {
        let current = building.herds.get(i).copied().unwrap_or(0);
        let land = keeping.saturating_mul(def.herds.get(&species.animal).map_or(0, |c| c.maximum));
        let soft = if herder.is_some() {
            land.min(herders.saturating_mul(species.head_per_herder))
        } else {
            land
        };
        let deaths = current.saturating_sub(land.saturating_mul(2));
        let survivors = current - deaths;
        let slaughter = if has_butcher {
            0
        } else {
            survivors.saturating_sub(soft)
        };
        let founder = if current == 0 && creates_land {
            keeping.saturating_mul(2).min(soft)
        } else {
            0
        };
        next.push(survivors - slaughter + founder);
        gone.push(slaughter);
        founders.push(founder);
        dead.push(deaths);
    }
    Ok((next, gone, founders, dead))
}
fn herd_loss(
    rules: &Rules,
    gone: &[u64],
    founders: &[u64],
    prices: &[u64],
) -> Result<Fraction, DataError> {
    let mut loss = Fraction::integer(0);
    for (i, species) in rules.herd_species.iter().enumerate() {
        let animal = rules
            .goods
            .iter()
            .position(|g| g.id == species.animal)
            .ok_or_else(|| missing_data(format!("goods.{}", species.animal), "missing"))?;
        let live = Fraction::integer(u128::from(prices[animal]));
        let mut yield_value = Fraction::integer(0);
        for item in &species.yields {
            let good = rules
                .goods
                .iter()
                .position(|g| g.id == item.good)
                .ok_or_else(|| missing_data(format!("goods.{}", item.good), "missing"))?;
            yield_value = yield_value.add(&amount(
                &[u128::from(item.units), u128::from(prices[good])],
                &[1],
            ));
        }
        loss = loss.add(
            &live
                .saturating_sub(&yield_value)
                .mul(&Fraction::integer(u128::from(gone[i]))),
        );
        loss = loss.add(&live.mul(&Fraction::integer(u128::from(founders[i]))));
    }
    Ok(loss)
}
fn add_quantities(total: &mut [Fraction], values: &[Fraction]) {
    for (total, value) in total.iter_mut().zip(values) {
        *total = total.add(value);
    }
}

fn unpaid_value(
    rules: &Rules,
    record: &LevelRecord,
    prices: &[u64],
) -> Result<Fraction, DataError> {
    let mut total = Fraction::integer(0);
    for (good, account) in &record.unpaid_work {
        let index = rules
            .goods
            .iter()
            .position(|item| item.id == *good)
            .ok_or_else(|| missing_data(format!("goods.{good}"), "missing"))?;
        total = total.add(&Fraction::new(
            account.mul(&Big::new(u128::from(prices[index]))),
            Big::new(144_000),
        ));
    }
    Ok(total)
}

#[expect(
    clippy::too_many_arguments,
    reason = "The source valuation uses the frozen place and demand snapshot."
)]
fn source_evaluation(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    sources: &[&LevelRecord],
    month: u8,
    quality: u16,
    prices: &[u64],
    base: &WantedBase,
    old_herd_made: &[Fraction],
    joint_before: Option<&JointProjection>,
) -> Result<(Wanted, Fraction, Fraction, Fraction, Option<SignedFraction>), DataError> {
    let mut own = old_herd_made.to_vec();
    if let Some(joint) = joint_before {
        add_quantities(&mut own, &joint.output);
    }
    let mut old = vec![Fraction::integer(0); rules.goods.len()];
    let mut unpaid = Fraction::integer(0);
    for source in sources {
        if source.paused {
            continue;
        }
        let method = &def.methods[source.method as usize];
        let mut source_output = output(
            rules,
            place,
            building,
            def,
            method,
            source.ground.as_deref(),
            source.paydays,
            month,
            quality,
            false,
            None,
        )?;
        if let Some(joint) = joint_before {
            let index = building
                .level_records
                .iter()
                .position(|record| record.number == source.number)
                .ok_or_else(|| missing_data("look.upkeep".into(), "unknown source level"))?;
            for (amount, loss) in source_output
                .iter_mut()
                .zip(&joint.lost_ramped_by_level[index])
            {
                *amount = amount.saturating_sub(loss);
            }
        }
        add_quantities(&mut own, &source_output);
        add_quantities(
            &mut old,
            &output(
                rules,
                place,
                building,
                def,
                method,
                source.ground.as_deref(),
                source.paydays,
                month,
                quality,
                true,
                None,
            )?,
        );
        unpaid = unpaid.add(&unpaid_value(rules, source, prices)?);
    }
    let want = wanted_without(rules, base, &own);
    let old_value = value(rules, &old, &want, prices);
    let old_herd = value(rules, old_herd_made, &want, prices);
    let before_value = joint_before.map(|before| {
        let debit = before
            .debit
            .add(&value(rules, &before.lost_mature, &want, prices));
        SignedFraction::difference(&value(rules, &before.output, &want, prices), &debit)
            .add(&before.growth)
    });
    Ok((want, old_value, unpaid, old_herd, before_value))
}

// Both recipe work and upkeep follow record order; each retained level also
// carries its own maturity and scheduled annual upkeep.
type CandidateRecordKey = (u32, Option<String>, bool, u8, Vec<(String, u64, u64)>);
type CandidateKey = (Vec<CandidateRecordKey>, usize, usize, Vec<Option<String>>);

fn candidate_key(
    building: &BuildingState,
    _method_count: usize,
    sources: &[u32],
    target: usize,
    grounds: &[Option<String>],
) -> CandidateKey {
    let insertion = building
        .level_records
        .iter()
        .position(|record| sources.contains(&record.number))
        .unwrap_or(building.level_records.len());
    let records = building
        .level_records
        .iter()
        .filter(|record| !sources.contains(&record.number))
        .map(forecast_record_key)
        .collect();
    (records, target, insertion, grounds.to_vec())
}

fn forecast_record_key(record: &LevelRecord) -> CandidateRecordKey {
    (
        record.method,
        record.ground.clone(),
        record.paused,
        record.paydays,
        record
            .upkeep_year
            .iter()
            .map(|(class, year)| (class.clone(), year.worker_days_micro, year.scheduled_milli))
            .collect(),
    )
}

#[derive(Clone)]
struct CandidateParts {
    mature: Vec<Fraction>,
    ramped: Vec<Fraction>,
    herds: HerdSwitch,
    pools: Vec<super::JobPool>,
    staffed: Vec<Fraction>,
    factor: Fraction,
}

#[expect(
    clippy::too_many_arguments,
    reason = "A candidate forecast uses the frozen place, target, and staffing snapshot."
)]
fn candidate_parts(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    exact: &BuildingState,
    target: &Method,
    grounds: &[Option<String>],
    levels: &[u32],
    month: u8,
    quality: u16,
) -> Result<CandidateParts, DataError> {
    let mut mature = vec![Fraction::integer(0); rules.goods.len()];
    let mut ramped = mature.clone();
    for ground in grounds {
        add_quantities(
            &mut mature,
            &output(
                rules,
                place,
                building,
                def,
                target,
                ground.as_deref(),
                0,
                month,
                quality,
                true,
                Some(exact),
            )?,
        );
        add_quantities(
            &mut ramped,
            &output(
                rules,
                place,
                building,
                def,
                target,
                ground.as_deref(),
                if target.grows { 0 } else { 13 },
                month,
                quality,
                false,
                Some(exact),
            )?,
        );
    }
    let herds = switching_heads_for(
        rules,
        exact,
        def,
        levels,
        is_land(target),
        target
            .herding
            .as_deref()
            .map(|species| (species, grounds.len() as u64)),
    )?;
    let (pools, staffed, factor) = projected_staffing_candidate(place, building, def, exact)?;
    Ok(CandidateParts {
        mature,
        ramped,
        herds,
        pools,
        staffed,
        factor,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "Source ranking needs the same frozen inputs as the look."
)]
fn single_sources<'a>(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    eligible: &[&'a LevelRecord],
    month: u8,
    quality: u16,
    prices: &[u64],
    base: &WantedBase,
) -> Result<Vec<&'a LevelRecord>, DataError> {
    let mut groups = BTreeMap::<(u32, Option<String>), (&LevelRecord, Fraction)>::new();
    for record in eligible {
        let own = own_output(rules, place, building, def, record, month, quality)?;
        let wanted = wanted_without(rules, base, &own);
        let old = if record.paused {
            vec![Fraction::integer(0); rules.goods.len()]
        } else {
            output(
                rules,
                place,
                building,
                def,
                &def.methods[record.method as usize],
                record.ground.as_deref(),
                record.paydays,
                month,
                quality,
                true,
                None,
            )?
        };
        let rank = value(rules, &old, &wanted, prices).add(&unpaid_value(rules, record, prices)?);
        let key = (record.method, record.ground.clone());
        match groups.entry(key) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert((record, rank));
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                let (old_record, old_rank) = entry.get();
                if rank
                    .cmp(old_rank)
                    .then_with(|| record.number.cmp(&old_record.number))
                    == Ordering::Less
                {
                    entry.insert((record, rank));
                }
            }
        }
    }
    let mut records = groups
        .into_values()
        .map(|(record, _)| record)
        .collect::<Vec<_>>();
    records.sort_by_key(|record| record.number);
    Ok(records)
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "A capacity look evaluates the complete move against one demand and settlement."
)]
fn look_capacity(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building_index: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
    free: u64,
    when: ck_sim::GameTime,
    seed: u64,
    reuse_candidates: bool,
    shared: Option<&PlaceLookContext>,
) -> Result<Look, DataError> {
    let building = &place.buildings[building_index];
    let def = definition(rules, building)?;
    let owned;
    let context = if let Some(shared) = shared {
        shared
    } else {
        owned = PlaceLookContext::new(rules, place, land, jobs, month, year, prices)?;
        &owned
    };
    let quality = context.quality;
    let base = &context.base;
    let usage = &context.usage;
    let old_herd_made = herd_output(rules, place, building, def, &building.herds, None)?;
    let look_upkeep = LookUpkeep {
        place,
        quality,
        reserved: &base.survival_reserves[building_index],
    };
    let joint_before = if def.methods.is_empty() {
        None
    } else {
        Some(
            if let Some(cached) = &base.joint_by_building[building_index] {
                cached.clone()
            } else {
                current_joint_projection(
                    rules,
                    building,
                    def,
                    year.unwrap_or(1).max(1),
                    month,
                    prices,
                    &look_upkeep,
                )?
            },
        )
    };
    let mut eligible = building
        .level_records
        .iter()
        .filter(|record| {
            context
                .eligibility
                .is_none_or(|date| record.last_switch.is_none_or(|stamp| stamp < date))
        })
        .collect::<Vec<_>>();
    eligible.sort_by_key(|record| record.number);
    let singles = single_sources(
        rules, place, building, def, &eligible, month, quality, prices, base,
    )?;
    let mut moves = Vec::<MoveLook>::new();
    let mut answer: Option<usize> = None;
    // Every candidate starts from this same building; record numbers, crop accounts and
    // switch stamps cannot affect its animal projection. Keep grounds and paused state.
    let mut projection_cache = BTreeMap::new();
    let mut candidate_cache: BTreeMap<CandidateKey, BuildingState> = BTreeMap::new();
    let mut parts_cache: BTreeMap<CandidateKey, CandidateParts> = BTreeMap::new();
    let mut source_cache = BTreeMap::new();
    for (target_index, target) in def.methods.iter().enumerate() {
        let target_size = u64::from(target.size_units);
        if target_size == 0 {
            return Err(missing_data("switch.capacity".into(), "zero target size"));
        }
        let mut sets = Vec::<Vec<&LevelRecord>>::new();
        if free >= target_size {
            sets.push(Vec::new());
        }
        for (source_index, source) in def.methods.iter().enumerate() {
            if source_index == target_index || source.size_units == 0 {
                continue;
            }
            let members = eligible
                .iter()
                .copied()
                .filter(|record| record.method as usize == source_index)
                .collect::<Vec<_>>();
            let size = u64::from(source.size_units);
            if free.saturating_add(size) >= target_size {
                sets.extend(
                    singles
                        .iter()
                        .filter(|record| record.method as usize == source_index)
                        .map(|record| vec![*record]),
                );
            }
            let needed = target_size.saturating_sub(free).div_ceil(size);
            if needed > 1 && needed <= members.len() as u64 {
                let mut ranked = Vec::new();
                for record in members {
                    let own = own_output(rules, place, building, def, record, month, quality)?;
                    let want = wanted_without(rules, base, &own);
                    let old = if record.paused {
                        vec![Fraction::integer(0); rules.goods.len()]
                    } else {
                        output(
                            rules,
                            place,
                            building,
                            def,
                            source,
                            record.ground.as_deref(),
                            record.paydays,
                            month,
                            quality,
                            true,
                            None,
                        )?
                    };
                    ranked.push((
                        record,
                        value(rules, &old, &want, prices)
                            .add(&unpaid_value(rules, record, prices)?),
                    ));
                }
                ranked.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.number.cmp(&b.0.number)));
                let mut selected = ranked
                    .into_iter()
                    .take(usize::try_from(needed).expect("bounded by member count"))
                    .map(|(record, _)| record)
                    .collect::<Vec<_>>();
                selected.sort_by_key(|record| record.number);
                sets.push(selected);
            }
        }
        sets.sort_by_key(|set| (set.len(), set.first().map_or(0, |record| record.number)));
        for sources in sets {
            let released = sources.iter().fold(free, |sum, record| {
                sum.saturating_add(u64::from(def.methods[record.method as usize].size_units))
            });
            let grounds = capacity_grounds(
                rules,
                def,
                land,
                usage,
                &sources,
                target,
                released / target_size,
            );
            if grounds.is_empty() {
                continue;
            }
            let mut levels = building.method_levels.clone();
            for source in &sources {
                levels[source.method as usize] -= 1;
            }
            levels[target_index] = levels[target_index]
                .checked_add(
                    u32::try_from(grounds.len())
                        .map_err(|_| missing_data("switch.capacity".into(), "too many levels"))?,
                )
                .ok_or_else(|| missing_data("switch.capacity".into(), "level count overflow"))?;
            let source_numbers = sources
                .iter()
                .map(|record| record.number)
                .collect::<Vec<_>>();
            if !reuse_candidates {
                source_cache.clear();
            }
            let evaluation = match source_cache.entry(source_numbers.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(source_evaluation(
                        rules,
                        place,
                        building,
                        def,
                        &sources,
                        month,
                        quality,
                        prices,
                        base,
                        &old_herd_made,
                        joint_before.as_ref(),
                    )?)
                }
            };
            let (want, old_value, unpaid, old_herd, before_value) = &*evaluation;
            let key = candidate_key(
                building,
                def.methods.len(),
                &source_numbers,
                target_index,
                &grounds,
            );
            if !reuse_candidates {
                candidate_cache.clear();
            }
            let exact = match candidate_cache.entry(key.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(candidate_for_move(
                        rules,
                        place,
                        building,
                        def,
                        building_index,
                        &source_numbers,
                        target_index,
                        &grounds,
                        year.unwrap_or(1).max(1),
                        month,
                        prices,
                        quality,
                        when,
                        seed,
                    )?)
                }
            };
            if !reuse_candidates {
                parts_cache.clear();
            }
            let parts = match parts_cache.entry(key) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => entry.insert(candidate_parts(
                    rules, place, building, def, exact, target, &grounds, &levels, month, quality,
                )?),
            };
            let CandidateParts {
                mature,
                ramped,
                herds: (heads, gone, founders, dead),
                pools: forecast_pools,
                staffed: forecast_staffed,
                factor,
            } = &*parts;
            let new_value = value(rules, mature, want, prices);
            let new_herd = value(
                rules,
                &herd_output(rules, place, building, def, heads, Some(factor))?,
                want,
                prices,
            );
            let (staying, switching, slow_start) = if let Some(before_value) = before_value {
                let mut after_building = exact.clone();
                for (index, species) in rules.herd_species.iter().enumerate() {
                    let old = after_building.herds.get(index).copied().unwrap_or(0);
                    let new = heads.get(index).copied().unwrap_or(0);
                    if old > new
                        && let Some(total) =
                            after_building.recipe_state.fleece.get_mut(&species.animal)
                    {
                        *total -= super::herd::fleece_share(*total, old, old - new)?;
                    }
                }
                after_building.herds.clone_from(heads);
                let staff = forecast_staffed.iter().map(as_rational).collect::<Vec<_>>();
                let manager = u64::try_from(
                    factor
                        .numerator
                        .divmod(&factor.denominator)
                        .0
                        .to_u128()
                        .ok_or_else(|| missing_data("look.manager".into(), "factor overflow"))?,
                )
                .map_err(|_| missing_data("look.manager".into(), "factor overflow"))?;
                let records = after_building
                    .level_records
                    .iter()
                    .map(forecast_record_key)
                    .collect::<Vec<_>>();
                // Every candidate starts from this building; replacing levels leaves
                // stock, culture and work in hand unchanged, and the projection clears
                // output carries. They are therefore constant within this cache.
                let key = (
                    records,
                    after_building.herds.clone(),
                    after_building.herd_birth_carries.clone(),
                    after_building.herd_death_carries.clone(),
                    after_building.herd_grazing_sums.clone(),
                    after_building.recipe_state.fleece.clone(),
                    staff.clone(),
                    manager,
                );
                let after = match projection_cache.entry(key) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(joint_projection_with_upkeep(
                            rules,
                            &after_building,
                            def,
                            forecast_pools,
                            &staff,
                            manager,
                            year.unwrap_or(1).max(1),
                            month,
                            prices,
                            Some(&look_upkeep),
                        )?)
                    }
                };
                let debit = after
                    .debit
                    .add(&value(rules, &after.lost_mature, want, prices));
                let after_value =
                    SignedFraction::difference(&value(rules, &after.output, want, prices), &debit)
                        .add(&after.growth);
                let insertion = building
                    .level_records
                    .iter()
                    .position(|record| source_numbers.contains(&record.number))
                    .unwrap_or(building.level_records.len());
                let mut mature_after = mature.clone();
                let mut ramped_after = ramped.clone();
                for level in insertion..insertion + grounds.len() {
                    for (amount, loss) in mature_after
                        .iter_mut()
                        .zip(&after.lost_mature_by_level[level])
                    {
                        *amount = amount.saturating_sub(loss);
                    }
                    for (amount, loss) in ramped_after
                        .iter_mut()
                        .zip(&after.lost_ramped_by_level[level])
                    {
                        *amount = amount.saturating_sub(loss);
                    }
                }
                let slow_start = value(rules, &mature_after, want, prices).saturating_sub(&value(
                    rules,
                    &ramped_after,
                    want,
                    prices,
                ));
                (
                    old_value.add(&positive_difference(before_value, &after_value)),
                    new_value.add(&positive_difference(&after_value, before_value)),
                    slow_start,
                )
            } else {
                (
                    old_value.add(&old_herd.saturating_sub(&new_herd)),
                    new_value.add(&new_herd.saturating_sub(old_herd)),
                    new_value.saturating_sub(&value(rules, ramped, want, prices)),
                )
            };
            let lost = gone
                .iter()
                .zip(dead)
                .map(|(gone, dead)| gone.saturating_add(*dead))
                .collect::<Vec<_>>();
            let herd_cost = if joint_before.is_some() {
                let mut cost = herd_loss(rules, gone, founders, prices)?;
                for (index, count) in dead.iter().enumerate() {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| good.id == rules.herd_species[index].animal)
                        .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
                    cost = cost.add(&Fraction::integer(
                        u128::from(*count) * u128::from(prices[good]),
                    ));
                }
                cost
            } else {
                herd_loss(rules, &lost, founders, prices)?
            };
            let threshold = staying
                .add(&staying.mul(&Fraction::ratio(
                    u128::from(rules.method_switch_margin_pm),
                    1000,
                )))
                .add(unpaid)
                .add(&slow_start)
                .add(&herd_cost);
            let surplus = SignedFraction::difference(&switching, &threshold);
            let numbers = sources
                .iter()
                .map(|record| record.number)
                .collect::<Vec<_>>();
            let entry = MoveLook {
                level: numbers.first().copied().unwrap_or(0),
                method: target_index,
                ground: grounds[0].clone(),
                plan: Some(MovePlan {
                    sources: numbers,
                    grounds,
                }),
                staying,
                switching,
                unpaid: unpaid.clone(),
                slow_start,
                herd_cost,
                surplus,
            };
            if entry.surplus.positive()
                && answer.is_none_or(|i| entry.surplus.cmp(&moves[i].surplus) == Ordering::Greater)
            {
                answer = Some(moves.len());
            }
            moves.push(entry);
        }
    }
    Ok(Look { moves, answer })
}

/// Calculates one building's best method switch without changing the place. No level is locked: see [`look_in_year`].
///
/// # Errors
/// Returns a data error for invalid inputs or missing rule definitions.
pub fn look(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building_index: usize,
    month: u8,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
) -> Result<Look, DataError> {
    look_in_year(
        rules,
        place,
        land,
        building_index,
        month,
        None,
        prices,
        jobs,
    )
}

/// Calculates one building's best method switch without changing the place, leaving out the levels that switched in `year`: a
/// level that has switched does not switch again in the same calendar year (owner, S6). With no year, no level is locked.
///
/// # Errors
/// Returns a data error for invalid inputs or missing rule definitions.
#[expect(
    clippy::too_many_arguments,
    reason = "A look uses the frozen demand and calendar inputs."
)]
pub fn look_in_year(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building_index: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
) -> Result<Look, DataError> {
    look_in_year_seeded(
        rules,
        place,
        land,
        building_index,
        month,
        year,
        prices,
        jobs,
        0,
    )
}

/// Forecast a switch with the master seed used for its dated settlement.
///
/// # Errors
/// Returns a data error for invalid inputs or missing rule definitions.
#[expect(
    clippy::too_many_arguments,
    reason = "Each alternative follows the score and settlement at a stated moment."
)]
pub fn look_in_year_seeded(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building_index: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
    seed: u64,
) -> Result<Look, DataError> {
    look_in_year_with_context(
        rules,
        place,
        land,
        building_index,
        month,
        year,
        prices,
        jobs,
        seed,
        None,
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The look carries the seeded settlement and shared place snapshot."
)]
fn look_in_year_with_context(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building_index: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
    seed: u64,
    shared: Option<&PlaceLookContext>,
) -> Result<Look, DataError> {
    if !(1..=12).contains(&month) || prices.len() != rules.goods.len() {
        return Err(missing_data("look".into(), "invalid month or prices"));
    }
    let when = ck_sim::GameTime::from_date(Date {
        year: year.unwrap_or(1),
        month,
        day: 1,
        hour: 12,
    })
    .map_err(|_| missing_data("look".into(), "invalid settlement date"))?;
    let building = place
        .buildings
        .get(building_index)
        .ok_or_else(|| missing_data("look.building".into(), "unknown index"))?;
    let def = definition(rules, building)?;
    let free = free_capacity(def, building)?;
    if free > 0
        || !building.herds.is_empty()
        || def.methods.iter().any(|method| {
            method.size_units != 5 || !method.recipes.is_empty() || !method.jobs.is_empty()
        })
    {
        return look_capacity(
            rules,
            place,
            land,
            building_index,
            month,
            year,
            prices,
            jobs,
            free,
            when,
            seed,
            true,
            shared,
        );
    }
    let owned;
    let context = if let Some(shared) = shared {
        shared
    } else {
        owned = PlaceLookContext::new(rules, place, land, jobs, month, year, prices)?;
        &owned
    };
    let quality = context.quality;
    let base = &context.base;
    let usage = &context.usage;
    let old_herd_made = herd_output(rules, place, building, def, &building.herds, None)?;
    let mut per_level: BTreeMap<u32, (Wanted, Vec<Fraction>, Fraction)> = BTreeMap::new();
    let mut moves: Vec<MoveLook> = Vec::new();
    let mut answer: Option<usize> = None;
    let mut ordered_levels: Vec<&LevelRecord> = building
        .level_records
        .iter()
        .filter(|level| {
            context
                .eligibility
                .is_none_or(|date| level.last_switch.is_none_or(|stamp| stamp < date))
        })
        .collect();
    ordered_levels.sort_by_key(|level| level.number);
    let ordered_levels = single_sources(
        rules,
        place,
        building,
        def,
        &ordered_levels,
        month,
        quality,
        prices,
        base,
    )?;
    for (target_index, target) in def.methods.iter().enumerate() {
        for level in &ordered_levels {
            if target_index == level.method as usize {
                continue;
            }
            let Some(ground) = target_ground(
                rules,
                place,
                land,
                usage,
                building_index,
                level,
                target_index,
            )?
            else {
                continue;
            };
            if let std::collections::btree_map::Entry::Vacant(slot) = per_level.entry(level.number)
            {
                let own = own_output(rules, place, building, def, level, month, quality)?;
                let want = wanted_without(rules, base, &own);
                let old = if level.paused {
                    vec![Fraction::integer(0); rules.goods.len()]
                } else {
                    output(
                        rules,
                        place,
                        building,
                        def,
                        &def.methods[level.method as usize],
                        level.ground.as_deref(),
                        level.paydays,
                        month,
                        quality,
                        true,
                        None,
                    )?
                };
                let old_value = value(rules, &old, &want, prices);
                slot.insert((want, old, old_value));
            }
            let (want, _, old_value) = &per_level[&level.number];
            let exact = candidate_for_move(
                rules,
                place,
                building,
                def,
                building_index,
                &[level.number],
                target_index,
                std::slice::from_ref(&ground),
                year.unwrap_or(1).max(1),
                month,
                prices,
                quality,
                when,
                seed,
            )?;
            let new = output(
                rules,
                place,
                building,
                def,
                target,
                ground.as_deref(),
                0,
                month,
                quality,
                true,
                Some(&exact),
            )?;
            let slow = output(
                rules,
                place,
                building,
                def,
                target,
                ground.as_deref(),
                if target.grows { 0 } else { 13 },
                month,
                quality,
                false,
                Some(&exact),
            )?;
            let new_value = value(rules, &new, want, prices);
            // The herd calculation derives the candidate levels from the old record;
            // its staffing is the post-transfer staffing.
            let mut herd_candidate = exact.clone();
            herd_candidate
                .method_levels
                .clone_from(&building.method_levels);
            let (heads, gone, founders, dead) =
                switching_heads(rules, &herd_candidate, def, level, target)?;
            let old_herd = value(rules, &old_herd_made, want, prices);
            let (_, _, candidate_factor) =
                projected_staffing_candidate(place, building, def, &exact)?;
            let new_herd = value(
                rules,
                &herd_output(rules, place, building, def, &heads, Some(&candidate_factor))?,
                want,
                prices,
            );
            let staying = old_value.add(&old_herd.saturating_sub(&new_herd));
            let switching = new_value.add(&new_herd.saturating_sub(&old_herd));
            let mut unpaid = Fraction::integer(0);
            for (good, account) in &level.unpaid_work {
                let i = rules
                    .goods
                    .iter()
                    .position(|g| g.id == *good)
                    .ok_or_else(|| missing_data(format!("goods.{good}"), "missing"))?;
                unpaid = unpaid.add(&Fraction::new(
                    account.mul(&Big::new(u128::from(prices[i]))),
                    Big::new(144_000),
                ));
            }
            let slow_start = new_value.saturating_sub(&value(rules, &slow, want, prices));
            let lost = gone
                .iter()
                .zip(&dead)
                .map(|(slaughter, deaths)| slaughter.saturating_add(*deaths))
                .collect::<Vec<_>>();
            let herd_cost = herd_loss(rules, &lost, &founders, prices)?;
            let threshold = staying
                .add(&staying.mul(&Fraction::ratio(
                    u128::from(rules.method_switch_margin_pm),
                    1000,
                )))
                .add(&unpaid)
                .add(&slow_start)
                .add(&herd_cost);
            let surplus = SignedFraction::difference(&switching, &threshold);
            let entry = MoveLook {
                level: level.number,
                method: target_index,
                ground,
                plan: None,
                staying,
                switching,
                unpaid,
                slow_start,
                herd_cost,
                surplus,
            };
            if entry.surplus.positive()
                && answer.is_none_or(|i| entry.surplus.cmp(&moves[i].surplus) == Ordering::Greater)
            {
                answer = Some(moves.len());
            }
            moves.push(entry);
        }
    }
    Ok(Look { moves, answer })
}

#[cfg(test)]
pub(super) fn look_with_test_offers(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building: usize,
    month: u8,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
) -> Result<Look, DataError> {
    look_in_year_with_test_offers(rules, place, land, building, month, None, prices, jobs)
}
#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "The fixture wrapper preserves the forecast API."
)]
pub(super) fn look_in_year_with_test_offers(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
) -> Result<Look, DataError> {
    let mut place = place.clone();
    for building in &mut place.buildings {
        let def = definition(rules, building)?;
        for method in &def.methods {
            for job in &method.jobs {
                building.wage_offers.entry(job.id.clone()).or_insert(0);
            }
        }
    }
    look_in_year(rules, &place, land, building, month, year, prices, jobs)
}

/// Makes the move the look chose for one building, at once: the level changes method and ground and starts over, the building's
/// sums follow its records, and a herd that no longer fits is slaughtered and its yield goes to stock; where a kind has no
/// animals and the new method keeps animals, founders arrive.
#[expect(
    clippy::too_many_arguments,
    reason = "Settlement needs the chosen move and its dated price snapshot."
)]
#[expect(
    clippy::too_many_lines,
    reason = "The move settles staff, herd and fleece as one operation"
)]
fn make_move(
    rules: &Rules,
    place: &mut PlaceState,
    building_index: usize,
    entry: &MoveLook,
    year: u16,
    month: u8,
    prices: &[u64],
    quality: u16,
    ledger: &mut super::PlaceProductionLedger,
    seed: u64,
) -> Result<(), DataError> {
    let def = definition(rules, &place.buildings[building_index])?;
    let target = &def.methods[entry.method];
    let forecast_place = place.clone();
    let building = &mut place.buildings[building_index];
    let fallback = MovePlan {
        sources: vec![entry.level],
        grounds: vec![entry.ground.clone()],
    };
    let plan = entry.plan.as_ref().unwrap_or(&fallback);
    let when = ck_sim::GameTime::from_date(Date {
        year,
        month,
        day: 1,
        hour: 12,
    })
    .map_err(|_| missing_data("switch.date".into(), "invalid settlement date"))?;
    replace_levels(
        rules,
        &mut place.pops,
        building,
        def,
        building_index,
        &plan.sources,
        entry.method,
        &plan.grounds,
        year,
        month,
        prices,
        quality,
        Some(SettlementContext {
            trade: &mut place.trade,
            place: &place.id,
            when,
            seed,
        }),
        &place.waters,
        Some(&forecast_place),
    )?;
    let (_, gone, founders, dead) = switching_heads_for(
        rules,
        building,
        def,
        &building.method_levels,
        is_land(target),
        target
            .herding
            .as_deref()
            .map(|species| (species, plan.grounds.len() as u64)),
    )?;
    let mut output = vec![0_u64; rules.goods.len()];
    if building.herds.len() == rules.herd_species.len() {
        for (species_index, species) in rules.herd_species.iter().enumerate() {
            let slaughtered = gone[species_index];
            let leaving = slaughtered
                .checked_add(dead[species_index])
                .ok_or_else(|| missing_data("herds.fleece".into(), "head count overflow"))?;
            if let Some(total) = building.recipe_state.fleece.get_mut(&species.animal) {
                *total -=
                    super::herd::fleece_share(*total, building.herds[species_index], leaving)?;
            }
            if slaughtered > 0 {
                for item in &species.yields {
                    let Some(good_index) = rules.goods.iter().position(|good| good.id == item.good)
                    else {
                        continue;
                    };
                    let units = slaughtered.checked_mul(item.units).ok_or_else(|| {
                        missing_data(
                            format!("herds.slaughter.{}", item.good),
                            "slaughter yield overflow",
                        )
                    })?;
                    output[good_index] =
                        output[good_index].checked_add(units).ok_or_else(|| {
                            missing_data(
                                format!("herds.slaughter.{}", item.good),
                                "slaughter stock overflow",
                            )
                        })?;
                }
            }
            building.herds[species_index] =
                building.herds[species_index] - slaughtered - dead[species_index]
                    + founders[species_index];
            ledger.herd_deaths[species_index] = ledger.herd_deaths[species_index]
                .checked_add(dead[species_index])
                .ok_or_else(|| missing_data("ledger.herds".into(), "death total overflow"))?;
            ledger.herd_slaughter[species_index] = ledger.herd_slaughter[species_index]
                .checked_add(slaughtered)
                .ok_or_else(|| missing_data("ledger.herds".into(), "slaughter total overflow"))?;
            ledger.herd_arrivals[species_index] = ledger.herd_arrivals[species_index]
                .checked_add(founders[species_index])
                .ok_or_else(|| missing_data("ledger.herds".into(), "arrival total overflow"))?;
        }
    }
    if output.iter().all(|units| *units == 0) {
        return Ok(());
    }
    for (good_index, units) in output.iter().copied().enumerate() {
        add_counter_units(
            &mut place.counters.current.produced,
            rules.goods.len(),
            good_index,
            units,
            "counters.produced",
        )?;
        ledger.produced[good_index] = ledger.produced[good_index]
            .checked_add(units)
            .ok_or_else(|| missing_data("ledger.production".into(), "production total overflow"))?;
    }
    for (good_index, units) in output
        .into_iter()
        .enumerate()
        .filter(|(_, units)| *units > 0)
    {
        settle_overflow(
            rules,
            &mut place.pops,
            &mut place.buildings,
            building_index,
            good_index,
            &[(None, units)],
            &mut place.counters,
            ledger,
        )?;
    }
    Ok(())
}

/// Recheck and apply saved moves in building order after the month's payday.
#[cfg(test)]
pub(super) fn run_place_switches(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    date: Date,
    prices: &[u64],
    ledger: &mut super::PlaceProductionLedger,
    seed: u64,
) -> Result<(), DataError> {
    run_place_switches_with_estates(rules, place, land, date, prices, ledger, seed, None)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Switches update the place, its production ledger and saved estate holds together."
)]
pub(super) fn run_place_switches_with_estates(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    date: Date,
    prices: &[u64],
    ledger: &mut super::PlaceProductionLedger,
    seed: u64,
    mut book: Option<&mut crate::contracts::ContractBook>,
) -> Result<(), DataError> {
    for building_index in 0..place.buildings.len() {
        let Some(plan) = place.buildings[building_index].planned_move.take() else {
            continue;
        };
        let building = &place.buildings[building_index];
        if building.abandoned
            || building.records_version != plan.records_version
            || plan.grounds.is_empty()
        {
            continue;
        }
        let def = definition(rules, building)?;
        let Some(target) = def.methods.get(plan.target as usize) else {
            continue;
        };
        if target.size_units == 0 {
            continue;
        }
        let mut sources = Vec::new();
        let mut free = free_capacity(def, building)?;
        let mut valid = true;
        for source in &plan.sources {
            let Some(record) = building
                .level_records
                .iter()
                .find(|record| record.number == source.number)
            else {
                valid = false;
                break;
            };
            if record.method != source.method
                || record.ground != source.ground
                || record
                    .last_switch
                    .is_some_and(|stamp| stamp >= (date.year, date.month))
                || sources
                    .iter()
                    .any(|other: &&LevelRecord| other.number == record.number)
            {
                valid = false;
                break;
            }
            let Some(method) = def.methods.get(record.method as usize) else {
                valid = false;
                break;
            };
            free = free.saturating_add(u64::from(method.size_units));
            sources.push(record);
        }
        let needed = (plan.grounds.len() as u64).saturating_mul(u64::from(target.size_units));
        if !valid
            || free < needed
            || !saved_grounds_fit(rules, place, land, def, &sources, target, &plan.grounds)?
        {
            continue;
        }
        let zero = Fraction::integer(0);
        let entry = MoveLook {
            level: plan.sources.first().map_or(0, |source| source.number),
            method: plan.target as usize,
            ground: plan.grounds[0].clone(),
            plan: Some(MovePlan {
                sources: plan.sources.iter().map(|source| source.number).collect(),
                grounds: plan.grounds,
            }),
            staying: zero.clone(),
            switching: zero.clone(),
            unpaid: zero.clone(),
            slow_start: zero.clone(),
            herd_cost: zero.clone(),
            surplus: SignedFraction::difference(&zero, &zero),
        };
        make_move(
            rules,
            place,
            building_index,
            &entry,
            date.year,
            date.month,
            prices,
            mean_fertility(land)?,
            ledger,
            seed,
        )?;
        if let Some(book) = book.as_deref_mut() {
            for (species, &heads) in place.buildings[building_index].herds.iter().enumerate() {
                book.reconcile_herd_locks(
                    &place.id,
                    u32::try_from(building_index).map_err(|_| {
                        missing_data("switch.estate".into(), "building index overflow")
                    })?,
                    u32::try_from(species)
                        .map_err(|_| missing_data("switch.estate".into(), "herd index overflow"))?,
                    heads,
                )
                .map_err(|problem| missing_data("switch.estate".into(), problem))?;
            }
        }
    }
    Ok(())
}

fn forecast_start(date: Date) -> Result<(u16, u8), DataError> {
    if date.month == 12 {
        Ok((
            date.year
                .checked_add(1)
                .ok_or_else(|| missing_data("look.date".into(), "year overflow"))?,
            1,
        ))
    } else if (1..12).contains(&date.month) {
        Ok((date.year, date.month + 1))
    } else {
        Err(missing_data("look.date".into(), "invalid month"))
    }
}

/// Decide on scheduled days, after exchange and consumption; decisions wait for the next payday.
pub(super) fn plan_place_switches(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    date: Date,
    seed: u64,
) -> Result<(), DataError> {
    let (forecast_year, forecast_month) = forecast_start(date)?;
    let jobs = BTreeMap::new();
    let prices = place.month_opening_prices_milli.clone();
    let mut shared = None;
    for building_index in 0..place.buildings.len() {
        let building = &place.buildings[building_index];
        let def = definition(rules, building)?;
        if building.abandoned
            || building.planned_move.is_some()
            || def.methods.is_empty()
            || !look_on_day(def.look, &place.id, building_index, date)?
        {
            continue;
        }
        let free = free_capacity(def, building)?;
        let can_open = def
            .methods
            .iter()
            .any(|method| method.size_units > 0 && u64::from(method.size_units) <= free);
        if !can_open && (def.methods.len() < 2 || building.level_records.is_empty()) {
            continue;
        }
        if shared.is_none() {
            shared = Some(PlaceLookContext::new(
                rules,
                place,
                land,
                &jobs,
                forecast_month,
                Some(forecast_year),
                &prices,
            )?);
            shared.as_mut().expect("just initialized").eligibility = Some((date.year, date.month));
        }
        let result = look_in_year_with_context(
            rules,
            place,
            land,
            building_index,
            forecast_month,
            Some(forecast_year),
            &prices,
            &jobs,
            seed,
            shared.as_ref(),
        )?;
        if let Some(answer) = result.answer {
            let entry = &result.moves[answer];
            let fallback = MovePlan {
                sources: vec![entry.level],
                grounds: vec![entry.ground.clone()],
            };
            let selected = entry.plan.as_ref().unwrap_or(&fallback);
            let sources = selected
                .sources
                .iter()
                .map(|number| {
                    let record = building
                        .level_records
                        .iter()
                        .find(|record| record.number == *number)
                        .expect("look selects existing records");
                    super::PlannedSource {
                        number: record.number,
                        method: record.method,
                        ground: record.ground.clone(),
                    }
                })
                .collect();
            let plan = super::PlannedMove {
                records_version: building.records_version,
                sources,
                target: u32::try_from(entry.method)
                    .map_err(|_| missing_data("look.method".into(), "method index overflow"))?,
                grounds: selected.grounds.clone(),
            };
            place.buildings[building_index].planned_move = Some(plan);
        }
    }
    Ok(())
}

#[cfg(test)]
mod cadence_tests {
    use super::*;
    use ck_sim::Canonical;

    fn day(year: u16, month: u8, day: u8) -> Date {
        Date {
            year,
            month,
            day,
            hour: 12,
        }
    }

    #[test]
    fn winter_endpoints_and_no_other_season_are_deterministic() {
        assert!(look_on_day(LookCadence::Winter, "winter", 61, day(768, 11, 1)).unwrap());
        assert!(look_on_day(LookCadence::Winter, "winter", 152, day(769, 1, 31)).unwrap());
        for month in 2..=10 {
            for date in 1..=super::super::days_in_month(769, month).unwrap() {
                assert!(
                    !look_on_day(LookCadence::Winter, "winter", 61, day(769, month, date)).unwrap()
                );
            }
        }
        assert_eq!(
            look_on_day(LookCadence::Winter, "winter", 61, day(768, 11, 1)),
            look_on_day(LookCadence::Winter, "winter", 61, day(768, 11, 1))
        );
    }

    #[test]
    fn default_quarters_have_one_day_and_none_never_looks() {
        for quarter in 0..4 {
            let mut looks = 0;
            for month in (quarter * 3 + 1)..=(quarter * 3 + 3) {
                for date in 1..=super::super::days_in_month(768, month).unwrap() {
                    let date = day(768, month, date);
                    looks +=
                        u32::from(look_on_day(LookCadence::Quarterly, "fixture", 3, date).unwrap());
                    assert!(!look_on_day(LookCadence::None, "fixture", 3, date).unwrap());
                }
            }
            assert_eq!(looks, 1);
        }
    }

    #[test]
    fn saved_plan_preserves_sources_grounds_and_record_version() {
        let plan = super::super::PlannedMove {
            records_version: 42,
            sources: vec![super::super::PlannedSource {
                number: 1,
                method: 2,
                ground: Some("pasture".into()),
            }],
            target: 3,
            grounds: vec![Some("bog".into()), None],
        };
        let mut bytes = Vec::new();
        plan.encode(&mut bytes).unwrap();
        let mut reader = ck_sim::Reader::new(&bytes);
        assert_eq!(
            super::super::PlannedMove::decode(&mut reader).unwrap(),
            plan
        );
        reader.finish().unwrap();
    }
}

#[cfg(test)]
mod fraction_tests {
    use super::*;
    use ck_sim::Canonical;
    #[test]
    fn fractional_good_inputs_survive_across_paydays() {
        let (mut rules, mut place) = fixture(100, "oats");
        let input = rules
            .goods
            .iter()
            .position(|item| item.id == "oats")
            .unwrap();
        let output_good = rules
            .goods
            .iter()
            .position(|item| item.id == "beef")
            .unwrap();
        let index = rules
            .buildings
            .iter()
            .position(|item| item.id == "farm")
            .unwrap();
        let mut method = rules.buildings[index].methods[0].clone();
        method.id = "fractional_goods".into();
        method.resource = "none".into();
        method.annual_output.clear();
        method.score_share_pm.clear();
        method.producer = Some("peasant_labour".into());
        method.recipes = vec![super::super::Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: super::super::RecipeInput::Good("oats".into()),
            work_milli: 1000,
            outputs_milli: BTreeMap::from([("beef".into(), 1000)]),
            season: None,
        }];
        let method_index = rules.buildings[index].methods.len();
        rules.buildings[index].methods.push(method);
        let def = &rules.buildings[index];
        let building = &mut place.buildings[0];
        building.level_records[0].method = u32::try_from(method_index).unwrap();
        building.level_records[0].ground = None;
        building.method_levels = vec![0; def.methods.len()];
        building.method_levels[method_index] = 1;
        building.stock.fill(0);
        building.stock[input] = 1;
        let pools = building_job_pools(def, &building.method_levels).unwrap();
        let staff = vec![num_rational::BigRational::new(1.into(), 3.into())];
        let mut prices = vec![0; rules.goods.len()];
        prices[output_good] = 1000;
        let mut output = vec![0; rules.goods.len()];
        let mut opened = output.clone();
        let mut slaughter = vec![0; rules.herd_species.len()];
        let mut head_months =
            vec![num_rational::BigRational::from_integer(0.into()); rules.herd_species.len()];
        let soft = vec![Some(0); rules.herd_species.len()];
        for month in 0..3 {
            super::super::recipe::settle_all_exact(
                &rules,
                def,
                building,
                &pools,
                &staff,
                1,
                1,
                1000,
                1,
                &prices,
                &mut output,
                &mut opened,
                &mut slaughter,
                &mut head_months,
                &soft,
                None,
                None,
                None,
            )
            .unwrap();
            if month == 1 {
                let mut bytes = Vec::new();
                building.recipe_state.encode(&mut bytes).unwrap();
                building.recipe_state =
                    super::super::RecipeState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(
            (opened[input], building.stock[input], output[output_good]),
            (1, 0, 1)
        );
    }
    #[test]
    fn fractional_butcher_days_survive_across_paydays() {
        let (mut rules, mut place) = fixture(100, "oats");
        let cattle = rules
            .herd_species
            .iter()
            .position(|item| item.animal == "cattle")
            .unwrap();
        let beef = rules
            .goods
            .iter()
            .position(|item| item.id == "beef")
            .unwrap();
        let index = rules
            .buildings
            .iter()
            .position(|item| item.id == "farm")
            .unwrap();
        let method = rules.buildings[index]
            .methods
            .iter()
            .position(|item| item.id == "butchering")
            .unwrap();
        let recipes = &mut rules.buildings[index].methods[method].recipes;
        recipes.retain(|item| matches!(&item.input, super::super::RecipeInput::Butcher(species) if species == "cattle"));
        let def = &rules.buildings[index];
        let building = &mut place.buildings[0];
        building.level_records[0].method = u32::try_from(method).unwrap();
        building.level_records[0].ground = None;
        building.method_levels.fill(0);
        building.method_levels[method] = 1;
        building.herds.fill(0);
        building.herds[cattle] = 1;
        building.recipe_state.culture = Some("connachta".into());
        let pools = building_job_pools(def, &building.method_levels).unwrap();
        let staff = vec![num_rational::BigRational::new(1.into(), 3.into())];
        let mut prices = vec![0; rules.goods.len()];
        prices[beef] = 1000;
        let mut output = vec![0; rules.goods.len()];
        let mut opened = output.clone();
        let mut slaughter = vec![0; rules.herd_species.len()];
        let mut head_months =
            vec![num_rational::BigRational::from_integer(0.into()); rules.herd_species.len()];
        let soft = vec![Some(0); rules.herd_species.len()];
        for month in 0..6 {
            super::super::recipe::settle_all_exact(
                &rules,
                def,
                building,
                &pools,
                &staff,
                1,
                1,
                1000,
                1,
                &prices,
                &mut output,
                &mut opened,
                &mut slaughter,
                &mut head_months,
                &soft,
                None,
                None,
                None,
            )
            .unwrap();
            if month == 1 {
                let mut bytes = Vec::new();
                building.recipe_state.encode(&mut bytes).unwrap();
                building.recipe_state =
                    super::super::RecipeState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(output[beef], 220);
        assert!(building.recipe_state.work_in_hand.is_empty());
    }
    #[test]
    fn a_new_herding_record_gets_founders_only_when_the_herd_is_empty() {
        let (rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap();
        let method = def
            .methods
            .iter()
            .position(|item| item.herding.as_deref() == Some("cattle"))
            .unwrap();
        let cattle = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "cattle")
            .unwrap();
        let building = &mut place.buildings[0];
        building.level_records[0].method = u32::try_from(method).unwrap();
        building.level_records[0].ground = Some("pasture".into());
        building.method_levels.fill(0);
        building.method_levels[method] = 1;
        (building.method_suitability, building.herd_grazing_sums) =
            derive_level_sums(&rules, def, &building.level_records).unwrap();
        building.herds.fill(0);
        let (heads, gone, founders, dead) = switching_heads_for(
            &rules,
            building,
            def,
            &building.method_levels,
            true,
            Some(("cattle", 1)),
        )
        .unwrap();
        assert_eq!(
            (heads[cattle], gone[cattle], founders[cattle], dead[cattle]),
            (2, 0, 2, 0)
        );
        building.herds = heads;
        let (_, _, founders, _) = switching_heads_for(
            &rules,
            building,
            def,
            &building.method_levels,
            true,
            Some(("cattle", 1)),
        )
        .unwrap();
        assert_eq!(founders[cattle], 0);
    }
    #[test]
    fn joint_projection_does_not_let_dead_or_butchered_heads_produce_again() {
        let (mut rules, mut place) = fixture(100, "oats");
        let cattle = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "cattle")
            .unwrap();
        rules.herd_species[cattle].births_pm_year = 0;
        rules.herd_species[cattle].deaths_pm_year = 80;
        let animal = rules
            .goods
            .iter()
            .position(|good| good.id == "cattle")
            .unwrap();
        let beef = rules
            .goods
            .iter()
            .position(|good| good.id == "beef")
            .unwrap();
        let def_index = rules
            .buildings
            .iter()
            .position(|building| building.id == "farm")
            .unwrap();
        let method = rules.buildings[def_index]
            .methods
            .iter()
            .position(|method| method.id == "butchering")
            .unwrap();
        rules.buildings[def_index].methods[method].recipes.retain(|recipe| matches!(&recipe.input, super::super::RecipeInput::Butcher(species) if species == "cattle"));
        rules.buildings[def_index].methods[method].recipes[0].outputs_milli =
            BTreeMap::from([("beef".into(), 25_000)]);
        let def = &rules.buildings[def_index];
        let building = &mut place.buildings[0];
        building.level_records[0].method = u32::try_from(method).unwrap();
        building.level_records[0].ground = None;
        building.level_records[0].paused = false;
        building.method_levels.fill(0);
        building.method_levels[method] = 1;
        building.herds.fill(0);
        building.herds[cattle] = 12;
        building.herd_birth_carries.fill(0);
        building.herd_death_carries.fill(0);
        building.herd_grazing_sums.fill(0);
        building.recipe_state.culture = Some("connachta".into());
        let pools = building_job_pools(def, &building.method_levels).unwrap();
        let staff = vec![num_rational::BigRational::new(22.into(), 31.into())];
        assert_eq!(pools.len(), 1);
        let mut prices = vec![0; rules.goods.len()];
        prices[animal] = 20;
        prices[beef] = 1;
        let result =
            joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
        assert_eq!(result.output[beef], Fraction::integer(275));
        assert_eq!(result.debit, Fraction::integer(220));
        assert!(result.growth.negative);
        assert_eq!(result.growth.magnitude, Fraction::integer(20));
    }
    #[test]
    fn joint_projection_milks_only_each_months_survivors() {
        let (mut rules, mut place) = fixture(100, "oats");
        let cattle = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "cattle")
            .unwrap();
        rules.herd_species[cattle].births_pm_year = 0;
        rules.herd_species[cattle].deaths_pm_year = 80;
        let animal = rules
            .goods
            .iter()
            .position(|good| good.id == "cattle")
            .unwrap();
        let milk = rules
            .goods
            .iter()
            .position(|good| good.id == "cow_milk")
            .unwrap();
        let def_index = rules
            .buildings
            .iter()
            .position(|building| building.id == "farm")
            .unwrap();
        let method = rules.buildings[def_index]
            .methods
            .iter()
            .position(|method| method.id == "milking")
            .unwrap();
        let recipes = &mut rules.buildings[def_index].methods[method].recipes;
        recipes.retain(|recipe| matches!(&recipe.input, super::super::RecipeInput::Milk(species) if species == "cattle"));
        recipes[0].outputs_milli = BTreeMap::from([("cow_milk".into(), 1000)]);
        recipes[0].work_milli = 1000;
        recipes[0].season = None;
        let def = &rules.buildings[def_index];
        let building = &mut place.buildings[0];
        building.level_records[0].method = u32::try_from(method).unwrap();
        building.level_records[0].ground = None;
        building.method_levels.fill(0);
        building.method_levels[method] = 1;
        building.herds.fill(0);
        building.herds[cattle] = 12;
        building.herd_birth_carries.fill(0);
        building.herd_death_carries.fill(0);
        building.herd_grazing_sums.fill(0);
        building.recipe_state.culture = Some("connachta".into());
        let pools = building_job_pools(def, &building.method_levels).unwrap();
        let staff = vec![num_rational::BigRational::from_integer(2.into())];
        let mut prices = vec![0; rules.goods.len()];
        prices[animal] = 20;
        prices[milk] = 1;
        let result =
            joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
        let mut heads = 12;
        let mut carry = 0;
        let mut expected = 0_u128;
        for _ in 0..12 {
            let step = super::super::herd::step(&super::super::herd::Step {
                heads,
                room: 0,
                soft_limit: 0,
                births_pm_year: 0,
                deaths_pm_year: 80,
                grazing_pm: 0,
                birth_season_pm: 0,
                care: &num_rational::BigRational::from_integer(1.into()),
                birth_carry: 0,
                death_carry: carry,
            })
            .unwrap();
            heads = step.heads;
            carry = step.death_carry;
            expected += u128::from(heads);
        }
        assert_eq!(result.output[milk], Fraction::integer(expected));
        assert!(result.growth.negative);
        assert_eq!(result.debit, Fraction::integer(0));
    }

    fn assert_november_ordinary_maturity() {
        let (mut rules, place) = fixture(1200, "oats");
        let (year, month) = forecast_start(Date {
            year: 768,
            month: 11,
            day: 14,
            hour: 12,
        })
        .unwrap();
        assert_eq!((year, month), (768, 12));
        let building = &place.buildings[1];
        let oats = crate::tests::good_at(&rules, "oats");
        for (season_month, numerator) in [(11, 1), (10, 12)] {
            let mut season = vec![0; 12];
            season[season_month] = 1000;
            rules.seasons.insert("grain".into(), season);
            let def = definition(&rules, building).unwrap();
            let record = &building.level_records[0];
            let forecast = |full| {
                output(
                    &rules,
                    &place,
                    building,
                    def,
                    &def.methods[0],
                    record.ground.as_deref(),
                    1,
                    month,
                    1000,
                    full,
                    None,
                )
                .unwrap()[oats]
                    .clone()
            };
            let mature = forecast(true);
            let growing = forecast(false);
            assert_ne!(mature, Fraction::integer(0));
            assert_eq!(
                growing.mul(&Fraction::integer(12)),
                mature.mul(&Fraction::integer(numerator)),
                "season month {}",
                season_month + 1
            );
        }
    }

    #[test]
    fn november_look_pairs_december_and_november_shares_with_their_maturity() {
        assert_november_ordinary_maturity();
    }

    #[test]
    fn november_look_forecasts_december_through_the_next_november_once() {
        let (mut rules, mut place) = fixture(100, "oats");
        let cattle = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "cattle")
            .unwrap();
        rules.herd_species[cattle].births_pm_year = 0;
        rules.herd_species[cattle].deaths_pm_year = 0;
        rules.seasons.insert(
            "november_milk".into(),
            vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000, 0],
        );
        let milk = rules
            .goods
            .iter()
            .position(|good| good.id == "cow_milk")
            .unwrap();
        let def_index = rules
            .buildings
            .iter()
            .position(|building| building.id == "farm")
            .unwrap();
        rules.buildings[def_index]
            .herds
            .get_mut("cattle")
            .unwrap()
            .maximum = 100;
        let herding = rules.buildings[def_index]
            .methods
            .iter()
            .position(|method| method.herding.as_deref() == Some("cattle"))
            .unwrap();
        let method = rules.buildings[def_index]
            .methods
            .iter()
            .position(|method| method.id == "milking")
            .unwrap();
        let recipes = &mut rules.buildings[def_index].methods[method].recipes;
        recipes.retain(|recipe| matches!(&recipe.input, super::super::RecipeInput::Milk(species) if species == "cattle"));
        recipes[0].outputs_milli = BTreeMap::from([("cow_milk".into(), 1000)]);
        recipes[0].work_milli = 1000;
        recipes[0].season = Some("november_milk".into());
        let def = &rules.buildings[def_index];
        let building = &mut place.buildings[0];
        building.level_records = vec![
            crate::tests::level(0, u32::try_from(herding).unwrap(), Some("pasture"), 13),
            crate::tests::level(1, u32::try_from(method).unwrap(), None, 13),
        ];
        building.method_levels.fill(0);
        building.method_levels[herding] = 1;
        building.method_levels[method] = 1;
        building.herds.fill(0);
        building.herds[cattle] = 30;
        building.herd_birth_carries.fill(0);
        building.herd_death_carries.fill(0);
        (building.method_suitability, building.herd_grazing_sums) =
            derive_level_sums(&rules, def, &building.level_records).unwrap();
        building.recipe_state.culture = Some("connachta".into());
        let pools = building_job_pools(def, &building.method_levels).unwrap();
        let staff = pools
            .iter()
            .map(|pool| num_rational::BigRational::from_integer(pool.places.into()))
            .collect::<Vec<_>>();
        let prices = vec![1; rules.goods.len()];
        let (year, month) = forecast_start(Date {
            year: 768,
            month: 11,
            day: 14,
            hour: 12,
        })
        .unwrap();
        assert_eq!((year, month), (768, 12));
        let projection = joint_projection(
            &rules, building, def, &pools, &staff, 1000, year, month, &prices,
        )
        .unwrap();
        assert_eq!(projection.output[milk], Fraction::integer(30));
        assert_november_ordinary_maturity();
    }
    #[test]
    fn joint_projection_applies_birth_season_before_that_months_milk() {
        let (mut rules, mut place) = fixture(100, "oats");
        let cattle = rules
            .herd_species
            .iter()
            .position(|s| s.animal == "cattle")
            .unwrap();
        rules.herd_species[cattle].births_pm_year = 1000;
        rules.herd_species[cattle].deaths_pm_year = 0;
        rules.seasons.insert(
            "herd_births".into(),
            vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        );
        let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
        let herd = rules.buildings[farm_index]
            .methods
            .iter()
            .position(|m| m.herding.as_deref() == Some("cattle"))
            .unwrap();
        let milk_method = rules.buildings[farm_index]
            .methods
            .iter()
            .position(|m| m.id == "milking")
            .unwrap();
        let recipes = &mut rules.buildings[farm_index].methods[milk_method].recipes;
        recipes.retain(|r| matches!(&r.input, super::super::RecipeInput::Milk(s) if s == "cattle"));
        recipes[0].outputs_milli = BTreeMap::from([("cow_milk".into(), 1000)]);
        recipes[0].work_milli = 1000;
        recipes[0].season = None;
        let def = &rules.buildings[farm_index];
        let building = &mut place.buildings[0];
        building.level_records = vec![
            crate::tests::level(0, u32::try_from(herd).unwrap(), Some("pasture"), 13),
            crate::tests::level(1, u32::try_from(milk_method).unwrap(), None, 13),
        ];
        building.method_levels.fill(0);
        building.method_levels[herd] = 1;
        building.method_levels[milk_method] = 1;
        let (suitability, grazing) =
            derive_level_sums(&rules, def, &building.level_records).unwrap();
        building.method_suitability = suitability;
        building.herd_grazing_sums = grazing;
        building.herds.fill(0);
        building.herds[cattle] = 10;
        building.herd_birth_carries.fill(0);
        building.herd_death_carries.fill(0);
        building.recipe_state.culture = Some("connachta".into());
        let pools = building_job_pools(def, &building.method_levels).unwrap();
        let staff = pools
            .iter()
            .map(|pool| num_rational::BigRational::from_integer(pool.places.into()))
            .collect::<Vec<_>>();
        let mut prices = vec![0; rules.goods.len()];
        let milk = rules.goods.iter().position(|g| g.id == "cow_milk").unwrap();
        prices[milk] = 1;
        let result =
            joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
        assert_eq!(result.output[milk], Fraction::integer(240));
    }

    #[test]
    fn joint_projection_opens_a_stored_input_once_over_the_year() {
        let (mut rules, mut place) = fixture(100, "oats");
        crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
        let input = rules
            .goods
            .iter()
            .position(|good| good.id == "oats")
            .unwrap();
        let product = rules
            .goods
            .iter()
            .position(|good| good.id == "cow_milk")
            .unwrap();
        let def_index = rules
            .buildings
            .iter()
            .position(|building| building.id == "farm")
            .unwrap();
        let mut method = rules.buildings[def_index].methods[0].clone();
        method.id = "fixture_recipe".into();
        method.resource = "none".into();
        method.grows = false;
        method.annual_output.clear();
        method.score_share_pm.clear();
        method.producer = Some("peasant_labour".into());
        method.recipes = vec![super::super::Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: super::super::RecipeInput::Good("oats".into()),
            work_milli: 1000,
            outputs_milli: BTreeMap::from([("cow_milk".into(), 1000)]),
            season: None,
        }];
        let method_index = rules.buildings[def_index].methods.len();
        rules.buildings[def_index].methods.push(method);
        let def = &rules.buildings[def_index];
        let building = &mut place.buildings[0];
        building.level_records[0].method = u32::try_from(method_index).unwrap();
        building.level_records[0].ground = None;
        building.method_levels = vec![0; def.methods.len()];
        building.method_levels[method_index] = 1;
        building.herds.fill(0);
        building.stock.fill(0);
        building.stock[input] = 1;
        crate::tests::stock_fixture_upkeep(&rules, building);
        let pools = building_job_pools(def, &building.method_levels).unwrap();
        let staff = pools
            .iter()
            .map(|pool| num_rational::BigRational::from_integer(pool.places.into()))
            .collect::<Vec<_>>();
        let mut prices = vec![0; rules.goods.len()];
        prices[input] = 90;
        prices[product] = 100;
        let result =
            joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
        assert_eq!(result.output[product], Fraction::integer(1));
        assert_eq!(result.debit, Fraction::integer(90));
        let mut base =
            wanted_base(&rules, &place, &BTreeMap::new(), 1, 1000, 768, &prices).unwrap();
        assert_eq!(base.produced[product], Fraction::integer(1));
        base.goods[product] = Fraction::integer(1);
        let others = wanted_without(
            &rules,
            &base,
            &vec![Fraction::integer(0); rules.goods.len()],
        );
        let own = wanted_without(&rules, &base, &result.output);
        assert_eq!(others.goods[product], Fraction::integer(0));
        assert_eq!(own.goods[product], Fraction::integer(1));
    }
    #[test]
    fn natural_look_keeps_carries_and_values_roomless_deaths() {
        let (mut rules, mut place) = fixture(100, "oats");
        let cattle = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "cattle")
            .unwrap();
        rules.herd_species[cattle].births_pm_year = 0;
        rules.herd_species[cattle].deaths_pm_year = 80;
        let animal = rules
            .goods
            .iter()
            .position(|good| good.id == "cattle")
            .unwrap();
        let def = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let herding = def
            .methods
            .iter()
            .position(|method| method.herding.as_deref() == Some("cattle"))
            .unwrap();
        let building = &mut place.buildings[0];
        building.herds.fill(0);
        building.herds[cattle] = 12;
        building.herd_birth_carries.fill(0);
        building.herd_death_carries.fill(0);
        building.level_records[0].method = u32::try_from(herding).unwrap();
        building.level_records[0].paused = true;
        building.method_levels.fill(0);
        building.method_levels[herding] = 1;
        building
            .employment
            .fill(super::super::Employment::default());
        let (_, grazing) = derive_level_sums(&rules, def, &building.level_records).unwrap();
        building.herd_grazing_sums = grazing;
        let mut prices = vec![0; rules.goods.len()];
        prices[animal] = 20;
        let staying =
            natural_herd_value(&rules, &place, &place.buildings[0], def, 1, &prices).unwrap();
        assert_eq!(staying.magnitude, Fraction::integer(0));
        let mut roomless = place.buildings[0].clone();
        roomless.level_records.clear();
        roomless.method_levels.fill(0);
        roomless.herd_grazing_sums.fill(0);
        let after = natural_herd_value(&rules, &place, &roomless, def, 1, &prices).unwrap();
        assert!(after.negative);
        assert_eq!(positive_difference(&staying, &after), after.magnitude);
        assert!(after.magnitude.cmp(&Fraction::integer(100)) == Ordering::Greater);
    }
    #[test]
    fn herd_growth_value_is_signed_and_scales_with_room() {
        let mut rules = crate::fixtures::shipped();
        let farm = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let method = farm
            .methods
            .iter()
            .find(|method| method.herding.as_deref() == Some("cattle"))
            .unwrap();
        let prices = vec![1000; rules.goods.len()];
        let value = monthly_herding_value(&rules, farm, &prices, method, Some("pasture")).unwrap();
        assert!(!value.negative);
        assert_eq!(value.magnitude, Fraction::ratio(1225, 2));
        let cattle = rules
            .herd_species
            .iter_mut()
            .find(|species| species.animal == "cattle")
            .unwrap();
        cattle.births_pm_year = 20;
        cattle.deaths_pm_year = 80;
        let farm = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let method = farm
            .methods
            .iter()
            .find(|method| method.herding.as_deref() == Some("cattle"))
            .unwrap();
        let value = monthly_herding_value(&rules, farm, &prices, method, Some("pasture")).unwrap();
        assert!(value.negative);
        assert_eq!(value.magnitude, Fraction::ratio(175, 2));
    }
    fn test_look(
        rules: &Rules,
        place: &PlaceState,
        land: &LandCounts,
        building: usize,
        month: u8,
        prices: &[u64],
        jobs: &BTreeMap<String, u64>,
    ) -> Result<Look, DataError> {
        let mut place = place.clone();
        for building in &mut place.buildings {
            if let Ok(def) = definition(rules, building) {
                test_offers(def, building);
            }
        }
        look(rules, &place, land, building, month, prices, jobs)
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "The wrapper preserves the forecast API while supplying test offers."
    )]
    fn test_look_in_year(
        rules: &Rules,
        place: &PlaceState,
        land: &LandCounts,
        building: usize,
        month: u8,
        year: Option<u16>,
        prices: &[u64],
        jobs: &BTreeMap<String, u64>,
    ) -> Result<Look, DataError> {
        let mut place = place.clone();
        for building in &mut place.buildings {
            if let Ok(def) = definition(rules, building) {
                test_offers(def, building);
            }
        }
        look_in_year(rules, &place, land, building, month, year, prices, jobs)
    }

    fn test_offers(def: &BuildingType, building: &mut BuildingState) {
        for method in &def.methods {
            for job in &method.jobs {
                building.wage_offers.entry(job.id.clone()).or_insert(0);
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The test wrapper supplies the complete offer table before the switch."
    )]
    fn test_make_move(
        rules: &Rules,
        place: &mut PlaceState,
        index: usize,
        entry: &MoveLook,
        year: u16,
        month: u8,
        quality: u16,
        ledger: &mut super::super::PlaceProductionLedger,
    ) -> Result<(), DataError> {
        let def = definition(rules, &place.buildings[index])?;
        test_offers(def, &mut place.buildings[index]);
        let prices = place.prices_milli.clone();
        make_move(
            rules, place, index, entry, year, month, &prices, quality, ledger, 0,
        )
    }

    fn fixture(annual: u64, good: &str) -> (Rules, PlaceState) {
        let mut rules = crate::tests::level_rules();
        rules.fertility_reference_pm = 1000;
        let mut other = rules
            .buildings
            .iter()
            .find(|b| b.id == "farm")
            .unwrap()
            .clone();
        other.id = "other".into();
        other.herds.clear();
        other.methods.truncate(4);
        other.methods[0].annual_output = BTreeMap::from([(good.into(), annual)]);
        rules.buildings.push(other);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        crate::tests::farm_with(
            &rules,
            &mut state,
            vec![crate::tests::level(0, 0, Some("pasture"), 13)],
        );
        let place = &mut state.places[0];
        place.buildings.truncate(1);
        place.buildings[0].herds.fill(0);
        let mut producer = place.buildings[0].clone();
        producer.kind = "other".into();
        producer.method_levels.truncate(4);
        producer.production_carries.truncate(4);
        producer.method_suitability.truncate(4);
        producer.herds.clear();
        producer.herd_birth_carries.clear();
        producer.herd_death_carries.clear();
        producer.herd_product_carries.clear();
        producer.herd_grazing_sums.clear();
        place.buildings.push(producer);
        for pop in &mut place.pops {
            pop.workers = 0;
            pop.dependents = 0;
        }
        (rules, state.places.remove(0))
    }

    #[test]
    fn candidate_cache_distinguishes_record_order_and_upkeep_baselines() {
        let (rules, place) = fixture(100, "oats");
        let building = &place.buildings[0];
        let mut other = building.clone();
        let mut second = other.level_records[0].clone();
        second.method = 1;
        second.number = 1;
        other.level_records.push(second);
        let count = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap()
            .methods
            .len();
        let original = candidate_key(&other, count, &[], 0, &[]);
        other.level_records.reverse();
        assert_ne!(original, candidate_key(&other, count, &[], 0, &[]));
        other.level_records.reverse();
        other.level_records[0].upkeep_year.insert(
            "tools".into(),
            super::super::upkeep::YearToDate {
                worker_days_micro: 1,
                scheduled_milli: 1,
            },
        );
        assert_ne!(original, candidate_key(&other, count, &[], 0, &[]));
    }

    #[test]
    fn look_month_output_follows_exact_projected_staffing() {
        let (mut rules, place) = fixture(100, "oats");
        let farm = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .unwrap();
        farm.methods[0].annual_output = BTreeMap::from([("oats".into(), 1000)]);
        farm.methods[0].resource = "none".into();
        farm.methods[0].suitability = "none".into();
        farm.methods[0].made_by.clear();
        rules
            .seasons
            .insert("grain".into(), vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let def = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let building = &place.buildings[0];
        let pools =
            building_job_pools(def, &super::super::working_method_levels(building).unwrap())
                .unwrap();
        let full = pools
            .iter()
            .map(|pool| num_rational::BigRational::from_integer(pool.places.into()))
            .collect::<Vec<_>>();
        let half = full
            .iter()
            .map(|amount| amount / num_bigint::BigInt::from(2))
            .collect::<Vec<_>>();
        let oats = rules
            .goods
            .iter()
            .position(|good| good.id == "oats")
            .unwrap();
        let evaluate = |staff| {
            look_month_output(
                &rules,
                &place,
                def,
                &building.level_records[0],
                &pools,
                staff,
                1000,
                1,
                1000,
                13,
            )
            .unwrap()
        };
        assert_eq!(evaluate(&full)[oats], Fraction::integer(1000));
        assert_eq!(evaluate(&half)[oats], Fraction::integer(500));
    }

    #[test]
    fn look_projection_charges_one_tool_opening_across_months() {
        let (rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        place.buildings[0].stock.fill(0);
        place.buildings[0].recipe_state.pantry_milli.clear();
        place.buildings[0].stock[wood] = 1;
        let mut opened = place.buildings[0].clone();
        opened.stock[wood] = 0;
        opened
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 1000);
        let pools = building_job_pools(def, &super::super::working_method_levels(&opened).unwrap())
            .unwrap();
        let staffed = pools
            .iter()
            .map(|pool| num_rational::BigRational::from_integer(pool.places.into()))
            .collect::<Vec<_>>();
        let reserved = vec![0; rules.goods.len()];
        let context = LookUpkeep {
            place: &place,
            quality: 1000,
            reserved: &reserved,
        };
        let stock = joint_projection_with_upkeep(
            &rules,
            &place.buildings[0],
            def,
            &pools,
            &staffed,
            1000,
            768,
            1,
            &place.prices_milli,
            Some(&context),
        )
        .unwrap();
        let pantry = joint_projection_with_upkeep(
            &rules,
            &opened,
            def,
            &pools,
            &staffed,
            1000,
            768,
            1,
            &place.prices_milli,
            Some(&context),
        )
        .unwrap();
        assert_eq!(
            stock.debit.saturating_sub(&pantry.debit),
            Fraction::integer(u128::from(place.prices_milli[wood]))
        );
        assert_eq!(stock.lost_mature, pantry.lost_mature);
    }

    #[test]
    fn december_upkeep_loss_uses_decembers_growing_level_maturity() {
        let (mut rules, mut place) = fixture(1200, "oats");
        rules
            .seasons
            .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]);
        let oats = crate::tests::good_at(&rules, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let building = &mut place.buildings[0];
        building.level_records[0].paydays = 1;
        building.stock.fill(0);
        building.recipe_state.pantry_milli.clear();
        let pools =
            building_job_pools(def, &super::super::working_method_levels(building).unwrap())
                .unwrap();
        let staffed = pools
            .iter()
            .map(|pool| num_rational::BigRational::from_integer(pool.places.into()))
            .collect::<Vec<_>>();
        let reserved = vec![0; rules.goods.len()];
        let context = LookUpkeep {
            place: &place,
            quality: 1000,
            reserved: &reserved,
        };
        let projection = joint_projection_with_upkeep(
            &rules,
            &place.buildings[0],
            def,
            &pools,
            &staffed,
            1000,
            768,
            12,
            &place.prices_milli,
            Some(&context),
        )
        .unwrap();
        assert_ne!(projection.lost_mature[oats], Fraction::integer(0));
        assert_eq!(
            projection.lost_ramped[oats].mul(&Fraction::integer(12)),
            projection.lost_mature[oats]
        );
    }

    /// The look's upkeep loss counts the by-products with the rest of a level's output (review 5 of CK-495): a tool-short winter level
    /// loses its faggots and, at the harvest, its straw in the proportion its grain loses, and a level whose tools are supplied loses none.
    #[test]
    fn the_look_charges_an_upkeep_shortage_to_the_brushwood_and_the_straw() {
        let (mut rules, mut place) = fixture(1200, "oats");
        rules
            .seasons
            .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]);
        let (oats, straw, brushwood, hardwood, hemp) = (
            crate::tests::good_at(&rules, "oats"),
            crate::tests::good_at(&rules, "straw"),
            crate::tests::good_at(&rules, "brushwood"),
            crate::tests::good_at(&rules, "hardwood"),
            crate::tests::good_at(&rules, "hemp"),
        );
        let def = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let building = &mut place.buildings[0];
        building.recipe_state.pantry_milli.clear();
        let pools =
            building_job_pools(def, &super::super::working_method_levels(building).unwrap())
                .unwrap();
        let staffed = pools
            .iter()
            .map(|pool| num_rational::BigRational::from_integer(pool.places.into()))
            .collect::<Vec<_>>();
        let reserved = vec![0; rules.goods.len()];
        let project = |place: &PlaceState| {
            let context = LookUpkeep {
                place,
                quality: 1000,
                reserved: &reserved,
            };
            joint_projection_with_upkeep(
                &rules,
                &place.buildings[0],
                def,
                &pools,
                &staffed,
                1000,
                768,
                12,
                &place.prices_milli,
                Some(&context),
            )
            .unwrap()
        };
        // Unsupplied tools: the level loses grain, straw and faggots alike.
        place.buildings[0].stock.fill(0);
        let short = project(&place);
        assert_ne!(short.lost_mature[oats], Fraction::integer(0));
        assert_ne!(short.lost_mature[brushwood], Fraction::integer(0));
        // The straw lost is the weight of the oats and the barley lost, at one and a half, in trusses of 25 kg.
        let barley = crate::tests::good_at(&rules, "barley");
        let truss = |grain: usize| {
            Fraction::ratio(
                u128::from(rules.goods[grain].weight_g) * 1500,
                1000 * u128::from(rules.goods[straw].weight_g),
            )
        };
        assert_eq!(
            short.lost_mature[straw],
            short.lost_mature[oats]
                .mul(&truss(oats))
                .add(&short.lost_mature[barley].mul(&truss(barley)))
        );
        // Supplied tools: nothing is lost of any of them.
        place.buildings[0].stock[hardwood] = 10_000;
        place.buildings[0].stock[hemp] = 10_000;
        let full = project(&place);
        assert_eq!(full.lost_mature[brushwood], Fraction::integer(0));
        assert_eq!(full.lost_mature[straw], Fraction::integer(0));
        assert_eq!(full.lost_mature[oats], Fraction::integer(0));
    }

    /// A tool-short winter shore level on the look path (review 5 of CK-495): its 70 faggots a year are 17.5 a winter month at full
    /// staffing, and the look's loss is the share of that its upkeep factor takes: the look values less than the nominal 17.5.
    #[test]
    fn the_look_values_a_tool_short_winter_shore_level_below_its_nominal_driftwood() {
        let (rules, mut place) = fixture(100, "oats");
        let brushwood = crate::tests::good_at(&rules, "brushwood");
        let def = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let shore = def
            .methods
            .iter()
            .position(|method| method.id == "shore_gathering")
            .unwrap();
        let building = &mut place.buildings[0];
        building.level_records[0].method = u32::try_from(shore).unwrap();
        building.level_records[0].ground = None;
        building.level_records[0].unpaid_work.clear();
        building.method_levels = vec![0; def.methods.len()];
        building.method_levels[shore] = 1;
        building.stock.fill(0);
        building.recipe_state.pantry_milli.clear();
        let pools =
            building_job_pools(def, &super::super::working_method_levels(building).unwrap())
                .unwrap();
        let staffed = pools
            .iter()
            .map(|pool| num_rational::BigRational::from_integer(pool.places.into()))
            .collect::<Vec<_>>();
        let nominal = look_month_output(
            &rules,
            &place,
            def,
            &place.buildings[0].level_records[0],
            &pools,
            &staffed,
            1000,
            1,
            1000,
            13,
        )
        .unwrap();
        assert_eq!(
            nominal[brushwood],
            Fraction::ratio(35, 2),
            "17.5 a winter month"
        );
        let reserved = vec![0; rules.goods.len()];
        let context = LookUpkeep {
            place: &place,
            quality: 1000,
            reserved: &reserved,
        };
        let projection = joint_projection_with_upkeep(
            &rules,
            &place.buildings[0],
            def,
            &pools,
            &staffed,
            1000,
            768,
            1,
            &place.prices_milli,
            Some(&context),
        )
        .unwrap();
        let lost = &projection.lost_mature[brushwood];
        assert_ne!(*lost, Fraction::integer(0), "the shortage costs faggots");
        // The shortage takes part of the year's 70, never more.
        assert!(lost.cmp(&Fraction::integer(70)) == Ordering::Less);
    }

    #[test]
    fn january_look_starts_a_new_upkeep_schedule() {
        let (mut rules, mut place) = fixture(100, "oats");
        rules
            .seasons
            .insert("grain".into(), vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let def = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        place.buildings[0].stock.fill(0);
        place.buildings[0].recipe_state.pantry_milli.clear();
        place.buildings[0]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 85);
        place.buildings[0].level_records[0].upkeep_year.insert(
            "tools".into(),
            super::super::upkeep::YearToDate {
                worker_days_micro: 3_660_000_000,
                scheduled_milli: 1000,
            },
        );
        let mut reset = place.buildings[0].clone();
        reset.level_records[0].upkeep_year.clear();
        let pools =
            building_job_pools(def, &super::super::working_method_levels(&reset).unwrap()).unwrap();
        let staffed = pools
            .iter()
            .map(|pool| num_rational::BigRational::from_integer(pool.places.into()))
            .collect::<Vec<_>>();
        let reserved = vec![0; rules.goods.len()];
        let context = LookUpkeep {
            place: &place,
            quality: 1000,
            reserved: &reserved,
        };
        let evaluate = |building: &BuildingState| {
            joint_projection_with_upkeep(
                &rules,
                building,
                def,
                &pools,
                &staffed,
                1000,
                769,
                1,
                &place.prices_milli,
                Some(&context),
            )
            .unwrap()
        };
        let from_old = evaluate(&place.buildings[0]);
        let from_reset = evaluate(&reset);
        assert_eq!(from_old.lost_mature, from_reset.lost_mature);
        assert_eq!(from_old.debit, from_reset.debit);
    }

    #[test]
    fn business_forecast_charges_a_new_tool_once_across_months() {
        let (rules, mut place) = fixture(100, "oats");
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        place.buildings[0].stock.fill(0);
        place.buildings[0].recipe_state.pantry_milli.clear();
        place.buildings[0].stock[wood] = 1;
        let mut opened = place.buildings[0].clone();
        opened.stock[wood] = 0;
        opened
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 1000);
        let date = Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        };
        let from_stock =
            business_value_at(&rules, &place, &place.buildings[0], 0, 1000, date).unwrap();
        let from_pantry = business_value_at(&rules, &place, &opened, 0, 1000, date).unwrap();
        assert_eq!(
            from_pantry - from_stock,
            rules.goods[wood].base_price * 1000
        );
    }

    #[test]
    fn monthly_forecast_charges_an_opened_tool_once_at_its_price() {
        let (rules, mut unopened) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        unopened.buildings[0].stock.fill(0);
        unopened.buildings[0].recipe_state.pantry_milli.clear();
        unopened.buildings[0].stock[wood] = 1;
        let mut open = unopened.clone();
        open.buildings[0].stock[wood] = 0;
        open.buildings[0]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 1000);
        let from_stock = monthly_forecast_values(&rules, &unopened, 0, def, 1, 31, 1000).unwrap();
        let from_pantry = monthly_forecast_values(&rules, &open, 0, def, 1, 31, 1000).unwrap();
        assert_eq!(
            from_pantry[0].clone() - &from_stock[0],
            num_rational::BigRational::from_integer(unopened.prices_milli[wood].into())
        );
    }

    #[test]
    fn paid_share_uses_pooled_owners_and_charges_missing_labour() {
        let (rules, mut place) = fixture(100, "oats");
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        let job = &def.methods[0].jobs[0];
        let building = &mut place.buildings[0];
        for entry in &mut building.employment {
            *entry = super::super::Employment::default();
        }
        building.employment[0].jobs.insert(job.id.clone(), 1);
        building.employment[1].jobs.insert(job.id.clone(), 1);
        assert_eq!(
            paid_share(&place.pops, building, job, &[1000, 0, 0]),
            Fraction::ratio(1, 2)
        );
        for entry in &mut building.employment {
            *entry = super::super::Employment::default();
        }
        assert_eq!(
            paid_share(&place.pops, building, job, &[1000, 0, 0]),
            Fraction::integer(1)
        );
        place.pops[0].workers = 1;
        place.pops[0].kind = job.pop_types[0].clone();
        assert_eq!(
            paid_share(&place.pops, building, job, &[1000, 0, 0]),
            Fraction::integer(0)
        );
    }

    fn ranked_transfer_fixture() -> (Rules, PlaceState, BuildingType) {
        let (mut rules, mut place) = fixture(100, "oats");
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].kind = "peasant".into();
        place.pops[1].kind = "peasant".into();
        place.pops[0].workers = 1;
        place.pops[1].workers = 1;
        place.prices_milli.fill(1000);
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        let base = def.methods[0].clone();
        def.methods = [("high", 240_000), ("middle", 120_000), ("low", 1200)]
            .into_iter()
            .map(|(id, output)| {
                let mut method = base.clone();
                method.id = id.into();
                method.jobs = vec![super::super::ProductionJob {
                    activity: 2,
                    sex_max: None,
                    sex_target: None,
                    id: id.into(),
                    places: 1,
                    pop_types: vec!["peasant".into()],
                    wage_weight_pm: 1000,
                    manager: false,
                }];
                method.annual_output = BTreeMap::from([("oats".into(), output)]);
                method.made_by = BTreeMap::from([("oats".into(), id.into())]);
                method
            })
            .collect();
        let def = def.clone();
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = Some(0);
        let record = building.level_records[0].clone();
        building.level_records = (0..3)
            .map(|method| {
                let mut record = record.clone();
                record.number = method;
                record.method = method;
                record
            })
            .collect();
        building.method_levels = vec![1, 1, 1];
        building.levels = 3;
        building.wage_offers = ["high", "middle", "low"]
            .into_iter()
            .map(|id| (id.into(), 1_000_000))
            .collect();
        building
            .employment
            .fill(super::super::Employment::default());
        (rules, place, def)
    }

    #[test]
    fn released_sex_jobs_use_the_frozen_recipe_forecast_for_ranking() {
        use super::super::population::Sex;
        let (rules, mut place, def) = ranked_transfer_fixture();
        place.pops[0].workers = 1;
        let prices = place.prices_milli.clone();
        let mut fresh = place.buildings[0].clone();
        let mut frozen = fresh.clone();
        offer_released(
            &rules,
            &prices,
            &place.pops,
            &mut fresh,
            &def,
            1,
            31,
            1000,
            vec![(0, Sex::Man)],
            None,
            &place.waters,
        )
        .unwrap();
        let forecast = vec![
            num_rational::BigRational::from_integer(0.into()),
            num_rational::BigRational::from_integer(1_000_000_000_000_i64.into()),
            num_rational::BigRational::from_integer(0.into()),
        ];
        offer_released(
            &rules,
            &prices,
            &place.pops,
            &mut frozen,
            &def,
            1,
            31,
            1000,
            vec![(0, Sex::Man)],
            Some(&forecast),
            &place.waters,
        )
        .unwrap();
        assert_eq!(fresh.employment[0].jobs.get("high"), Some(&1));
        assert_eq!(frozen.employment[0].jobs.get("middle"), Some(&1));
    }

    #[test]
    fn placement_moves_the_lowest_ranked_source_first() {
        let (rules, mut place, def) = ranked_transfer_fixture();
        place.buildings[0].employment[0]
            .jobs
            .insert("middle".into(), 1);
        place.buildings[0].employment[1]
            .jobs
            .insert("low".into(), 1);
        for (pop, entry) in place
            .pops
            .iter_mut()
            .zip(&mut place.buildings[0].employment)
        {
            entry.workers = entry.jobs.values().sum();
            pop.employment[0] = entry.clone();
        }
        place_internal(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &def,
            0,
            1,
            1000,
            &[],
        )
        .unwrap();
        assert_eq!(
            place.buildings[0].employment[0].jobs.get("middle"),
            Some(&1)
        );
        assert_eq!(place.buildings[0].employment[1].jobs.get("high"), Some(&1));
    }

    #[test]
    fn placement_keeps_held_workers_and_respects_the_destination_sex_limit() {
        use super::super::{SexCounts, SexShares, population::Sex};
        let (rules, mut place, mut def) = ranked_transfer_fixture();
        def.methods[0].jobs[0].sex_max = Some(SexShares {
            men: 0,
            women: 1000,
        });
        let entry = &mut place.buildings[0].employment[0];
        assert!(entry.add_sex_job("low", Sex::Man, 1));
        assert!(entry.add_sex_job("low", Sex::Woman, 2));
        place.pops[0].workers = 3;
        place.pops[0].employment[0] = entry.clone();
        let held = vec![BTreeMap::from([(
            "low".into(),
            SexCounts { men: 0, women: 1 },
        )])];
        place_internal(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &def,
            0,
            1,
            1000,
            &held,
        )
        .unwrap();
        let entry = &place.buildings[0].employment[0];
        assert_eq!(entry.sex_jobs["high"], SexCounts { men: 0, women: 1 });
        assert_eq!(entry.sex_jobs["middle"], SexCounts { men: 1, women: 0 });
        assert_eq!(entry.sex_jobs["low"], SexCounts { men: 0, women: 1 });
        assert!(entry.sex_totals_valid());
        assert_eq!(place.pops[0].employment[0], *entry);
        let mut invalid = place.buildings[0].clone();
        invalid.employment[0].sex_jobs.clear();
        let pools = building_job_pools(&def, &invalid.method_levels).unwrap();
        let high = pools.iter().find(|pool| pool.job.id == "high").unwrap();
        assert!(transfer_sex(&invalid, "low", high, 0, &[], true).is_err());
    }

    #[test]
    fn switch_settlement_keeps_sex_rosters_and_offers_released_workers_places() {
        use super::super::population::Sex;
        let (rules, mut place, def) = ranked_transfer_fixture();
        assert!(place.buildings[0].employment[0].add_sex_job("low", Sex::Man, 2));
        assert!(place.buildings[0].employment[1].add_sex_job("low", Sex::Woman, 1));
        place.pops[0].workers = 2;
        place.pops[1].workers = 1;
        let when = ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        })
        .unwrap();
        settle_sex_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &mut place.trade,
            &def,
            0,
            &place.id,
            when,
            42,
            1,
            1000,
            None,
            &place.waters,
        )
        .unwrap();
        assert!(
            place.buildings[0]
                .employment
                .iter()
                .all(super::super::Employment::sex_totals_valid)
        );
        assert_eq!(
            place.buildings[0]
                .employment
                .iter()
                .map(|entry| entry.workers)
                .sum::<u64>(),
            3
        );
        assert_eq!(
            place.buildings[0]
                .employment
                .iter()
                .map(|entry| entry.jobs.get("low").copied().unwrap_or(0))
                .sum::<u64>(),
            1
        );
        for (pop, entry) in place.pops.iter().zip(&place.buildings[0].employment) {
            assert_eq!(&pop.employment[0], entry);
        }
    }

    #[test]
    fn switch_settlement_flags_the_newest_held_place_before_a_home_worker() {
        use super::super::{
            away::AwayRow,
            population::Sex,
            trade::{Hands, Job, JobKind},
        };
        let (rules, mut place, mut def) = ranked_transfer_fixture();
        def.methods[2].jobs[0].places = 2;
        assert!(place.buildings[0].employment[0].add_sex_job("low", Sex::Man, 3));
        place.pops[0].workers = 3;
        for started in [10, 20] {
            let row = AwayRow {
                building: Some(0),
                job: Some("low".into()),
                sex: Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            };
            place.trade.jobs.push(Job {
                number: started,
                pop: 0,
                kind: JobKind::Held { origin: vec![] },
                made: started,
                need_goods: vec![],
                need_animals: vec![],
                stock: vec![],
                animals: vec![],
                fleece: BTreeMap::new(),
                hands: Some(Hands {
                    pop: 0,
                    count: 1,
                    by_building: vec![(0, 1)],
                    rows: vec![row],
                    started,
                    done: 100,
                    paid: vec![],
                }),
                given_up: None,
            });
        }
        let when = ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        })
        .unwrap();
        settle_sex_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &mut place.trade,
            &def,
            0,
            &place.id,
            when,
            42,
            1,
            1000,
            None,
            &place.waters,
        )
        .unwrap();
        assert_eq!(
            place.trade.jobs[0].hands.as_ref().unwrap().rows[0].flagged,
            0
        );
        assert_eq!(
            place.trade.jobs[1].hands.as_ref().unwrap().rows[0].flagged,
            1
        );
        assert_eq!(place.buildings[0].employment[0].sex_jobs["low"].men, 2);
    }

    #[test]
    fn flagged_returns_try_ranked_jobs_with_the_returning_sex() {
        use super::super::{SexShares, away::AwayRow, population::Sex};
        let (mut rules, mut place, _) = ranked_transfer_fixture();
        let farm = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        farm.methods[0].jobs[0].sex_max = Some(SexShares {
            men: 0,
            women: 1000,
        });
        for pop in &mut place.pops {
            pop.employment[0] = super::super::Employment::default();
        }
        let row = |sex, flagged| AwayRow {
            building: Some(0),
            job: Some("low".into()),
            sex,
            count: 1,
            flagged,
            disease: BTreeMap::new(),
            conditions: BTreeMap::new(),
            plague: [1, 0, 0, 0],
        };
        offer_flagged_returns(
            &rules,
            &mut place,
            0,
            &[row(Sex::Man, 1), row(Sex::Woman, 1), row(Sex::Man, 0)],
            1,
            1000,
            ck_sim::GameTime::from_date(Date {
                year: 768,
                month: 1,
                day: 1,
                hour: 12,
            })
            .unwrap()
            .hours(),
        )
        .unwrap();
        let entry = &place.buildings[0].employment[0];
        assert_eq!(entry.sex_jobs["middle"].men, 1);
        assert_eq!(entry.sex_jobs["high"].women, 1);
        assert_eq!(entry.workers, 2);
        assert_eq!(entry, &place.pops[0].employment[0]);
    }

    #[test]
    fn completed_build_offers_its_flagged_hands_another_job() {
        use super::super::{
            away::AwayRow,
            population::Sex,
            trade::{Hands, Job, JobKind},
        };
        let (rules, mut place, _) = ranked_transfer_fixture();
        for pop in &mut place.pops {
            pop.employment[0] = super::super::Employment::default();
        }
        let date = Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 2,
        };
        let now = ck_sim::GameTime::from_date(date).unwrap().hours();
        place.trade.jobs.push(Job {
            number: 1,
            pop: 0,
            kind: JobKind::Build {
                vehicle: 0,
                trip: None,
            },
            made: now - 1,
            need_goods: vec![],
            need_animals: vec![],
            stock: vec![],
            animals: vec![],
            fleece: BTreeMap::new(),
            hands: Some(Hands {
                pop: 0,
                count: 1,
                by_building: vec![(0, 1)],
                rows: vec![AwayRow {
                    building: Some(0),
                    job: Some("low".into()),
                    sex: Sex::Woman,
                    count: 1,
                    flagged: 1,
                    disease: BTreeMap::new(),
                    conditions: BTreeMap::new(),
                    plague: [1, 0, 0, 0],
                }],
                started: now - 1,
                done: now,
                paid: vec![],
            }),
            given_up: None,
        });
        let id = place.id.clone();
        let mut state = super::super::EconomyState {
            contracts: crate::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            waters: super::super::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            places: vec![place],
            trade: super::super::TradeCounters::default(),
        };
        super::super::run_trade_hour_with_quality(
            &rules,
            &mut state,
            date,
            &BTreeMap::from([(id, 1000)]),
        )
        .unwrap();
        let place = &state.places[0];
        assert_eq!(place.buildings[0].employment[0].sex_jobs["high"].women, 1);
        assert_eq!(
            place.pops[0].employment[0],
            place.buildings[0].employment[0]
        );
        assert!(place.trade.jobs.is_empty());
    }

    #[test]
    fn placement_passes_over_a_worker_whose_minimum_exceeds_the_offer() {
        let (rules, mut place, mut def) = ranked_transfer_fixture();
        def.methods[2].jobs[0].places = 2;
        place.pops[0].consumption.necessities_pm = 1000;
        place.pops[0].consumption.food_part_pm = 1000;
        place.pops[1].consumption.necessities_pm = 0;
        place.pops[1].consumption.food_part_pm = 0;
        let minimum = super::super::wages::pop_minimum_wage(
            &rules,
            &place.prices_milli,
            &place.pops[0],
            "peasant",
        )
        .unwrap();
        assert!(minimum > 0);
        place.buildings[0]
            .wage_offers
            .insert("high".into(), minimum - 1);
        for i in 0..2 {
            place.buildings[0].employment[i]
                .jobs
                .insert("low".into(), 1);
            place.buildings[0].employment[i].workers = 1;
            place.pops[i].employment[0] = place.buildings[0].employment[i].clone();
        }
        // Keep the intermediate job full so only the high vacancy can accept a worker.
        def.methods[1].jobs[0].places = 0;
        place_internal(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &def,
            0,
            1,
            1000,
            &[],
        )
        .unwrap();
        assert_eq!(place.buildings[0].employment[0].jobs.get("low"), Some(&1));
        assert_eq!(place.buildings[0].employment[1].jobs.get("high"), Some(&1));
    }

    #[test]
    fn manager_rank_precedes_a_more_profitable_job() {
        let (rules, mut place, mut def) = ranked_transfer_fixture();
        def.methods[1].jobs[0].manager = true;
        place.buildings[0].employment[0]
            .jobs
            .insert("low".into(), 1);
        place.buildings[0].employment[0].workers = 1;
        place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
        let profit = |method: usize| {
            monthly_level_profit(
                &rules,
                &place.pops,
                &place.prices_milli,
                &place.buildings[0],
                &def,
                &place.buildings[0].level_records[method],
                &[1000, 0, 0],
                1,
                1000,
                &place.waters,
            )
            .unwrap()
        };
        assert_eq!(profit(0).cmp(&profit(1)), Ordering::Greater);
        place_internal(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &def,
            0,
            1,
            1000,
            &[],
        )
        .unwrap();
        assert_eq!(
            place.buildings[0].employment[0].jobs.get("middle"),
            Some(&1)
        );
        assert!(!place.buildings[0].employment[0].jobs.contains_key("high"));
    }

    #[test]
    fn released_workers_fill_higher_ranked_jobs_before_lower_ones() {
        let (rules, mut place, mut def) = ranked_transfer_fixture();
        place.pops[1].kind = "labourer".into();
        def.methods[2].jobs[0].pop_types.push("labourer".into());
        def.methods[1].jobs[0].places = 0;
        for i in 0..2 {
            place.buildings[0].employment[i]
                .jobs
                .insert("removed".into(), 1);
            place.buildings[0].employment[i].workers = 1;
            place.pops[i].employment[0] = place.buildings[0].employment[i].clone();
        }
        trim_and_rank_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &def,
            0,
            1,
            1000,
        )
        .unwrap();
        assert_eq!(place.buildings[0].employment[0].jobs.get("high"), Some(&1));
        assert_eq!(place.buildings[0].employment[1].jobs.get("low"), Some(&1));
    }

    #[test]
    fn released_worker_skips_unaffordable_high_rank_for_the_next_job() {
        let (mut rules, mut place) = fixture(100, "oats");
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 1;
        place.pops[0].consumption.necessities_pm = 1000;
        place.pops[0].consumption.food_part_pm = 1000;
        place.pops[0].kind = "peasant".into();
        place.pops[1].workers = 1;
        place.prices_milli.fill(1000);
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        let mut top = def.methods[0].clone();
        top.jobs = vec![super::super::ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "top".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        }];
        top.annual_output = BTreeMap::from([("oats".into(), 240_000_000)]);
        let mut next = top.clone();
        next.jobs[0].id = "next".into();
        next.annual_output.insert("oats".into(), 12);
        def.methods = vec![top, next];
        let def = def.clone();
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = Some(1);
        let mut other = building.level_records[0].clone();
        other.number = 1;
        other.method = 1;
        building.level_records.push(other);
        building.levels = 2;
        building.method_levels = vec![1, 1];
        building.wage_offers = BTreeMap::from([("top".into(), 0), ("next".into(), 1_000_000)]);
        building
            .employment
            .fill(super::super::Employment::default());
        building.employment[0].jobs.insert("old".into(), 1);
        building.employment[0].workers = 1;
        place.pops[0].employment[0] = building.employment[0].clone();
        trim_and_rank_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &def,
            0,
            1,
            1000,
        )
        .unwrap();
        assert_eq!(
            place.buildings[0].employment[0].jobs,
            BTreeMap::from([("next".into(), 1)])
        );
    }

    #[test]
    fn released_farm_owner_can_take_a_new_job_without_abandonment() {
        let (mut rules, mut place) = fixture(100, "oats");
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 1;
        place.pops[0].kind = "peasant".into();
        place.prices_milli.fill(1000);
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.methods.truncate(1);
        def.methods[0].jobs[0].id = "new".into();
        def.methods[0].jobs[0].places = 1;
        def.methods[0].jobs[0].pop_types = vec!["peasant".into()];
        let def = def.clone();
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = None;
        building.method_levels = vec![1];
        building.wage_offers = BTreeMap::from([("new".into(), 1_000_000)]);
        building
            .employment
            .fill(super::super::Employment::default());
        building.employment[0].jobs.insert("old".into(), 1);
        building.employment[0].workers = 1;
        place.pops[0].employment[0] = building.employment[0].clone();
        trim_and_rank_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &def,
            0,
            1,
            1000,
        )
        .unwrap();
        assert_eq!(
            place.buildings[0].employment[0].jobs,
            BTreeMap::from([("new".into(), 1)])
        );
        assert!(!place.buildings[0].abandoned);
        assert_eq!(
            super::super::resolve_owner_shares(&mut place, 0).unwrap()[0],
            1000
        );
    }

    #[test]
    fn placement_freezes_mixed_owner_ranking_without_a_move_back() {
        let (mut rules, mut place) = fixture(100, "oats");
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 1;
        place.pops[1].workers = 2;
        place.pops[0].kind = "peasant".into();
        place.pops[1].kind = "peasant".into();
        place.prices_milli.fill(1000);
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        let mut a = def.methods[0].clone();
        a.jobs = vec![super::super::ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "a".into(),
            places: 2,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        }];
        a.annual_output = BTreeMap::from([("oats".into(), 240_000_000)]);
        let mut b = a.clone();
        b.jobs[0].id = "b".into();
        def.methods = vec![a, b];
        let def = def.clone();
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = Some(1);
        let mut other = building.level_records[0].clone();
        other.number = 1;
        other.method = 1;
        building.level_records.push(other);
        building.method_levels = vec![1, 1];
        building.levels = 2;
        building.wage_offers = BTreeMap::from([("a".into(), 8_000_000), ("b".into(), 8_000_000)]);
        building
            .employment
            .fill(super::super::Employment::default());
        building.employment[0].jobs.insert("a".into(), 1);
        building.employment[0].workers = 1;
        building.employment[1].jobs = BTreeMap::from([("a".into(), 1), ("b".into(), 1)]);
        building.employment[1].workers = 2;
        for (pop, entry) in place.pops.iter_mut().zip(&building.employment) {
            pop.employment[0] = entry.clone();
        }
        for record in &place.buildings[0].level_records {
            assert!(
                monthly_level_profit(
                    &rules,
                    &place.pops,
                    &place.prices_milli,
                    &place.buildings[0],
                    &def,
                    record,
                    &[0, 1000, 0],
                    1,
                    1000,
                    &place.waters,
                )
                .unwrap()
                .positive()
            );
        }
        place_internal(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &def,
            0,
            1,
            1000,
            &[],
        )
        .unwrap();
        assert_eq!(
            place.buildings[0].employment[0].jobs,
            BTreeMap::from([("b".into(), 1)])
        );
        assert_eq!(
            place.buildings[0].employment[1].jobs,
            BTreeMap::from([("a".into(), 1), ("b".into(), 1)])
        );
    }

    #[test]
    fn placement_skips_a_blocked_manager_and_promotes_to_fillable_job() {
        let (mut rules, mut place) = fixture(100, "oats");
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 10;
        place.pops[0].kind = "peasant".into();
        place.prices_milli.fill(1000);
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        let base = def.methods[0].clone();
        let mut manager = base.clone();
        manager.jobs = vec![super::super::ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "manager".into(),
            places: 1,
            pop_types: vec!["noble".into()],
            wage_weight_pm: 1000,
            manager: true,
        }];
        let mut maker = base.clone();
        maker.jobs = vec![super::super::ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "maker".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        }];
        maker.annual_output = BTreeMap::from([("oats".into(), 1000)]);
        let mut low = maker.clone();
        low.jobs[0].id = "low".into();
        low.annual_output.insert("oats".into(), 1);
        def.methods = vec![manager, maker, low];
        let def = def.clone();
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = None;
        let record = building.level_records[0].clone();
        building.level_records = (0..3)
            .map(|method| {
                let mut r = record.clone();
                r.number = method;
                r.method = method;
                r
            })
            .collect();
        building.method_levels = vec![1, 1, 1];
        building.levels = 3;
        building.wage_offers = BTreeMap::from([
            ("manager".into(), 1_000_000),
            ("maker".into(), 1_000_000),
            ("low".into(), 1_000_000),
        ]);
        building
            .employment
            .fill(super::super::Employment::default());
        building.employment[0].jobs.insert("low".into(), 1);
        building.employment[0].workers = 1;
        place.pops[0].employment[0] = building.employment[0].clone();
        place_internal(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            &def,
            0,
            1,
            1000,
            &[],
        )
        .unwrap();
        assert_eq!(place.buildings[0].employment[0].jobs.get("maker"), Some(&1));
        assert!(!place.buildings[0].employment[0].jobs.contains_key("low"));
        assert!(
            !place.buildings[0].employment[0]
                .jobs
                .contains_key("manager")
        );
    }

    #[test]
    fn paused_source_contributes_only_the_live_herd_to_its_own_output() {
        let (rules, mut place) = fixture(100, "oats");
        place.buildings[0].level_records[0].paused = true;
        let building = &place.buildings[0];
        let def = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .unwrap();
        let actual = own_output(
            &rules,
            &place,
            building,
            def,
            &building.level_records[0],
            1,
            1000,
        )
        .unwrap();
        let herd = herd_output(&rules, &place, building, def, &building.herds, None).unwrap();
        assert_eq!(actual, herd);
    }

    #[test]
    fn fully_paused_level_prices_its_occupied_ground_without_spare_land() {
        let (rules, mut place) = fixture(100, "oats");
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.prices_milli.fill(1000);
        let building = &mut place.buildings[0];
        building.herds.fill(0);
        building.level_records[0].paused = true;
        building
            .employment
            .fill(super::super::Employment::default());
        commit_wage_offers(&rules, &mut place, Some(&LandCounts::default()), 1, 1000).unwrap();
        assert!(place.buildings[0].wage_offers["peasant_labour"] > 0);
    }

    #[test]
    fn zero_monthly_profit_keeps_the_previous_pause_state() {
        let (mut rules, mut place) = fixture(100, "oats");
        crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
        crate::fixtures::without_byproducts(&mut rules);
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 1;
        place.pops[1].workers = 1;
        place.prices_milli.fill(1000);
        // Keep the constructed output and wages exactly equal despite tool upkeep.
        let wood = crate::tests::good_at(&rules, "hardwood");
        place.prices_milli[wood] = 0;
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.methods[0].jobs[0].places = 1;
        def.methods[0].annual_output = BTreeMap::from([("oats".into(), 12)]);
        let job = def.methods[0].jobs[0].id.clone();
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = Some(1);
        building.wage_offers = BTreeMap::from([(job.clone(), 1000)]);
        building
            .employment
            .fill(super::super::Employment::default());
        building.employment[0].jobs.insert(job, 1);
        building.employment[0].workers = 1;
        place.pops[0].employment[0] = building.employment[0].clone();
        monthly_pause(&rules, &mut place, 1, 1000).unwrap();
        assert!(!place.buildings[0].level_records[0].paused);
        place.buildings[0].level_records[0].paused = true;
        place.buildings[0]
            .employment
            .fill(super::super::Employment::default());
        place.pops[0].employment[0] = super::super::Employment::default();
        place.buildings[0].paused_owners = BTreeMap::from([(1, 1000)]);
        monthly_pause(&rules, &mut place, 1, 1000).unwrap();
        assert!(place.buildings[0].level_records[0].paused);
    }

    #[test]
    fn one_sea_cell_allows_several_sea_levels_but_no_pond_level() {
        let (rules, place) = fixture(100, "oats");
        let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let sea = farm.methods.iter().find(|m| m.id == "sea_fishing").unwrap();
        let pond = farm
            .methods
            .iter()
            .find(|m| m.id == "pond_fishing")
            .unwrap();
        let land = LandCounts {
            sea: 1,
            ..LandCounts::default()
        };
        let usage = Usage::new(&rules, &place).unwrap();
        assert_eq!(
            capacity_grounds(&rules, farm, &land, &usage, &[], sea, 2),
            vec![None, None]
        );
        assert!(capacity_grounds(&rules, farm, &land, &usage, &[], pond, 1).is_empty());
    }

    #[test]
    fn fishing_offer_uses_unconditional_local_catch_expectations() {
        let (rules, place) = fixture(100, "oats");
        let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let sea = farm.methods.iter().find(|m| m.id == "sea_fishing").unwrap();
        let prices = vec![1; rules.goods.len()];
        let mut waters = place.waters.clone();
        waters.rough_pm[6] = 100;
        let forecast =
            monthly_level_value(&rules, farm, &prices, sea, None, 7, 1000, &waters).unwrap();
        assert_eq!(forecast, Fraction::integer(860));
        waters.abundance_pm = 1500;
        let abundant =
            monthly_level_value(&rules, farm, &prices, sea, None, 7, 1000, &waters).unwrap();
        assert_eq!(abundant, Fraction::integer(1010));
    }

    #[test]
    fn a_paused_sea_level_cannot_reopen_after_losing_access() {
        let (rules, mut place) = fixture(100, "oats");
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.prices_milli.fill(1000);
        place.pops[1].workers = 1;
        let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let sea = farm
            .methods
            .iter()
            .position(|m| m.id == "sea_fishing")
            .unwrap();
        let building = &mut place.buildings[0];
        building.level_records[0].method = u32::try_from(sea).unwrap();
        building.level_records[0].ground = None;
        building.level_records[0].paused = true;
        building.level_records[0].unpaid_work.clear();
        building.method_levels.fill(0);
        building.method_levels[sea] = 1;
        building
            .employment
            .iter_mut()
            .for_each(|entry| *entry = super::super::Employment::default());
        for pop in &mut place.pops {
            pop.employment[0] = super::super::Employment::default();
        }
        building.wage_offers.insert("peasant_labour".into(), 0);
        building.heir = Some(1);
        building.paused_owners = BTreeMap::from([(1, 1000)]);
        let no_sea = LandCounts::default();
        monthly_pause_seeded(
            &rules,
            &mut place,
            Date {
                year: 768,
                month: 7,
                day: 1,
                hour: 12,
            },
            1000,
            0,
            None,
            Some(&no_sea),
        )
        .unwrap();
        assert!(place.buildings[0].level_records[0].paused);
        let sea_land = LandCounts {
            sea: 1,
            ..LandCounts::default()
        };
        monthly_pause_seeded(
            &rules,
            &mut place,
            Date {
                year: 768,
                month: 7,
                day: 1,
                hour: 12,
            },
            1000,
            0,
            None,
            Some(&sea_land),
        )
        .unwrap();
        assert!(!place.buildings[0].level_records[0].paused);
    }

    #[test]
    fn pause_and_reopening_rescale_carry_of_the_working_level() {
        let (mut rules, mut place) = fixture(100, "oats");
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 2;
        place.pops[1].workers = 1;
        place.prices_milli.fill(1000);
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        let mut low = def.methods[0].clone();
        low.jobs[0].places = 1;
        low.annual_output = BTreeMap::from([("oats".into(), 12)]);
        let mut high = low.clone();
        high.annual_output.insert("oats".into(), 240_000_000);
        def.methods = vec![low, high];
        let def = def.clone();
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = Some(1);
        let mut second = building.level_records[0].clone();
        second.number = 1;
        second.method = 1;
        building.level_records.push(second);
        building.method_levels = vec![1, 1];
        building.levels = 2;
        building.production_carries = vec![vec![0; rules.goods.len()]; 2];
        let oats = crate::tests::good_at(&rules, "oats");
        building.production_carries[1][oats] = 10_000;
        let job = def.methods[0].jobs[0].id.clone();
        building.wage_offers = BTreeMap::from([(job.clone(), 1_000_000)]);
        building
            .employment
            .fill(super::super::Employment::default());
        building.employment[0].jobs.insert(job, 2);
        building.employment[0].workers = 2;
        place.pops[0].employment[0] = building.employment[0].clone();
        monthly_pause(&rules, &mut place, 1, 1000).unwrap();
        assert!(place.buildings[0].level_records[0].paused);
        assert!(!place.buildings[0].level_records[1].paused);
        assert_eq!(place.buildings[0].production_carries[1][oats], 5000);
        place.buildings[0]
            .wage_offers
            .values_mut()
            .for_each(|offer| *offer = 0);
        monthly_pause(&rules, &mut place, 1, 1000).unwrap();
        assert!(!place.buildings[0].level_records[0].paused);
        assert_eq!(place.buildings[0].production_carries[1][oats], 10_000);
    }

    #[test]
    fn monthly_pause_and_reopening_keep_farm_owner_until_new_hire() {
        let (rules, mut place) = fixture(100, "oats");
        place.prices_milli.fill(1000);
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 10;
        place.pops[1].workers = 1;
        let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let job = def.methods[0].jobs[0].id.clone();
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = Some(1);
        building.wage_offers = building_job_pools(def, &vec![1; def.methods.len()])
            .unwrap()
            .into_iter()
            .map(|pool| (pool.job.id, u64::MAX / 100))
            .collect();
        building
            .employment
            .fill(super::super::Employment::default());
        building.employment[0].jobs.insert(job, 1);
        building.employment[0].workers = 1;
        *building.level_records[0]
            .unpaid_work
            .values_mut()
            .next()
            .unwrap() = Big::new(42);
        place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
        monthly_pause(&rules, &mut place, 1, 1000).unwrap();
        assert!(place.buildings[0].level_records[0].paused);
        assert_eq!(
            place.buildings[0].paused_owners,
            BTreeMap::from([(1, 1000)])
        );
        assert_eq!(place.buildings[0].employment[0].workers, 0);
        assert!(
            place.buildings[0].level_records[0]
                .unpaid_work
                .values()
                .all(|v| *v == Big::default())
        );
        place.buildings[0]
            .wage_offers
            .values_mut()
            .for_each(|offer| *offer = 0);
        monthly_pause(&rules, &mut place, 1, 1000).unwrap();
        assert!(!place.buildings[0].level_records[0].paused);
        assert_eq!(place.buildings[0].level_records[0].paydays, 13);
        assert_eq!(
            place.buildings[0].paused_owners,
            BTreeMap::from([(1, 1000)])
        );
    }

    #[test]
    fn growing_field_restores_saved_maturity_only_for_a_pause_shorter_than_a_year() {
        for (saved, reopen_year, reopen_month, expected) in [
            (13, 768, 8, 13),
            (5, 768, 8, 5),
            (13, 769, 4, 13),
            (13, 769, 5, 0),
            (5, 769, 6, 0),
        ] {
            let (rules, mut place) = fixture(100, "oats");
            place.prices_milli.fill(1000);
            place.buildings.truncate(1);
            for pop in &mut place.pops {
                pop.employment.truncate(1);
            }
            place.pops[0].workers = 10;
            place.pops[1].workers = 1;
            let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
            let job = def.methods[0].jobs[0].id.clone();
            let building = &mut place.buildings[0];
            building.abandoned = false;
            building.heir = Some(1);
            building.level_records[0].paydays = saved;
            building.wage_offers = building_job_pools(def, &vec![1; def.methods.len()])
                .unwrap()
                .into_iter()
                .map(|p| (p.job.id, u64::MAX / 100))
                .collect();
            building
                .employment
                .fill(super::super::Employment::default());
            building.employment[0].jobs.insert(job, 1);
            building.employment[0].workers = 1;
            place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
            let pause_date = Date {
                year: 768,
                month: 5,
                day: 1,
                hour: 12,
            };
            monthly_pause_seeded(&rules, &mut place, pause_date, 1000, 0, None, None).unwrap();
            let record = &place.buildings[0].level_records[0];
            assert!(record.paused);
            assert_eq!(record.paydays_at_pause, Some(saved));
            assert_eq!(record.paused_month, Some((768, 5)));
            assert!(record.unpaid_work.values().all(|v| *v == Big::default()));
            let mut state = crate::tests::shipped_production_fixture(&rules);
            state.places = vec![place];
            assert!(super::super::validate_switch_years(&state, 768, 4).is_err());
            assert!(super::super::validate_switch_years(&state, 768, 5).is_ok());
            let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
            let mut corrupt = state.places[0].buildings[0].clone();
            corrupt.level_records[0].paused_month = None;
            assert!(super::super::check_level_records(&rules, def, &corrupt, "farm").is_err());
            let mut restored =
                super::super::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
            super::super::rehydrate_market_prices(&rules, &mut restored).unwrap();
            let mut place = restored.places.into_iter().next().unwrap();
            assert_eq!(
                place.buildings[0].level_records[0].paused_month,
                Some((768, 5))
            );
            assert_eq!(
                place.buildings[0].level_records[0].paydays_at_pause,
                Some(saved)
            );
            place.buildings[0]
                .wage_offers
                .values_mut()
                .for_each(|offer| *offer = 0);
            let date = Date {
                year: reopen_year,
                month: reopen_month,
                day: 1,
                hour: 12,
            };
            monthly_pause_seeded(&rules, &mut place, date, 1000, 0, None, None).unwrap();
            let record = &place.buildings[0].level_records[0];
            assert!(!record.paused);
            assert_eq!(record.paydays, expected);
            assert_eq!(record.paydays_at_pause, None);
            assert_eq!(record.paused_month, None);
        }
    }

    #[test]
    fn marginal_crop_reopens_before_harvest_at_its_previous_maturity() {
        let (mut rules, mut place) = fixture(100, "oats");
        crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
        crate::fixtures::without_byproducts(&mut rules);
        rules
            .buildings
            .retain(|definition| definition.id != "other");
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 1;
        place.pops[1].workers = 1;
        place.prices_milli.fill(1000);
        let def = rules.buildings.iter_mut().find(|d| d.id == "farm").unwrap();
        def.methods[0].jobs[0].places = 1;
        def.methods[0].annual_output = BTreeMap::from([("oats".into(), 1200)]);
        let job = def.methods[0].jobs[0].id.clone();
        rules
            .seasons
            .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0]);
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = Some(1);
        building.wage_offers = BTreeMap::from([(job.clone(), 100_001)]);
        building
            .employment
            .fill(super::super::Employment::default());
        building.employment[0].jobs.insert(job.clone(), 1);
        building.employment[0].workers = 1;
        *building.level_records[0]
            .unpaid_work
            .get_mut("oats")
            .unwrap() = Big::new(42);
        place.pops[0].employment[0] = building.employment[0].clone();
        let may = Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        };
        monthly_pause_seeded(&rules, &mut place, may, 1000, 0, None, None).unwrap();
        assert!(place.buildings[0].level_records[0].paused);
        assert_eq!(
            place.buildings[0].level_records[0].unpaid_work["oats"],
            Big::default()
        );
        place.buildings[0].wage_offers.insert(job.clone(), 0);
        let august = Date {
            year: 768,
            month: 8,
            day: 1,
            hour: 12,
        };
        monthly_pause_seeded(&rules, &mut place, august, 1000, 0, None, None).unwrap();
        assert!(!place.buildings[0].level_records[0].paused);
        assert_eq!(place.buildings[0].level_records[0].paydays, 13);
        place.buildings[0].employment[0].jobs.insert(job, 1);
        place.buildings[0].employment[0].workers = 1;
        place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
        let mut state = crate::tests::shipped_production_fixture(&rules);
        state.places = vec![place];
        let mut reset = state.clone();
        reset.places[0].buildings[0].level_records[0].paydays = 0;
        let september = Date {
            year: 768,
            month: 9,
            day: 1,
            hour: 12,
        };
        let oats = crate::tests::good_at(&rules, "oats");
        let mature = super::super::run_monthly_production(&rules, &mut state, september).unwrap();
        let immature = super::super::run_monthly_production(&rules, &mut reset, september).unwrap();
        assert_eq!(mature.produced[oats], 1200, "full mature harvest");
        assert_eq!(immature.produced[oats], 0, "old reset loses the harvest");
    }

    fn capacity_review_fixture() -> (Rules, PlaceState, LandCounts, Vec<u64>) {
        let (mut rules, mut place) = fixture(100, "oats");
        for good in &mut rules.goods {
            good.hunger_centi = 0;
            good.niceties_centi = 0;
            good.luxuries_centi = 0;
        }
        for pop_type in &mut rules.pop_types {
            pop_type.fuel_need_milli_day = 0;
        }
        let def = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        def.methods.truncate(2);
        let job = crate::ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "maker".into(),
            places: 5,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        };
        def.methods[0].jobs = vec![job];
        def.methods[0].annual_output = BTreeMap::from([("oats".into(), 0)]);
        def.methods[0].made_by = BTreeMap::from([("oats".into(), "maker".into())]);
        def.methods[0].grows = false;
        def.methods[1] = def.methods[0].clone();
        def.methods[1].id = "processor".into();
        def.methods[1].resource = "none".into();
        def.methods[1].size_units = 1;
        def.methods[1].jobs[0].places = 1;
        def.methods[1].annual_output.insert("oats".into(), 10);
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.kind = "peasant".into();
            pop.workers = 0;
            pop.employment = vec![crate::Employment::default()];
        }
        place.pops[0].workers = 5;
        let entry = crate::Employment {
            sex_jobs: BTreeMap::new(),
            workers: 5,
            jobs: BTreeMap::from([("maker".into(), 5)]),
        };
        place.pops[0].employment[0] = entry.clone();
        let building = &mut place.buildings[0];
        building.levels = 1;
        building.units = 5;
        building.method_levels = vec![1, 0];
        building.level_records.truncate(1);
        building.level_records[0].unpaid_work = BTreeMap::from([("oats".into(), Big::default())]);
        building.employment = vec![crate::Employment::default(); place.pops.len()];
        building.employment[0] = entry;
        building.production_carries.truncate(2);
        building.method_suitability.truncate(2);
        building.herds.fill(0);
        let land = LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 20)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 20_000)]),
            fertile_cells: 20,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 20)]),
            sea: 0,
            ..Default::default()
        };
        let prices = vec![1; rules.goods.len()];
        (rules, place, land, prices)
    }

    #[test]
    fn the_decision_readers_value_a_methods_byproducts_with_its_output() {
        let (mut rules, place, land, mut prices) = capacity_review_fixture();
        let brushwood = crate::tests::good_at(&rules, "brushwood");
        let straw = crate::tests::good_at(&rules, "straw");
        let oats = crate::tests::good_at(&rules, "oats");
        prices[brushwood] = 2;
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.methods[0].annual_output.insert("oats".into(), 1200);
        def.methods[0].byproducts = BTreeMap::from([("brushwood".into(), 12_000)]);
        def.methods[0]
            .made_by
            .insert("brushwood".into(), "maker".into());
        def.methods[0].weight_byproducts = vec![crate::WeightByproduct {
            good: "straw".into(),
            from: vec!["oats".into()],
            ratio_pm: 1500,
        }];
        let def = def.clone();
        let values = output(
            &rules,
            &place,
            &place.buildings[0],
            &def,
            &def.methods[0],
            Some("pasture"),
            13,
            1,
            1000,
            true,
            None,
        )
        .unwrap();
        // Five workers in five places on a method of one level: the fixed 12,000 a year in the winter months the season gives it.
        assert_eq!(values[brushwood], Fraction::integer(12_000));
        // The straw is the weight of the oats at the ratio, in trusses of 25 kg: 14.5 kg a bushel at one and a half.
        let weight = u128::from(rules.goods[oats].weight_g);
        assert_eq!(
            values[straw],
            values[oats].mul(&Fraction::ratio(
                weight * 1500,
                1000 * u128::from(rules.goods[straw].weight_g)
            ))
        );
        assert!(values[straw].cmp(&Fraction::integer(0)) == Ordering::Greater);
        // The look weighs the value of staying on the method against the value of switching: with the faggots the level's own method is
        // worth more than the processor's ten bushels, and without them it is worth nothing and the level moves.
        rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap()
            .methods[0]
            .annual_output
            .insert("oats".into(), 0);
        let orders = BTreeMap::from([("oats".into(), 100_000), ("brushwood".into(), 100_000)]);
        let weighed = |rules: &Rules| {
            let look =
                test_look_in_year(rules, &place, &land, 0, 1, Some(768), &prices, &orders).unwrap();
            let entry = look
                .moves
                .iter()
                .find(|entry| entry.method == 1 && entry.level == 0)
                .unwrap();
            (entry.staying.clone(), entry.switching.clone())
        };
        let (staying, switching) = weighed(&rules);
        assert!(staying.cmp(&switching) == Ordering::Greater);
        assert!(staying.cmp(&Fraction::integer(12_000)) != Ordering::Less);
        let mut bare = rules.clone();
        let farm = bare
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        farm.methods[0].byproducts.clear();
        farm.methods[0].weight_byproducts.clear();
        let (staying, switching) = weighed(&bare);
        assert!(staying.cmp(&Fraction::integer(12_000)) == Ordering::Less);
        assert!(switching.cmp(&staying) == Ordering::Greater);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "One fixture is read three ways: wages, the pause and the estate value."
    )]
    fn the_wage_pause_and_business_readers_value_a_methods_byproducts() {
        let (mut rules, mut place, _land, mut prices) = capacity_review_fixture();
        let (brushwood, straw, oats) = (
            crate::tests::good_at(&rules, "brushwood"),
            crate::tests::good_at(&rules, "straw"),
            crate::tests::good_at(&rules, "oats"),
        );
        prices[brushwood] = 2;
        prices[straw] = 4;
        prices[oats] = 1;
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.methods[0].annual_output.insert("oats".into(), 1200);
        def.methods[0].byproducts = BTreeMap::from([("brushwood".into(), 12_000)]);
        def.methods[0]
            .made_by
            .insert("brushwood".into(), "maker".into());
        def.methods[0].weight_byproducts = vec![crate::WeightByproduct {
            good: "straw".into(),
            from: vec!["oats".into()],
            ratio_pm: 1500,
        }];
        let mut bare = rules.clone();
        let farm = bare
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        farm.methods[0].byproducts.clear();
        farm.methods[0].weight_byproducts.clear();
        farm.methods[0].made_by.remove("brushwood");
        let value = |rules: &Rules, month: u8| {
            let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
            monthly_level_value(
                rules,
                def,
                &prices,
                &def.methods[0],
                Some("pasture"),
                month,
                1000,
                &place.waters,
            )
            .unwrap()
        };
        // In the cutting months the faggots are worth their season share of 12,000 at the price of 2: a quarter, 6,000.
        let gain = value(&rules, 1).sub(&value(&bare, 1)).unwrap();
        assert_eq!(gain, Fraction::integer(6000));
        // At the harvest the straw is worth the weight of the oats at the ratio, in trusses, at its price.
        let oats_value = value(&bare, 9);
        assert!(oats_value.cmp(&Fraction::integer(0)) == Ordering::Greater);
        let ratio = Fraction::ratio(
            u128::from(rules.goods[oats].weight_g) * 1500,
            1000 * u128::from(rules.goods[straw].weight_g),
        );
        let harvest = value(&rules, 9).sub(&value(&bare, 9)).unwrap();
        assert_eq!(harvest, oats_value.mul(&ratio).mul(&Fraction::integer(4)));

        // The wage and pause reader: a level whose faggots outweigh its wage in the cutting months is not at a loss with them and is
        // without them.
        for building in &mut place.buildings {
            building.wage_offers.insert("maker".into(), 800);
        }
        let profit = |rules: &Rules| {
            let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
            let building = &place.buildings[0];
            monthly_level_profit(
                rules,
                &place.pops,
                &prices,
                building,
                def,
                &building.level_records[0],
                &[1000, 0, 0],
                1,
                1000,
                &place.waters,
            )
            .unwrap()
        };
        assert!(profit(&rules).positive());
        assert!(!profit(&bare).positive());

        // The estate value counts them at base prices over a mature year.
        let date = Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        };
        let building = &place.buildings[0];
        let with = business_value_at(&rules, &place, building, 0, 1000, date).unwrap();
        let without = business_value_at(&bare, &place, building, 0, 1000, date).unwrap();
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        let units = method_units(
            &rules,
            def,
            &def.methods[0],
            Some("pasture"),
            1000,
            &place.waters,
            Span::Year,
        )
        .unwrap();
        // 12,000 faggots at the base price of 2 are at least 24,000 of it.
        assert!(units[brushwood] == Fraction::integer(12_000));
        assert!(with - without >= 24_000);
        assert!(units[straw].cmp(&Fraction::integer(0)) == Ordering::Greater);
    }

    #[test]
    fn switch_forecast_and_commit_share_the_seeded_sex_settlement() {
        use super::super::{
            SexCounts, SexShares,
            disease::{DiseaseCell, DiseaseTrack},
        };
        let (mut rules, mut place, _, prices) = capacity_review_fixture();
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        for method in &mut def.methods {
            method.jobs[0].sex_target = Some(SexShares {
                men: 500,
                women: 500,
            });
        }
        let def = def.clone();
        let entry = &mut place.buildings[0].employment[0];
        entry
            .sex_jobs
            .insert("maker".into(), SexCounts { men: 3, women: 2 });
        place.pops[0].employment[0] = entry.clone();
        place.pops[0].disease_state.diseases.insert(
            "marker".into(),
            DiseaseTrack {
                introduction_ppm: 0,
                cells: std::array::from_fn(|_| DiseaseCell::default()),
            },
        );
        test_offers(&def, &mut place.buildings[0]);
        let when = ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        })
        .unwrap();
        let forecast = candidate_for_move(
            &rules,
            &place,
            &place.buildings[0],
            &def,
            0,
            &[0],
            1,
            &[None],
            768,
            5,
            &prices,
            1000,
            when,
            42,
        )
        .unwrap();
        let mut actual = place.clone();
        actual.buildings[0].level_records[0].upkeep_year.insert(
            "tools".into(),
            crate::upkeep::YearToDate {
                worker_days_micro: 100_000_000,
                scheduled_milli: 28,
            },
        );
        let forecast_place = actual.clone();
        replace_levels(
            &rules,
            &mut actual.pops,
            &mut actual.buildings[0],
            &def,
            0,
            &[0],
            1,
            &[None],
            768,
            5,
            &prices,
            1000,
            Some(SettlementContext {
                trade: &mut actual.trade,
                place: &actual.id,
                when,
                seed: 42,
            }),
            &actual.waters,
            Some(&forecast_place),
        )
        .unwrap();
        assert!(actual.buildings[0].level_records[0].upkeep_year.is_empty());
        assert_eq!(forecast.employment, actual.buildings[0].employment);
        assert!(
            forecast
                .employment
                .iter()
                .all(super::super::Employment::sex_totals_valid)
        );
    }

    #[test]
    fn nunnery_does_not_look_in_play_even_when_it_has_free_capacity() {
        let (mut rules, mut place, land, _prices) = capacity_review_fixture();
        let def = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .unwrap();
        def.id = "nunnery".into();
        place.buildings[0].kind = "nunnery".into();
        place.buildings[0].units += 5;
        assert!(free_capacity(def, &place.buildings[0]).unwrap() > 0);
        let before = place.clone();
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        // Empty prices would make an attempted look fail; skipping is therefore observed, not merely a no-op move.
        run_place_switches(
            &rules,
            &mut place,
            &land,
            Date {
                year: 768,
                month: 5,
                day: 1,
                hour: 12,
            },
            &[],
            &mut ledger,
            42,
        )
        .unwrap();
        assert_eq!(place, before);
    }

    #[test]
    fn shared_place_look_matches_fresh_context_before_and_after_a_move() {
        let (rules, mut place, land, prices) = capacity_review_fixture();
        let def = definition(&rules, &place.buildings[0]).unwrap();
        test_offers(def, &mut place.buildings[0]);
        let jobs = BTreeMap::from([("oats".into(), 100_000)]);
        let context =
            PlaceLookContext::new(&rules, &place, &land, &jobs, 5, Some(768), &prices).unwrap();
        let fresh = look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &jobs).unwrap();
        let shared = look_in_year_with_context(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &jobs,
            0,
            Some(&context),
        )
        .unwrap();
        assert_eq!(fresh, shared);
        let entry = fresh.moves.iter().find(|entry| entry.method == 1).unwrap();
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        test_make_move(&rules, &mut place, 0, entry, 768, 5, 1000, &mut ledger).unwrap();
        let rebuilt =
            PlaceLookContext::new(&rules, &place, &land, &jobs, 5, Some(768), &prices).unwrap();
        let fresh = look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &jobs).unwrap();
        let shared = look_in_year_with_context(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &jobs,
            0,
            Some(&rebuilt),
        )
        .unwrap();
        assert_eq!(fresh, shared);
    }

    #[test]
    fn candidate_cache_matches_uncached_looks_with_mixed_record_states() {
        let (rules, mut place, land, prices) = capacity_review_fixture();
        let def = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap();
        let farm = &mut place.buildings[0];
        let record = farm.level_records[0].clone();
        farm.level_records = (0..4)
            .map(|number| {
                let mut record = record.clone();
                record.number = number;
                record.paused = number == 3;
                if number == 2 {
                    record.paydays = 7;
                    record.last_switch = Some((767, 1));
                    record.unpaid_work.insert("oats".into(), Big::new(12_345));
                }
                record
            })
            .collect();
        farm.levels = 4;
        farm.units = 21;
        farm.method_levels = vec![4, 0];
        (farm.method_suitability, farm.herd_grazing_sums) =
            derive_level_sums(&rules, def, &farm.level_records).unwrap();
        test_offers(def, farm);
        let jobs = BTreeMap::from([("oats".into(), 100_000)]);
        let free = free_capacity(def, &place.buildings[0]).unwrap();
        let cached = look_capacity(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &jobs,
            free,
            ck_sim::GameTime::from_date(Date {
                year: 768,
                month: 5,
                day: 1,
                hour: 12,
            })
            .unwrap(),
            0,
            true,
            None,
        )
        .unwrap();
        let uncached = look_capacity(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &jobs,
            free,
            ck_sim::GameTime::from_date(Date {
                year: 768,
                month: 5,
                day: 1,
                hour: 12,
            })
            .unwrap(),
            0,
            false,
            None,
        )
        .unwrap();
        assert_eq!(cached, uncached);
        assert!(cached.moves.len() > 1);
    }

    #[test]
    fn candidate_cache_preserves_shared_recipe_job_ranking() {
        let (mut rules, mut place, land, prices) = capacity_review_fixture();
        let index = rules
            .buildings
            .iter()
            .position(|item| item.id == "farm")
            .unwrap();
        let method = &mut rules.buildings[index].methods[1];
        method.producer = Some("maker".into());
        method.recipes = vec![super::super::Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: super::super::RecipeInput::Good("oats".into()),
            work_milli: 1000,
            outputs_milli: BTreeMap::from([("beef".into(), 1000)]),
            season: None,
        }];
        let def = &rules.buildings[index];
        let oats = rules
            .goods
            .iter()
            .position(|good| good.id == "oats")
            .unwrap();
        let farm = &mut place.buildings[0];
        let record = farm.level_records[0].clone();
        farm.level_records = (0..4)
            .map(|number| {
                let mut record = record.clone();
                record.number = number;
                if number == 3 {
                    record.method = 1;
                    record.ground = None;
                }
                record
            })
            .collect();
        farm.levels = 4;
        farm.units = 17;
        farm.method_levels = vec![3, 1];
        farm.recipe_state.culture = Some("connachta".into());
        farm.stock[oats] = 2;
        (farm.method_suitability, farm.herd_grazing_sums) =
            derive_level_sums(&rules, def, &farm.level_records).unwrap();
        test_offers(def, farm);
        let jobs = BTreeMap::from([("oats".into(), 100_000)]);
        let free = free_capacity(def, &place.buildings[0]).unwrap();
        let cached = look_capacity(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &jobs,
            free,
            ck_sim::GameTime::from_date(Date {
                year: 768,
                month: 5,
                day: 1,
                hour: 12,
            })
            .unwrap(),
            0,
            true,
            None,
        )
        .unwrap();
        let uncached = look_capacity(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &jobs,
            free,
            ck_sim::GameTime::from_date(Date {
                year: 768,
                month: 5,
                day: 1,
                hour: 12,
            })
            .unwrap(),
            0,
            false,
            None,
        )
        .unwrap();
        assert_eq!(cached, uncached);
        assert!(cached.moves.len() > 1);
    }

    #[test]
    fn multi_source_plan_selects_highest_numbered_paused_level_first() {
        let (mut rules, mut place, land, prices) = capacity_review_fixture();
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.methods[0].annual_output.insert("oats".into(), 1200);
        def.methods[1].size_units = 10;
        let farm = &mut place.buildings[0];
        let mut second = farm.level_records[0].clone();
        second.number = 1;
        let mut paused = second.clone();
        paused.number = 2;
        paused.paused = true;
        farm.level_records.extend([second, paused]);
        for record in &mut farm.level_records {
            record.unpaid_work.clear();
        }
        farm.levels = 3;
        farm.units = 15;
        farm.method_levels[0] = 3;
        let looked = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &BTreeMap::from([("oats".into(), 100_000)]),
        )
        .unwrap();
        let merge = looked.moves.iter().find(|entry| entry.method == 1).unwrap();
        assert_eq!(merge.plan.as_ref().unwrap().sources, [0, 2]);
        assert_eq!(merge.plan.as_ref().unwrap().grounds.len(), 1);
    }

    #[test]
    fn one_source_per_method_and_ground_prefers_eligible_paused_record() {
        let (mut rules, mut place, land, prices) = capacity_review_fixture();
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.methods[0].annual_output.insert("oats".into(), 1200);
        def.methods[1].size_units = 5;
        let farm = &mut place.buildings[0];
        let mut paused = farm.level_records[0].clone();
        paused.number = 1;
        paused.paused = true;
        let mut ineligible = paused.clone();
        ineligible.number = 2;
        ineligible.last_switch = Some((768, 5));
        farm.level_records.extend([paused, ineligible]);
        for record in &mut farm.level_records {
            record.unpaid_work.clear();
        }
        farm.levels = 3;
        farm.units = 15;
        farm.method_levels[0] = 3;
        let looked = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &BTreeMap::from([("oats".into(), 100_000)]),
        )
        .unwrap();
        let candidates = looked
            .moves
            .iter()
            .filter(|entry| entry.method == 1)
            .collect::<Vec<_>>();
        assert_eq!(candidates.len(), 1);
        assert_eq!(
            candidates[0]
                .plan
                .as_ref()
                .map_or(candidates[0].level, |plan| plan.sources[0]),
            1
        );
    }

    #[test]
    fn six_identical_source_records_produce_one_candidate() {
        let (mut rules, mut place, land, prices) = capacity_review_fixture();
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.methods[1].size_units = 5;
        let farm = &mut place.buildings[0];
        let original = farm.level_records[0].clone();
        farm.level_records = (0..6)
            .map(|number| {
                let mut record = original.clone();
                record.number = number;
                record
            })
            .collect();
        farm.levels = 6;
        farm.units = 30;
        farm.method_levels[0] = 6;
        let looked = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &BTreeMap::new(),
        )
        .unwrap();
        let candidates = looked
            .moves
            .iter()
            .filter(|entry| entry.method == 1)
            .collect::<Vec<_>>();
        assert_eq!(candidates.len(), 1);
        assert_eq!(
            candidates[0]
                .plan
                .as_ref()
                .map_or(candidates[0].level, |plan| plan.sources[0]),
            0
        );
    }

    #[test]
    fn source_groups_keep_distinct_grounds() {
        let (mut rules, mut place, land, prices) = capacity_review_fixture();
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.methods[1].size_units = 5;
        let farm = &mut place.buildings[0];
        let mut second = farm.level_records[0].clone();
        second.number = 1;
        second.ground = Some("bog".into());
        farm.level_records.push(second);
        farm.levels = 2;
        farm.units = 10;
        farm.method_levels[0] = 2;
        let looked = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &BTreeMap::new(),
        )
        .unwrap();
        let levels = looked
            .moves
            .iter()
            .filter(|entry| entry.method == 1)
            .map(|entry| {
                entry
                    .plan
                    .as_ref()
                    .map_or(entry.level, |plan| plan.sources[0])
            })
            .collect::<Vec<_>>();
        assert_eq!(levels, vec![0, 1]);
    }

    #[test]
    fn switching_with_a_paused_level_rescales_using_working_pools() {
        let (rules, mut place, _, prices) = capacity_review_fixture();
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        let oats = crate::tests::good_at(&rules, "oats");
        let building = &mut place.buildings[0];
        let mut second = building.level_records[0].clone();
        second.number = 1;
        let mut paused = second.clone();
        paused.number = 2;
        paused.paused = true;
        building.level_records.extend([second, paused]);
        building.levels = 3;
        building.units = 15;
        building.method_levels[0] = 3;
        building.production_carries[0][oats] = 10_000;
        test_offers(def, building);
        replace_levels(
            &rules,
            &mut place.pops,
            building,
            def,
            0,
            &[0],
            1,
            &[None],
            768,
            5,
            &prices,
            1000,
            None,
            &place.waters,
            None,
        )
        .unwrap();
        assert!(building.level_records.iter().any(|record| record.paused));
        assert_eq!(building.production_carries[0][oats], 6000);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The same staffed fixture compares both switch paths and their settlements."
    )]
    fn paused_source_switch_scores_zero_in_single_and_capacity_looks() {
        let (mut rules, mut place, land, prices) = capacity_review_fixture();
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.methods[0].annual_output.insert("oats".into(), 1200);
        def.methods[1].size_units = 5;
        def.methods[1].jobs[0].places = 5;
        let building = &mut place.buildings[0];
        let mut working = building.level_records[0].clone();
        working.number = 1;
        building.level_records.push(working);
        building.level_records[0].paused = true;
        building.method_levels[0] = 2;
        building.levels = 2;
        building.units = 10;
        let def = def.clone();
        let active_output = output(
            &rules,
            &place,
            &place.buildings[0],
            &def,
            &def.methods[0],
            Some("pasture"),
            13,
            5,
            1000,
            true,
            None,
        )
        .unwrap();
        let oats = crate::tests::good_at(&rules, "oats");
        assert!(active_output[oats].cmp(&Fraction::integer(0)) == Ordering::Greater);
        assert_eq!(
            own_output(
                &rules,
                &place,
                &place.buildings[0],
                &def,
                &place.buildings[0].level_records[0],
                5,
                1000
            )
            .unwrap()[oats],
            Fraction::integer(0)
        );
        let orders = BTreeMap::from([("oats".into(), 100_000)]);
        let single =
            test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &orders).unwrap();
        let paused = single
            .moves
            .iter()
            .find(|entry| entry.method == 1 && entry.level == 0)
            .unwrap();
        let mut only_working = place.clone();
        only_working.buildings[0].level_records[0].last_switch = Some((768, 5));
        let working_single = test_look_in_year(
            &rules,
            &only_working,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &orders,
        )
        .unwrap();
        let working = working_single
            .moves
            .iter()
            .find(|entry| entry.method == 1 && entry.level == 1)
            .unwrap();
        assert!(paused.plan.as_ref().is_some_and(|plan| plan.sources == [0]));
        assert_eq!(paused.staying, Fraction::integer(0));
        assert!(working.staying.cmp(&Fraction::integer(0)) == Ordering::Greater);
        let mut switched = place.clone();
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        test_make_move(&rules, &mut switched, 0, paused, 768, 5, 1000, &mut ledger).unwrap();
        assert!(!switched.buildings[0].level_records[0].paused);

        rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap()
            .methods[1]
            .size_units = 1;
        let planned =
            test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &orders).unwrap();
        let paused = planned
            .moves
            .iter()
            .find(|entry| {
                entry.method == 1 && entry.plan.as_ref().is_some_and(|plan| plan.sources == [0])
            })
            .unwrap();
        let working_planned = test_look_in_year(
            &rules,
            &only_working,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &orders,
        )
        .unwrap();
        let working = working_planned
            .moves
            .iter()
            .find(|entry| {
                entry.method == 1 && entry.plan.as_ref().is_some_and(|plan| plan.sources == [1])
            })
            .unwrap();
        assert_eq!(paused.staying, Fraction::integer(0));
        assert!(working.staying.cmp(&Fraction::integer(0)) == Ordering::Greater);
        let mut switched = place.clone();
        test_make_move(&rules, &mut switched, 0, paused, 768, 5, 1000, &mut ledger).unwrap();
        assert_eq!(switched.buildings[0].method_levels[1], 5);
        assert!(
            switched.buildings[0]
                .level_records
                .iter()
                .filter(|record| record.method == 1)
                .all(|record| !record.paused)
        );
    }

    #[test]
    fn capacity_split_charges_one_combined_ramp_under_the_demand_cap() {
        let (mut rules, mut place, land, prices) = capacity_review_fixture();
        crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
        // Keep the isolated harvest at the same point in the corrected forecast window.
        rules.seasons.get_mut("grain").unwrap().rotate_left(1);
        // The cap is for oats jobs; household diets use another kcal food.
        for profile in rules.diet_profiles.values_mut() {
            *profile = BTreeMap::from([("barley".into(), 1000)]);
        }
        rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap()
            .methods[1]
            .grows = true;
        let look = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &BTreeMap::from([("oats".into(), 15)]),
        )
        .unwrap();
        let entry = look.moves.iter().find(|entry| entry.method == 1).unwrap();
        assert_eq!(entry.plan.as_ref().unwrap().grounds.len(), 5);
        assert_eq!(entry.switching, Fraction::integer(15));
        assert_eq!(entry.slow_start, Fraction::ratio(5, 2));
        assert_eq!(entry.surplus.magnitude, Fraction::ratio(25, 2));
    }

    #[test]
    fn capacity_equal_replacements_charge_each_sources_unpaid_work() {
        let (mut rules, mut place, land, prices) = capacity_review_fixture();
        let def = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        def.methods[1].size_units = 5;
        def.methods[1].jobs[0].places = 5;
        def.methods[1].annual_output.insert("oats".into(), 100);
        let farm = &mut place.buildings[0];
        let mut second = farm.level_records[0].clone();
        second.number = 1;
        second.ground = Some("bog".into());
        second
            .unpaid_work
            .insert("oats".into(), Big::new(5 * 144_000));
        farm.level_records.push(second);
        farm.method_levels[0] = 2;
        farm.levels = 2;
        farm.units = 11; // Free capacity forces look_capacity for the equal-size alternatives.
        let look = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &BTreeMap::from([("oats".into(), 1_000)]),
        )
        .unwrap();
        let first = look
            .moves
            .iter()
            .find(|entry| {
                entry.method == 1 && entry.plan.as_ref().is_some_and(|p| p.sources == [0])
            })
            .unwrap();
        let second = look
            .moves
            .iter()
            .find(|entry| {
                entry.method == 1 && entry.plan.as_ref().is_some_and(|p| p.sources == [1])
            })
            .unwrap();
        assert_eq!(first.unpaid, Fraction::integer(0));
        assert_eq!(second.unpaid, Fraction::integer(5));
        assert_eq!(
            first.surplus.magnitude,
            second.surplus.magnitude.add(&Fraction::integer(5))
        );
        assert_eq!(
            look.moves[look.answer.unwrap()]
                .plan
                .as_ref()
                .unwrap()
                .sources,
            vec![0]
        );
    }

    #[test]
    fn aggregate_capacity_look_does_not_invent_roomless_herd_output() {
        let (mut rules, mut place, land, prices) = capacity_review_fixture();
        let def = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        def.methods[1].resource = "usable_land".into();
        def.herds.retain(|animal, _| animal == "cattle");
        let jobs = BTreeMap::from([("oats".into(), 1_000), ("cow_milk".into(), 1_000)]);
        let mut no_herd_rules = rules.clone();
        no_herd_rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap()
            .herds
            .clear();
        let without = test_look_in_year(
            &no_herd_rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &jobs,
        )
        .unwrap();
        place.buildings[0].herds[0] = 1;
        let with =
            test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &jobs).unwrap();
        let a = without
            .moves
            .iter()
            .find(|entry| entry.method == 1)
            .unwrap();
        let b = with.moves.iter().find(|entry| entry.method == 1).unwrap();
        assert_eq!(a.plan.as_ref().unwrap().grounds.len(), 5);
        assert_eq!(a.staying, b.staying);
        assert_eq!(a.switching, b.switching);
        assert_eq!(a.surplus, b.surplus);
        let def = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        def.methods[1].resource = "none".into();
        let shrinking =
            test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &jobs).unwrap();
        let c = shrinking
            .moves
            .iter()
            .find(|entry| entry.method == 1)
            .unwrap();
        assert_eq!(
            c.staying, a.staying,
            "the roomless herd makes no automatic output"
        );
        assert_eq!(
            c.switching, a.switching,
            "the old herd is not added to the new method"
        );
    }

    #[test]
    fn splitting_to_a_non_land_method_does_not_found_herds_on_remaining_land() {
        let (mut rules, mut place, land, prices) = capacity_review_fixture();
        rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap()
            .methods[1]
            .annual_output
            .insert("oats".into(), 10_000);
        let farm = &mut place.buildings[0];
        let mut second = farm.level_records[0].clone();
        second.number = 1;
        farm.level_records.push(second);
        farm.method_levels[0] = 2;
        farm.levels = 2;
        farm.units = 10;
        let looked = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &BTreeMap::from([("oats".into(), 100_000)]),
        )
        .unwrap();
        let chosen = &looked.moves[looked.answer.unwrap()];
        assert_eq!(chosen.plan.as_ref().unwrap().grounds.len(), 5);
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        test_make_move(&rules, &mut place, 0, chosen, 768, 5, 1000, &mut ledger).unwrap();
        assert_eq!(place.buildings[0].method_levels, vec![1, 5]);
        assert!(place.buildings[0].herds.iter().all(|heads| *heads == 0));
        assert!(ledger.herd_arrivals.iter().all(|heads| *heads == 0));
    }

    #[test]
    fn switch_rescales_job_carries_both_directions_across_save() {
        let (rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|kind| kind.id == "monastery")
            .unwrap();
        let oats = crate::tests::good_at(&rules, "oats");
        let building = &mut place.buildings[0];
        building.kind = "monastery".into();
        building.levels = 2;
        building.method_levels = vec![1, 1];
        building.method_levels.resize(def.methods.len(), 0);
        building.production_carries = vec![vec![0; rules.goods.len()]; def.methods.len()];
        building.production_carries[0][oats] = 25_000_000_000;
        let mut farming = vec![0; def.methods.len()];
        farming[0] = 2;
        rescale_carries(&rules, building, def, &farming).unwrap();
        building.method_levels = vec![2, 0];
        building.method_levels.resize(def.methods.len(), 0);
        assert_eq!(building.production_carries[0][oats], 50_000_000_000);
        let state = crate::EconomyState {
            contracts: crate::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            waters: crate::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            places: vec![place],
            trade: crate::TradeCounters::default(),
        };
        let bytes = state.to_bytes().unwrap();
        let mut state = crate::EconomyState::from_bytes(&bytes).unwrap();
        let building = &mut state.places[0].buildings[0];
        super::super::check_production_carries(
            &rules,
            def,
            building,
            rules.fertility_reference_pm,
            "fixture",
        )
        .unwrap();
        let mut mixed = vec![0; def.methods.len()];
        mixed[0] = 1;
        mixed[1] = 1;
        rescale_carries(&rules, building, def, &mixed).unwrap();
        building.method_levels = vec![1, 1];
        building.method_levels.resize(def.methods.len(), 0);
        assert_eq!(building.production_carries[0][oats], 25_000_000_000);
        let bytes = state.to_bytes().unwrap();
        let state = crate::EconomyState::from_bytes(&bytes).unwrap();
        super::super::check_production_carries(
            &rules,
            def,
            &state.places[0].buildings[0],
            rules.fertility_reference_pm,
            "fixture",
        )
        .unwrap();
    }

    #[test]
    fn switch_hard_cap_kills_overflow_without_slaughter_yield() {
        let (rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap();
        let method = def
            .methods
            .iter()
            .position(|item| item.herding.as_deref() == Some("cattle"))
            .unwrap();
        let cattle = rules
            .herd_species
            .iter()
            .position(|item| item.animal == "cattle")
            .unwrap();
        let building = &mut place.buildings[0];
        building.level_records = vec![crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            Some("pasture"),
            13,
        )];
        building.method_levels.fill(0);
        building.method_levels[method] = 1;
        building.herds.fill(0);
        building.herds[cattle] = 60;
        let (heads, slaughter, founders, deaths) =
            switching_heads_for(&rules, building, def, &building.method_levels, true, None)
                .unwrap();
        assert_eq!(
            (
                heads[cattle],
                slaughter[cattle],
                founders[cattle],
                deaths[cattle]
            ),
            (50, 0, 0, 10)
        );
    }

    #[test]
    fn room_cut_reconciles_held_herd_immediately() {
        let (mut rules, mut place) = fixture(100, "oats");
        place.buildings.truncate(1);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 1;
        let def = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        def.herds.get_mut("cattle").unwrap().maximum = 4;
        let cattle_method = def
            .methods
            .iter()
            .position(|method| method.herding.as_deref() == Some("cattle"))
            .unwrap();
        let cattle = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "cattle")
            .unwrap();
        let building = &mut place.buildings[0];
        building.level_records = vec![
            crate::tests::level(
                0,
                u32::try_from(cattle_method).unwrap(),
                Some("pasture"),
                13,
            ),
            crate::tests::level(
                1,
                u32::try_from(cattle_method).unwrap(),
                Some("pasture"),
                13,
            ),
        ];
        building.method_levels.fill(0);
        building.method_levels[cattle_method] = 2;
        building.levels = 2;
        building.units = def.methods[0].size_units + def.methods[cattle_method].size_units;
        building.herds.fill(0);
        building.herds[cattle] = 10;
        building.planned_move = Some(crate::PlannedMove {
            records_version: building.records_version,
            sources: vec![crate::PlannedSource {
                number: 1,
                method: u32::try_from(cattle_method).unwrap(),
                ground: Some("pasture".into()),
            }],
            target: 0,
            grounds: vec![Some("pasture".into())],
        });
        test_offers(def, building);
        crate::swap_tests::own(&mut place, 0, 0, 1);
        let mut book = crate::contracts::ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        let mut land = LandCounts::default();
        land.land_cells.insert("pasture".into(), 100);
        land.fertile_cells = 100;
        land.fertile_cells_by_terrain.insert("pasture".into(), 100);
        land.fertility_pm.insert("pasture".into(), 100_000);
        let prices = place.prices_milli.clone();
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        run_place_switches_with_estates(
            &rules,
            &mut place,
            &land,
            Date {
                year: 768,
                month: 5,
                day: 1,
                hour: 12,
            },
            &prices,
            &mut ledger,
            0,
            Some(&mut book),
        )
        .unwrap();
        assert_eq!(place.buildings[0].herds[cattle], 8);
        assert_eq!(
            book.estates[&1].buildings[&0]
                [&crate::contracts::Resource::Herd(u32::try_from(cattle).unwrap())],
            8
        );
    }

    #[test]
    fn look_forecasts_changed_job_capacity_and_new_jobs() {
        let (rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|kind| kind.id == "monastery")
            .unwrap();
        let building = &mut place.buildings[0];
        building.method_levels = vec![1, 1];
        building.method_levels.resize(def.methods.len(), 0);
        building.employment[0].jobs = BTreeMap::from([
            ("prior".into(), 2),
            ("monks".into(), 5),
            ("field_hands".into(), 5),
        ]);
        let mut target = vec![0; def.methods.len()];
        target[0] = 2;
        assert_eq!(
            forecast_staffing(def, building, &def.methods[0], "oats", &target).unwrap(),
            (5, 10)
        );
        assert_eq!(
            forecast_staffing(def, building, &def.methods[0], "honey", &target).unwrap(),
            (5, 10)
        );
    }

    #[test]
    fn forecast_adds_hiring_only_after_exact_transfers() {
        let (mut rules, mut place) = fixture(100, "oats");
        let holding = rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "monastery")
            .unwrap();
        holding.methods.truncate(2);
        holding.herds.clear();
        let def = rules
            .buildings
            .iter()
            .find(|b| b.id == "monastery")
            .unwrap();
        place.pops[0].kind = "labourer".into();
        place.pops[1].kind = "clergy".into();
        let count = place.buildings.len();
        for pop in &mut place.pops {
            pop.employment.resize(count, crate::Employment::default());
        }
        let building = &mut place.buildings[0];
        building.kind = "monastery".into();
        building.levels = 1;
        building.method_levels = vec![0, 1];
        building.level_records = vec![crate::tests::level(0, 1, None, 13)];
        building.production_carries = vec![vec![0; rules.goods.len()]; 2];
        building.herds.clear();
        for entry in &mut building.employment {
            entry.jobs.clear();
            entry.workers = 0;
        }
        building.employment[0].jobs.insert("fishers".into(), 2);
        building.employment[0].workers = 2;
        building.employment[1].jobs.insert("monks".into(), 4);
        building.employment[1].workers = 4;
        let (pools, forecast, factor) =
            projected_staffing(&rules, &place, &place.buildings[0], def, &[1, 0]).unwrap();
        let field = pools
            .iter()
            .position(|p| p.job.id == "field_hands")
            .unwrap();
        assert_eq!(forecast[field], Fraction::integer(3));
        assert_eq!(factor, Fraction::integer(1000));
        let land = LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 10)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
            fertile_cells: 10,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
            sea: 10,
            ..Default::default()
        };
        let looked = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &vec![1000; rules.goods.len()],
            &BTreeMap::from([("oats".into(), 1_000_000)]),
        )
        .unwrap();
        let candidate = looked.moves.iter().find(|item| item.method == 0).unwrap();
        // Three forecast field hands with the transferred prior at full manager coverage.
        assert_eq!(candidate.switching, Fraction::integer(180_000));
        let mut exact = place.buildings[0].clone();
        exact.method_levels = vec![1, 0];
        trim_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut exact,
            def,
            0,
        )
        .unwrap();
        assert_eq!(exact.employment[0].jobs.get("field_hands"), Some(&2));
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "One fixture follows split, capped demand, merge and opening through settlement."
    )]
    fn a_five_unit_level_splits_into_five_resource_free_levels() {
        let (mut rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        def.herds.clear();
        def.methods.truncate(2);
        let job = crate::ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "maker".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        };
        def.methods[0].jobs = vec![job.clone()];
        def.methods[0].annual_output = BTreeMap::from([("oats".into(), 1)]);
        def.methods[0].made_by = BTreeMap::from([("oats".into(), "maker".into())]);
        def.methods[1] = def.methods[0].clone();
        def.methods[1].id = "processor".into();
        def.methods[1].resource = "none".into();
        def.methods[1].size_units = 1;
        def.methods[1].annual_output.insert("oats".into(), 10_000);
        def.methods[1].grows = false;
        for pop in &mut place.pops {
            pop.kind = "peasant".into();
            pop.workers = 0;
            pop.employment = vec![crate::Employment::default(); 2];
        }
        place.pops[0].workers = 1;
        let mut entry = crate::Employment {
            sex_jobs: BTreeMap::new(),
            workers: 1,
            ..crate::Employment::default()
        };
        entry.jobs.insert("maker".into(), 1);
        place.pops[0].employment[0] = entry.clone();
        let building = &mut place.buildings[0];
        building.employment = vec![crate::Employment::default(); place.pops.len()];
        building.employment[0] = entry;
        building.method_levels = vec![1, 0];
        building.production_carries.truncate(2);
        building.method_suitability.truncate(2);
        building.level_records[0].unpaid_work = seasonal_accounts(
            &rules,
            rules.buildings.iter().find(|b| b.id == "farm").unwrap(),
            &rules
                .buildings
                .iter()
                .find(|b| b.id == "farm")
                .unwrap()
                .methods[0],
        );
        let land = LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 10)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
            fertile_cells: 10,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
            sea: 0,
            ..Default::default()
        };
        let prices = vec![1000; rules.goods.len()];
        // Demand is capped once for all created levels: 50 oats against 15 wanted loses to 20 fish against 20 wanted.
        let mut demand_rules = rules.clone();
        // The jobs supply oats and fish; household food demand uses barley.
        for profile in demand_rules.diet_profiles.values_mut() {
            *profile = BTreeMap::from([("barley".into(), 1000)]);
        }
        for good in &mut demand_rules.goods {
            good.hunger_centi = 0;
            good.niceties_centi = 0;
            good.luxuries_centi = 0;
        }
        for kind in &mut demand_rules.pop_types {
            kind.fuel_need_milli_day = 0;
        }
        let def = demand_rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        def.methods[0].jobs[0].places = 5;
        def.methods[0].annual_output.insert("oats".into(), 0);
        def.methods[1].annual_output.insert("oats".into(), 10);
        let mut third = def.methods[1].clone();
        third.id = "fish_processor".into();
        third.size_units = 5;
        third.jobs[0].places = 5;
        third.annual_output = BTreeMap::from([("white_fish".into(), 20)]);
        third.made_by = BTreeMap::from([("white_fish".into(), "maker".into())]);
        def.methods.push(third);
        let mut demand_place = place.clone();
        demand_place.buildings.truncate(1);
        for pop in &mut demand_place.pops {
            pop.employment.truncate(1);
        }
        demand_place.pops[0].workers = 5;
        demand_place.pops[0].employment[0].workers = 5;
        demand_place.pops[0].employment[0]
            .jobs
            .insert("maker".into(), 5);
        let farm = &mut demand_place.buildings[0];
        farm.employment[0] = demand_place.pops[0].employment[0].clone();
        farm.method_levels = vec![1, 0, 0];
        farm.production_carries
            .push(vec![0; demand_rules.goods.len()]);
        farm.method_suitability
            .push(vec![0; demand_rules.goods.len()]);
        farm.level_records[0].unpaid_work.clear();
        let one_prices = vec![1; demand_rules.goods.len()];
        let demand = test_look_in_year(
            &demand_rules,
            &demand_place,
            &land,
            0,
            5,
            Some(768),
            &one_prices,
            &BTreeMap::from([("oats".into(), 15), ("white_fish".into(), 20)]),
        )
        .unwrap();
        let b = demand.moves.iter().find(|item| item.method == 1).unwrap();
        let c = demand.moves.iter().find(|item| item.method == 2).unwrap();
        assert_eq!(b.switching, Fraction::integer(15));
        assert_eq!(c.switching, Fraction::integer(20));
        assert_eq!(demand.moves[demand.answer.unwrap()].method, 2);
        demand_place.buildings[0].units = 6;
        let tied = test_look_in_year(
            &demand_rules,
            &demand_place,
            &land,
            0,
            5,
            Some(768),
            &one_prices,
            &BTreeMap::from([("oats".into(), 5), ("white_fish".into(), 5)]),
        )
        .unwrap();
        let best = &tied.moves[tied.answer.unwrap()];
        assert_eq!(best.method, 1);
        assert!(
            best.plan.as_ref().unwrap().sources.is_empty(),
            "an opening wins the equal-surplus tie"
        );

        let mut leftover_rules = rules.clone();
        leftover_rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap()
            .methods[1]
            .size_units = 2;
        let mut leftover_place = place.clone();
        let leftover = test_look_in_year(
            &leftover_rules,
            &leftover_place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &BTreeMap::from([("oats".into(), 1_000_000)]),
        )
        .unwrap();
        let chosen = &leftover.moves[leftover.answer.unwrap()];
        assert_eq!(chosen.plan.as_ref().unwrap().grounds.len(), 2);
        let mut ledger = super::super::PlaceProductionLedger::new(
            &leftover_place.id,
            leftover_rules.goods.len(),
            leftover_rules.herd_species.len(),
        );
        test_make_move(
            &leftover_rules,
            &mut leftover_place,
            0,
            chosen,
            768,
            5,
            1000,
            &mut ledger,
        )
        .unwrap();
        assert_eq!(
            free_capacity(
                definition(&leftover_rules, &leftover_place.buildings[0]).unwrap(),
                &leftover_place.buildings[0]
            )
            .unwrap(),
            1
        );

        let looked = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            5,
            Some(768),
            &prices,
            &BTreeMap::from([("oats".into(), 1_000_000)]),
        )
        .unwrap();
        let chosen = &looked.moves[looked.answer.unwrap()];
        assert_eq!(chosen.method, 1);
        let plan = chosen.plan.as_ref().unwrap();
        assert_eq!(plan.sources, vec![0]);
        assert_eq!(plan.grounds, vec![None; 5]);
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        test_make_move(&rules, &mut place, 0, chosen, 768, 5, 1000, &mut ledger).unwrap();
        let building = &place.buildings[0];
        assert_eq!(building.units, 5);
        assert_eq!(building.method_levels, vec![0, 5]);
        assert_eq!(
            building
                .level_records
                .iter()
                .map(|record| record.number)
                .collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4]
        );
        assert!(
            building
                .level_records
                .iter()
                .all(|record| record.ground.is_none()
                    && record.last_switch == Some((768, 5))
                    && record.paydays == 13)
        );
        assert_eq!(building.employment[0].workers, 1);

        // The five small levels can merge into one field level in the following month.
        let def = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        def.methods[0].annual_output.insert("oats".into(), 50_000);
        def.methods[1].annual_output.insert("oats".into(), 1);
        let mut weighted = place.clone();
        weighted.buildings[0].units = 7;
        let ranked = test_look_in_year(
            &rules,
            &weighted,
            &land,
            0,
            6,
            Some(768),
            &prices,
            &BTreeMap::from([("oats".into(), 1_000_000)]),
        )
        .unwrap();
        let chosen = &ranked.moves[ranked.answer.unwrap()];
        assert_eq!(chosen.plan.as_ref().unwrap().sources, vec![0, 1, 2]);
        let mut ledger = super::super::PlaceProductionLedger::new(
            &weighted.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        test_make_move(&rules, &mut weighted, 0, chosen, 768, 6, 1000, &mut ledger).unwrap();
        assert_eq!(weighted.buildings[0].method_levels, vec![1, 2]);
        assert_eq!(weighted.buildings[0].employment[0].workers, 1);

        let looked = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            6,
            Some(768),
            &prices,
            &BTreeMap::from([("oats".into(), 1_000_000)]),
        )
        .unwrap();
        let chosen = &looked.moves[looked.answer.unwrap()];
        assert_eq!(chosen.method, 0);
        assert_eq!(chosen.plan.as_ref().unwrap().sources, vec![0, 1, 2, 3, 4]);
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        test_make_move(&rules, &mut place, 0, chosen, 768, 6, 1000, &mut ledger).unwrap();
        assert_eq!(place.buildings[0].method_levels, vec![1, 0]);
        assert_eq!(place.buildings[0].units, 5);
        assert_eq!(
            place.buildings[0].level_records[0].ground.as_deref(),
            Some("pasture")
        );

        // An empty, one-method building applies a saved opening without land or sea.
        let def = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        let mut processor = def.methods[1].clone();
        processor.size_units = 2;
        processor.jobs[0].places = 2;
        processor.annual_output.insert("oats".into(), 12_000);
        def.methods = vec![processor];
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment = vec![crate::Employment::default()];
            pop.stock.fill(0);
        }
        place.pops[0].workers = 2;
        let building = &mut place.buildings[0];
        building.levels = 0;
        building.units = 2;
        building.method_levels = vec![0];
        building.level_records.clear();
        building.planned_move = Some(super::super::PlannedMove {
            records_version: building.records_version,
            sources: Vec::new(),
            target: 0,
            grounds: vec![None],
        });
        building.employment = vec![crate::Employment::default(); place.pops.len()];
        building.production_carries.truncate(1);
        building.method_suitability = vec![vec![0; rules.goods.len()]];
        let empty_land = LandCounts::default();
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        run_place_switches(
            &rules,
            &mut place,
            &empty_land,
            Date {
                year: 768,
                month: 6,
                day: 1,
                hour: 12,
            },
            &prices,
            &mut ledger,
            0,
        )
        .unwrap();
        assert_eq!(place.buildings[0].method_levels, vec![1]);
        assert_eq!(place.buildings[0].level_records[0].ground, None);
        assert_eq!(place.buildings[0].employment[0].workers, 0);
        super::super::fill_local_hiring(&rules, &mut place).unwrap();
        assert_eq!(place.buildings[0].employment[0].workers, 1);
        super::super::fill_local_hiring(&rules, &mut place).unwrap();
        assert_eq!(place.buildings[0].employment[0].workers, 2);
        rules.buildings.retain(|building| building.id != "other");
        let mut state = super::super::EconomyState {
            contracts: crate::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            places: vec![place],
            trade: super::super::TradeCounters::default(),
            waters: crate::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
        };
        super::super::run_monthly_production(
            &rules,
            &mut state,
            Date {
                year: 768,
                month: 9,
                day: 1,
                hour: 12,
            },
        )
        .unwrap();
        let oats = rules
            .goods
            .iter()
            .position(|good| good.id == "oats")
            .unwrap();
        assert!(state.places[0].buildings[0].last_made[oats] > 0);
        super::super::validate_level_records(&rules, &BTreeMap::new(), &state).unwrap();
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let mut reader = ck_sim::Reader::new(&bytes);
        let restored = super::super::EconomyState::decode(&mut reader).unwrap();
        assert_eq!(restored.to_bytes().unwrap(), bytes);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The two-pop staffing and herd witness compares the look with settlement."
    )]
    fn multi_source_settlement_matches_the_look_and_releases_net_excess() {
        let (mut rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        def.methods.truncate(2);
        let job = crate::ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "maker".into(),
            places: 2,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        };
        def.methods[0].jobs = vec![job.clone()];
        def.methods[0].size_units = 1;
        def.methods[1] = def.methods[0].clone();
        def.methods[1].id = "processor".into();
        def.methods[1].resource = "none".into();
        def.methods[1].size_units = 2;
        def.methods[1].jobs[0].places = 1;
        for pop in &mut place.pops {
            pop.kind = "peasant".into();
            pop.employment = vec![crate::Employment::default(); 2];
        }
        for (index, workers) in [(0, 2), (1, 1)] {
            place.pops[index].workers = workers;
            place.pops[index].employment[0] = crate::Employment {
                sex_jobs: BTreeMap::new(),
                workers,
                jobs: BTreeMap::from([("maker".into(), workers)]),
            };
        }
        let farm = &mut place.buildings[0];
        farm.levels = 2;
        farm.units = 2;
        farm.method_levels = vec![2, 0];
        farm.level_records = vec![
            crate::tests::level(0, 0, Some("pasture"), 13),
            crate::tests::level(1, 0, Some("pasture"), 13),
        ];
        farm.employment = place
            .pops
            .iter()
            .map(|pop| pop.employment[0].clone())
            .collect();
        farm.production_carries.truncate(2);
        farm.method_suitability.truncate(2);
        farm.herds = vec![0; rules.herd_species.len()];
        farm.herds[0] = 8;
        let def = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap();
        let mut exact = farm.clone();
        test_offers(def, &mut exact);
        test_offers(def, &mut place.buildings[0]);
        let mut pops = place.pops.clone();
        replace_levels(
            &rules,
            &mut pops,
            &mut exact,
            def,
            0,
            &[0, 1],
            1,
            &[None],
            768,
            5,
            &place.prices_milli,
            1000,
            None,
            &place.waters,
            None,
        )
        .unwrap();
        let expected_herds =
            switching_heads_for(&rules, &exact, def, &exact.method_levels, false, None)
                .unwrap()
                .0;
        assert_eq!(
            exact
                .employment
                .iter()
                .map(|entry| entry.workers)
                .collect::<Vec<_>>(),
            vec![1, 0, 0]
        );
        let zero = Fraction::integer(0);
        let entry = MoveLook {
            level: 0,
            method: 1,
            ground: None,
            plan: Some(MovePlan {
                sources: vec![0, 1],
                grounds: vec![None],
            }),
            staying: zero.clone(),
            switching: zero.clone(),
            unpaid: zero.clone(),
            slow_start: zero.clone(),
            herd_cost: zero.clone(),
            surplus: SignedFraction::difference(&zero, &zero),
        };
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        test_make_move(&rules, &mut place, 0, &entry, 768, 5, 1000, &mut ledger).unwrap();
        assert_eq!(place.buildings[0].employment, exact.employment);
        assert_eq!(place.buildings[0].herds, expected_herds);
        assert_eq!(
            place.buildings[0].herds[0], 8,
            "roomless animals stay alive"
        );
    }

    #[test]
    fn capacity_ground_selection_releases_sources_then_reserves_each_target() {
        let (rules, _) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap();
        let one = crate::tests::level(0, 0, Some("pasture"), 13);
        let two = crate::tests::level(1, 0, Some("pasture"), 13);
        let land = LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 4)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 4_000)]),
            fertile_cells: 4,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 4)]),
            sea: 0,
            ..Default::default()
        };
        let usage = Usage {
            by_ground: BTreeMap::from([("pasture".into(), 4_000)]),
            cells: BTreeMap::new(),
        };
        let grounds = capacity_grounds(
            &rules,
            def,
            &land,
            &usage,
            &[&one, &two],
            &def.methods[0],
            3,
        );
        assert_eq!(
            grounds,
            vec![Some("pasture".into()), Some("pasture".into())]
        );
    }

    #[test]
    fn empty_building_forecast_shares_unemployed_workers_between_jobs() {
        let (rules, mut place) = fixture(100, "oats");
        let mut def = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap()
            .clone();
        let job = |id: &str, manager| crate::ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: id.into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager,
        };
        def.methods[0].jobs = vec![job("maker", false), job("steward", true)];
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.kind = "peasant".into();
            pop.workers = 0;
            pop.employment = vec![crate::Employment::default()];
        }
        place.pops[0].workers = 1;
        let building = &mut place.buildings[0];
        building.levels = 0;
        building.level_records.clear();
        building.method_levels.fill(0);
        building.employment = vec![crate::Employment::default(); place.pops.len()];
        let mut levels = vec![0; def.methods.len()];
        levels[0] = 1;
        let (pools, forecast, _) =
            projected_staffing(&rules, &place, &place.buildings[0], &def, &levels).unwrap();
        assert_eq!(pools[0].job.id, "steward");
        assert_eq!(forecast, vec![Fraction::integer(1), Fraction::integer(0)]);
        place.pops[0].workers = 2;
        let (_, forecast, _) =
            projected_staffing(&rules, &place, &place.buildings[0], &def, &levels).unwrap();
        assert_eq!(forecast, vec![Fraction::integer(1), Fraction::integer(1)]);
        assert!(
            place.buildings[0]
                .employment
                .iter()
                .all(|entry| entry.workers == 0)
        );
    }

    #[test]
    fn replacing_multiple_levels_rebuilds_one_final_pool_and_renumbers() {
        let (rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap();
        let mut record = place.buildings[0].level_records[0].clone();
        record.number = 1;
        place.buildings[0].level_records.push(record);
        place.buildings[0].levels = 2;
        place.buildings[0].units = 10;
        place.buildings[0].method_levels[0] = 2;
        test_offers(def, &mut place.buildings[0]);
        replace_levels(
            &rules,
            &mut place.pops,
            &mut place.buildings[0],
            def,
            0,
            &[0, 1],
            1,
            &[None],
            768,
            5,
            &place.prices_milli,
            1000,
            None,
            &place.waters,
            None,
        )
        .unwrap();
        let building = &place.buildings[0];
        assert_eq!(building.levels, 1);
        assert_eq!(building.units, 10);
        assert_eq!(building.method_levels[1], 1);
        assert_eq!(building.method_levels.iter().sum::<u32>(), 1);
        assert_eq!(building.level_records[0].number, 0);
        assert_eq!(building.level_records[0].last_switch, Some((768, 5)));
        assert_eq!(building.level_records[0].paydays, 13);
    }

    #[test]
    fn forecast_manager_penalty_uses_the_same_floor_as_payday() {
        let (rules, mut place) = fixture(100, "oats");
        let mut def = rules
            .buildings
            .iter()
            .find(|b| b.id == "monastery")
            .unwrap()
            .clone();
        let mut ordinary = def.methods[0]
            .jobs
            .iter()
            .find(|j| j.id == "field_hands")
            .unwrap()
            .clone();
        ordinary.places = 3;
        let manager = def.methods[0]
            .jobs
            .iter()
            .find(|j| j.id == "prior")
            .unwrap()
            .clone();
        def.methods[0].jobs = vec![ordinary.clone()];
        def.methods[1].jobs = vec![ordinary, manager];
        place.pops[0].kind = "labourer".into();
        for pop in &mut place.pops {
            pop.employment.resize(2, crate::Employment::default());
        }
        let building = &mut place.buildings[0];
        building.levels = 1;
        building.method_levels = vec![1, 0];
        for entry in &mut building.employment {
            entry.jobs.clear();
            entry.workers = 0;
        }
        building.employment[0].jobs.insert("field_hands".into(), 1);
        building.employment[0].workers = 1;
        let (_, _, factor) =
            projected_staffing(&rules, &place, &place.buildings[0], &def, &[0, 1]).unwrap();
        assert_eq!(factor, Fraction::integer(667));
    }

    #[test]
    fn manager_first_transfer_fills_manager_before_herder() {
        let (mut rules, mut place) = fixture(100, "oats");
        let index = rules
            .buildings
            .iter()
            .position(|building| building.id == "demesne")
            .unwrap();
        let herder = rules.buildings[index]
            .methods
            .iter()
            .find(|method| method.herding.as_deref() == Some("cattle"))
            .unwrap()
            .jobs[0]
            .clone();
        let mut target = rules.buildings[index].methods[0].clone();
        target.id = "target".into();
        target.jobs.retain(|job| job.id == "steward");
        target.jobs.push(herder);
        target.annual_output = BTreeMap::from([("oats".into(), 100)]);
        target.made_by = BTreeMap::from([("oats".into(), "herder".into())]);
        let mut source = target.clone();
        source.id = "source".into();
        source.jobs.retain(|job| job.id == "steward");
        let mut old = source.jobs[0].clone();
        old.id = "old".into();
        old.manager = false;
        old.places = 2;
        source.jobs.push(old);
        rules.buildings[index].methods = vec![source, target];
        let def = &rules.buildings[index];
        place.pops[0].kind = "labourer".into();
        for pop in &mut place.pops {
            pop.employment.resize(2, crate::Employment::default());
        }
        let building = &mut place.buildings[0];
        building.kind = "demesne".into();
        building.levels = 1;
        building.method_levels = vec![1, 0];
        building.level_records = vec![crate::tests::level(0, 0, Some("pasture"), 13)];
        for entry in &mut building.employment {
            entry.jobs.clear();
            entry.workers = 0;
        }
        building.employment[0].jobs.insert("old".into(), 2);
        building.employment[0].workers = 2;
        let original = building.clone();
        let mut exact = original.clone();
        exact.method_levels = vec![0, 1];
        trim_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut exact,
            def,
            0,
        )
        .unwrap();
        assert_eq!(exact.employment[0].jobs.get("steward"), Some(&1));
        assert_eq!(exact.employment[0].jobs.get("herder"), Some(&1));
        let (_, _, factor) = projected_staffing(&rules, &place, &original, def, &[0, 1]).unwrap();
        assert_eq!(factor, Fraction::integer(1000));
    }

    #[test]
    fn monastery_switches_transfer_staff_and_start_by_growth_flag() {
        let (rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|b| b.id == "monastery")
            .unwrap();
        assert!(def.methods[0].grows);
        assert!(!def.methods[1].grows);
        place.pops[0].kind = "labourer".into();
        let count = place.buildings.len();
        for pop in &mut place.pops {
            pop.employment.resize(count, crate::Employment::default());
        }
        let building = &mut place.buildings[0];
        building.kind = "monastery".into();
        building.levels = 1;
        building.method_levels = vec![0, 1];
        building.method_levels.resize(def.methods.len(), 0);
        building.production_carries = vec![vec![0; rules.goods.len()]; def.methods.len()];
        building.level_records = vec![crate::tests::level(0, 1, None, 13)];
        building.level_records[0].unpaid_work = seasonal_accounts(&rules, def, &def.methods[1]);
        assert!(building.level_records[0].unpaid_work.is_empty());
        building.herds.fill(0);
        for entry in &mut building.employment {
            entry.jobs.clear();
            entry.workers = 0;
        }
        building.employment[0].jobs.insert("fishers".into(), 5);
        building.employment[0].workers = 5;
        let z = Fraction::integer(0);
        let mut entry = MoveLook {
            level: 0,
            method: 0,
            ground: Some("pasture".into()),
            plan: None,
            staying: z.clone(),
            switching: z.clone(),
            unpaid: z.clone(),
            slow_start: z.clone(),
            herd_cost: z.clone(),
            surplus: SignedFraction::difference(&z, &z),
        };
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        test_make_move(&rules, &mut place, 0, &entry, 768, 5, 1000, &mut ledger).unwrap();
        let building = &place.buildings[0];
        assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&5));
        assert_eq!(building.employment[0].workers, 5);
        assert_eq!(building.level_records[0].paydays, 0);
        assert!(
            !building.level_records[0]
                .unpaid_work
                .contains_key("white_fish")
        );
        entry.method = 1;
        entry.ground = None;
        test_make_move(&rules, &mut place, 0, &entry, 768, 6, 1000, &mut ledger).unwrap();
        let building = &place.buildings[0];
        assert_eq!(building.employment[0].jobs.get("fishers"), Some(&5));
        assert_eq!(building.employment[0].workers, 5);
        assert_eq!(building.level_records[0].paydays, 13);
        assert!(building.level_records[0].unpaid_work.is_empty());
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The switch, forecast cost and consecutive seasonal payments form one witness."
    )]
    fn fishing_after_switch_pays_full_first_season_shares() {
        let (mut rules, mut place) = fixture(100, "oats");
        let holding = rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "monastery")
            .unwrap();
        holding.methods.truncate(2);
        holding.herds.clear();
        let def = rules
            .buildings
            .iter()
            .find(|b| b.id == "monastery")
            .unwrap();
        place.buildings.truncate(1);
        place.pops[0].kind = "labourer".into();
        place.pops[1].kind = "clergy".into();
        for pop in &mut place.pops {
            pop.employment.resize(1, crate::Employment::default());
        }
        let building = &mut place.buildings[0];
        building.kind = "monastery".into();
        building.levels = 1;
        building.method_levels = vec![1, 0];
        building.production_carries = vec![vec![0; rules.goods.len()]; 2];
        building.level_records = vec![crate::tests::level(0, 0, Some("pasture"), 13)];
        building.level_records[0].unpaid_work = seasonal_accounts(&rules, def, &def.methods[0]);
        building.herds.clear();
        for entry in &mut building.employment {
            entry.jobs.clear();
            entry.workers = 0;
        }
        building.employment[0].jobs.insert("field_hands".into(), 5);
        building.employment[0].workers = 5;
        building.employment[1].jobs = BTreeMap::from([("prior".into(), 1), ("monks".into(), 5)]);
        building.employment[1].workers = 6;
        building.level_records[0]
            .unpaid_work
            .get_mut("oats")
            .unwrap()
            .clone_from(&Big::new(3 * 144_000));
        place.pops[0].workers = 5;
        place.pops[1].workers = 6;
        for (pop, employment) in place.pops.iter_mut().zip(&building.employment) {
            pop.employment[0] = employment.clone();
        }
        let land = LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 10)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
            fertile_cells: 10,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
            sea: 1,
            ..Default::default()
        };
        let look = test_look_in_year(
            &rules,
            &place,
            &land,
            0,
            4,
            Some(768),
            &vec![1; rules.goods.len()],
            &BTreeMap::new(),
        )
        .unwrap();
        let candidate = look.moves.iter().find(|entry| entry.method == 1).unwrap();
        assert_eq!(candidate.unpaid, Fraction::integer(3));
        assert_eq!(candidate.slow_start, Fraction::integer(0));
        let z = Fraction::integer(0);
        let entry = MoveLook {
            level: 0,
            method: 1,
            ground: None,
            plan: None,
            staying: z.clone(),
            switching: z.clone(),
            unpaid: z.clone(),
            slow_start: z.clone(),
            herd_cost: z.clone(),
            surplus: SignedFraction::difference(&z, &z),
        };
        let mut ledger = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        test_make_move(&rules, &mut place, 0, &entry, 768, 4, 1000, &mut ledger).unwrap();
        rules.buildings.retain(|b| b.id != "other");
        let mut state = crate::tests::shipped_production_fixture(&rules);
        state.places = vec![place];
        let good = |id: &str| crate::tests::good_at(&rules, id);
        crate::rehydrate_market_prices(&rules, &mut state).unwrap();
        let mut replay = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        crate::rehydrate_market_prices(&rules, &mut replay).unwrap();
        let mut made = Vec::new();
        for month in 5..=7 {
            let ledger = super::super::run_monthly_production(
                &rules,
                &mut state,
                Date {
                    year: 768,
                    month,
                    day: 1,
                    hour: 12,
                },
            )
            .unwrap();
            let repeated = super::super::run_monthly_production(
                &rules,
                &mut replay,
                Date {
                    year: 768,
                    month,
                    day: 1,
                    hour: 12,
                },
            )
            .unwrap();
            assert_eq!(ledger.produced, repeated.produced);
            made.push([
                ledger.produced[good("white_fish")],
                ledger.produced[good("bird_game")],
                ledger.produced[good("herbs")],
                ledger.produced[good("vegetables")],
            ]);
        }
        assert!(
            made.iter()
                .all(|month| month[0] > 0 && month[1..] == [0, 0, 0])
        );
        assert_eq!(state.to_bytes().unwrap(), replay.to_bytes().unwrap());
    }

    #[test]
    fn transfer_fills_existing_job_and_leaves_ineligible_workers_unemployed() {
        let (rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|b| b.id == "monastery")
            .unwrap();
        place.pops[0].kind = "labourer".into();
        place.pops[1].kind = "noble".into();
        let count = place.buildings.len();
        for pop in &mut place.pops {
            pop.employment.resize(count, crate::Employment::default());
        }
        let building = &mut place.buildings[0];
        building.method_levels = vec![2, 0];
        building.method_levels.resize(def.methods.len(), 0);
        for entry in &mut building.employment {
            entry.jobs.clear();
            entry.workers = 0;
        }
        building.employment[0].jobs =
            BTreeMap::from([("field_hands".into(), 5), ("fishermen".into(), 5)]);
        building.employment[0].workers = 10;
        building.employment[1].jobs.insert("fishermen".into(), 1);
        building.employment[1].workers = 1;
        trim_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            building,
            def,
            0,
        )
        .unwrap();
        assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&10));
        assert_eq!(building.employment[1].workers, 0);
        assert_eq!(place.pops[1].employment[0].workers, 0);
    }

    #[test]
    fn released_workers_skip_a_job_below_their_minimum() {
        let (mut rules, mut place) = fixture(100, "oats");
        rules
            .pop_types
            .iter_mut()
            .find(|pop| pop.id == "labourer")
            .unwrap()
            .min_wage_pm = 1000;
        place.pops[0].kind = "labourer".into();
        place.pops[0].workers = 10;
        place.pops[0].consumption.necessities_pm = 1000;
        place.pops[0].consumption.food_part_pm = 1000;
        place.prices_milli = rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect();
        assert!(
            super::super::wages::pop_minimum_wage(
                &rules,
                &place.prices_milli,
                &place.pops[0],
                "labourer"
            )
            .unwrap()
                > 0
        );
        let def = rules
            .buildings
            .iter()
            .find(|b| b.id == "monastery")
            .unwrap();
        let building = &mut place.buildings[0];
        building.method_levels = vec![2, 0];
        building.method_levels.resize(def.methods.len(), 0);
        for entry in &mut building.employment {
            entry.jobs.clear();
            entry.workers = 0;
        }
        building.employment[0].jobs =
            BTreeMap::from([("field_hands".into(), 5), ("fishermen".into(), 5)]);
        building.employment[0].workers = 10;
        building.wage_offers.insert("field_hands".into(), 0);
        trim_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            building,
            def,
            0,
        )
        .unwrap();
        assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&5));
        assert_eq!(building.employment[0].workers, 5);
    }

    #[test]
    fn released_fishermen_fill_new_field_hand_places() {
        let (rules, mut place) = fixture(100, "oats");
        let def = rules
            .buildings
            .iter()
            .find(|b| b.id == "monastery")
            .unwrap();
        place.pops[0].kind = "labourer".into();
        let count = place.buildings.len();
        for pop in &mut place.pops {
            pop.employment.resize(count, crate::Employment::default());
        }
        let building = &mut place.buildings[0];
        building.method_levels = vec![1, 0];
        building.method_levels.resize(def.methods.len(), 0);
        building.employment[0].jobs.clear();
        building.employment[0].jobs.insert("fishermen".into(), 5);
        building.employment[0].workers = 5;
        trim_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            building,
            def,
            0,
        )
        .unwrap();
        assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&5));
        assert_eq!(building.employment[0].workers, 5);
    }

    #[test]
    fn a_switch_releases_excess_job_workers_in_pop_order() {
        let (rules, mut place) = fixture(100, "oats");
        let definition = rules
            .buildings
            .iter()
            .find(|kind| kind.id == "monastery")
            .unwrap();
        let count = place.buildings.len();
        let building = &mut place.buildings[0];
        building.method_levels = vec![1, 0];
        building.method_levels.resize(definition.methods.len(), 0);
        for index in 0..2 {
            building.employment[index]
                .jobs
                .insert("field_hands".into(), 4);
            building.employment[index].workers = 4;
            place.pops[index]
                .employment
                .resize(count, crate::Employment::default());
        }
        trim_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings[0],
            definition,
            0,
        )
        .unwrap();
        assert_eq!(place.buildings[0].employment[0].jobs["field_hands"], 2);
        assert_eq!(place.buildings[0].employment[1].jobs["field_hands"], 3);
        assert_eq!(place.pops[1].employment[0].jobs["field_hands"], 3);
    }

    #[test]
    fn stocked_population_orders_leave_nine_hundred_after_other_levels() {
        let (mut rules, mut place) = fixture(3100, "oats");
        for building in &mut place.buildings {
            crate::tests::stock_fixture_upkeep(&rules, building);
        }
        crate::fixtures::without_byproducts(&mut rules);
        let oats = crate::tests::good_at(&rules, "oats");
        // Four thousand people require 4,000 of these test units per year at 2,400 kcal/day.
        rules.goods[oats].kcal = 876_000;
        rules
            .diet_profiles
            .insert("peasant".into(), BTreeMap::from([("oats".into(), 1000)]));
        place.pops[0].workers = 4000;
        place.pops[0].stock[oats] = 1_000_000;
        let want = wanted(&rules, &place, &BTreeMap::new(), 0, 0, 3, 1000).unwrap();
        assert_eq!(want.goods[oats], Fraction::integer(900));
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        farm.herds.clear();
        farm.methods.truncate(4);
        farm.methods[0].annual_output = BTreeMap::from([("oats".into(), 900)]);
        place.buildings[0].method_levels.truncate(4);
        place.buildings[0].production_carries.truncate(4);
        place.buildings[0].method_suitability.truncate(4);
        place.buildings[0].herds.clear();
        let land = LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 20)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 20_000)]),
            fertile_cells: 20,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 1,
            ..Default::default()
        };
        // This fixture values only the oats job; other goods have no value in the comparison.
        let mut prices = vec![0; rules.goods.len()];
        prices[oats] = 1;
        let result = test_look(&rules, &place, &land, 0, 3, &prices, &BTreeMap::new()).unwrap();
        let sea = result.moves.iter().find(|m| m.method == 1).unwrap();
        assert_eq!(sea.staying, Fraction::integer(900));
        let mut made = vec![Fraction::integer(0); rules.goods.len()];
        made[oats] = Fraction::integer(900);
        assert_eq!(value(&rules, &made, &want, &prices), Fraction::integer(900));
        assert_eq!(
            super::super::daily_market_orders(&rules, &place)
                .unwrap()
                .buy_units[oats],
            0
        );
    }

    #[test]
    fn other_wood_fills_the_job_before_heat_and_unwanted_turf_is_worth_nothing() {
        let (mut rules, mut place) = fixture(1, "hardwood");
        for building in &mut place.buildings {
            crate::tests::stock_fixture_upkeep(&rules, building);
        }
        crate::fixtures::without_byproducts(&mut rules);
        place.pops[0].workers = 200;
        rules
            .pop_types
            .iter_mut()
            .find(|p| p.id == "peasant")
            .unwrap()
            .fuel_need_milli_day = 1000;
        let jobs = BTreeMap::from([("hardwood".into(), 1)]);
        let want = wanted(&rules, &place, &jobs, 0, 0, 3, 1000).unwrap();
        let wood = crate::tests::good_at(&rules, "hardwood");
        assert_eq!(want.jobs[wood], Fraction::integer(0));
        assert_eq!(want.heat, Fraction::integer(73_000));
        let peat = crate::tests::good_at(&rules, "peat");
        let mut offered = vec![Fraction::integer(0); rules.goods.len()];
        offered[peat] = Fraction::integer(1);
        assert_eq!(
            value(&rules, &offered, &want, &vec![1; rules.goods.len()]),
            Fraction::integer(1)
        );
        rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "other")
            .unwrap()
            .methods[0]
            .annual_output
            .insert("hardwood".into(), 73_000);
        let one_heat = wanted(&rules, &place, &jobs, 0, 0, 3, 1000).unwrap();
        assert_eq!(one_heat.heat, Fraction::integer(1));
        assert_eq!(
            value(&rules, &offered, &one_heat, &vec![1; rules.goods.len()]),
            Fraction::integer(1)
        );
        rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "other")
            .unwrap()
            .methods[0]
            .annual_output
            .insert("hardwood".into(), 67_001);
        let six_thousand = wanted(&rules, &place, &jobs, 0, 0, 3, 1000).unwrap();
        assert_eq!(six_thousand.heat, Fraction::integer(6000));
        rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "other")
            .unwrap()
            .methods[0]
            .annual_output
            .insert("hardwood".into(), 73_001);
        let want = wanted(&rules, &place, &jobs, 0, 0, 3, 1000).unwrap();
        assert_eq!(want.heat, Fraction::integer(0));
        assert_eq!(
            value(&rules, &offered, &want, &vec![999; rules.goods.len()]),
            Fraction::integer(0)
        );
        // With no heat demand and no other wood, the job still values its load.
        place.pops[0].workers = 0;
        rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "other")
            .unwrap()
            .methods[0]
            .annual_output
            .insert("hardwood".into(), 0);
        let only_job = wanted(&rules, &place, &jobs, 0, 0, 3, 1000).unwrap();
        assert_eq!(only_job.heat, Fraction::integer(0));
        assert_eq!(only_job.jobs[wood], Fraction::integer(1));
        let mut wood_output = vec![Fraction::integer(0); rules.goods.len()];
        wood_output[wood] = Fraction::integer(1);
        assert_eq!(
            value(&rules, &wood_output, &only_job, &vec![1; rules.goods.len()]),
            Fraction::integer(1)
        );
    }

    #[test]
    fn two_paydays_are_added_before_the_demand_cap() {
        let (mut rules, place) = fixture(16, "oats");
        rules
            .seasons
            .insert("grain".into(), vec![500, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let building = &place.buildings[1];
        let def = definition(&rules, building).unwrap();
        let record = &building.level_records[0];
        let quantities = output(
            &rules,
            &place,
            building,
            def,
            &def.methods[0],
            record.ground.as_deref(),
            13,
            12,
            1000,
            true,
            None,
        )
        .unwrap();
        let oats = crate::tests::good_at(&rules, "oats");
        assert_eq!(quantities[oats], Fraction::integer(16));
        let mut want = Wanted {
            goods: vec![Fraction::integer(0); rules.goods.len()],
            jobs: vec![Fraction::integer(0); rules.goods.len()],
            heat: Fraction::integer(0),
        };
        want.goods[oats] = Fraction::integer(10);
        assert_eq!(
            value(&rules, &quantities, &want, &vec![1; rules.goods.len()]),
            Fraction::integer(10)
        );
    }

    #[test]
    fn herd_transition_enforces_the_hard_cap_and_adds_only_new_founders() {
        let (mut rules, mut place) = fixture(1, "oats");
        let farm_definition = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        farm_definition.herds.get_mut("cattle").unwrap().maximum = 12;
        let method = farm_definition
            .methods
            .iter()
            .position(|item| item.herding.as_deref() == Some("cattle"))
            .unwrap();
        let def = farm_definition.clone();
        let cattle = rules
            .herd_species
            .iter()
            .position(|item| item.animal == "cattle")
            .unwrap();
        let farm = &mut place.buildings[0];
        farm.method_levels = vec![0; def.methods.len()];
        farm.method_levels[method] = 1;
        farm.level_records = vec![crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            Some("pasture"),
            13,
        )];
        farm.herds.fill(0);
        farm.herds[cattle] = 30;
        let (heads, slaughter, founders, deaths) =
            switching_heads_for(&rules, farm, &def, &farm.method_levels, true, None).unwrap();
        assert_eq!(
            (
                heads[cattle],
                slaughter[cattle],
                founders[cattle],
                deaths[cattle]
            ),
            (24, 0, 0, 6)
        );
        farm.level_records.clear();
        farm.method_levels.fill(0);
        let (heads, slaughter, _, deaths) =
            switching_heads_for(&rules, farm, &def, &farm.method_levels, false, None).unwrap();
        assert_eq!(
            (heads[cattle], slaughter[cattle], deaths[cattle]),
            (30, 0, 0)
        );
        farm.herds[cattle] = 0;
        farm.level_records = vec![crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            Some("pasture"),
            13,
        )];
        farm.method_levels[method] = 1;
        let (heads, _, founders, _) = switching_heads_for(
            &rules,
            farm,
            &def,
            &farm.method_levels,
            true,
            Some(("cattle", 1)),
        )
        .unwrap();
        assert_eq!((heads[cattle], founders[cattle]), (2, 2));
        let mut prices = vec![1; rules.goods.len()];
        prices[crate::tests::good_at(&rules, "cattle")] = 240;
        assert_eq!(
            herd_loss(
                &rules,
                &vec![0; rules.herd_species.len()],
                &founders,
                &prices
            )
            .unwrap(),
            Fraction::integer(480)
        );
    }

    #[test]
    fn common_herd_does_not_raise_the_margin_and_gain_is_marginal() {
        let stay = Fraction::integer(100);
        let switch = Fraction::integer(150);
        let common = Fraction::integer(500);
        let lost = Fraction::integer(20);
        let staying = stay.add(&common.saturating_sub(&common));
        let switching = switch.add(&common.saturating_sub(&common));
        let threshold = staying
            .add(&staying.mul(&Fraction::ratio(200, 1000)))
            .add(&lost);
        assert_eq!(
            SignedFraction::difference(&switching, &threshold).magnitude,
            Fraction::integer(10)
        );
        assert!(SignedFraction::difference(&switching, &threshold).positive());
    }

    #[test]
    fn zero_quantity_value_matches_the_full_calculation_for_fuel_and_goods() {
        fn plain(
            rules: &Rules,
            quantities: &[Fraction],
            want: &Wanted,
            prices: &[u64],
        ) -> Fraction {
            let mut total = Fraction::integer(0);
            let mut heat = want.heat.clone();
            for (i, good) in rules.goods.iter().enumerate() {
                let fuel = good.category_supplied("fuel", 1);
                let count = if fuel > 0 {
                    let job = quantities[i].min(&want.jobs[i]);
                    let rest = quantities[i].saturating_sub(&job);
                    let supply = Fraction::ratio(fuel, 1000);
                    let for_heat = rest.min(&heat.div(&supply));
                    heat = heat.saturating_sub(&for_heat.mul(&supply));
                    job.add(&for_heat)
                } else {
                    quantities[i].min(&want.goods[i])
                };
                total = total.add(&count.mul(&Fraction::integer(u128::from(prices[i]))));
            }
            total
        }
        let mut rules = crate::tests::tiny_rules();
        rules.goods.truncate(1);
        let mut fuel = rules.goods[0].clone();
        fuel.tags = vec!["fuel".into()];
        fuel.supplies = BTreeMap::from([("fuel".into(), 700)]);
        rules.goods.push(fuel.clone());
        fuel.supplies.insert("fuel".into(), 400);
        rules.goods.push(fuel);
        let want = Wanted {
            goods: vec![Fraction::ratio(5, 3); 3],
            jobs: vec![Fraction::ratio(2, 3); 3],
            heat: Fraction::ratio(7, 5),
        };
        let choices = [
            Fraction::integer(0),
            Fraction::ratio(1, 2),
            Fraction::integer(3),
        ];
        for a in &choices {
            for b in &choices {
                for c in &choices {
                    let quantities = [a.clone(), b.clone(), c.clone()];
                    assert_eq!(
                        value(&rules, &quantities, &want, &[3, 5, 7]),
                        plain(&rules, &quantities, &want, &[3, 5, 7])
                    );
                }
            }
        }
    }

    #[test]
    fn fuel_fills_its_job_before_the_remaining_heat() {
        let mut rules = crate::tests::tiny_rules();
        rules.goods[0].id = "peat".into();
        rules.goods[0].tags = vec!["fuel".into()];
        rules.goods[0].supplies = BTreeMap::from([("fuel".into(), 700)]);
        let want = Wanted {
            goods: vec![Fraction::integer(0)],
            jobs: vec![Fraction::integer(1)],
            heat: Fraction::ratio(7, 10),
        };
        assert_eq!(
            value(&rules, &[Fraction::integer(1)], &want, &[100]),
            Fraction::integer(100)
        );
        assert_eq!(
            value(&rules, &[Fraction::integer(2)], &want, &[100]),
            Fraction::integer(200)
        );
        assert_eq!(
            value(&rules, &[Fraction::integer(3)], &want, &[100]),
            Fraction::integer(200)
        );
        rules.goods[0].supplies.clear();
        let default_heat = Wanted {
            goods: vec![Fraction::integer(0)],
            jobs: vec![Fraction::integer(1)],
            heat: Fraction::integer(1),
        };
        assert_eq!(
            value(&rules, &[Fraction::integer(2)], &default_heat, &[100]),
            Fraction::integer(200)
        );
    }

    #[test]
    fn rational_arithmetic_reduces_and_compares_without_overflow() {
        let half = Fraction::ratio(1, 2);
        let third = Fraction::ratio(1, 3);
        assert_eq!(half.add(&third), Fraction::ratio(5, 6));
        assert_eq!(half.sub(&third), Some(Fraction::ratio(1, 6)));
        assert_eq!(
            SignedFraction::difference(&third, &half).magnitude,
            Fraction::ratio(1, 6)
        );
        let big = Fraction::new(Big::new(u128::MAX).mul(&Big::new(u128::MAX)), Big::new(3));
        assert_eq!(
            big.mul(&Fraction::ratio(3, 1)),
            Fraction::new(Big::new(u128::MAX).mul(&Big::new(u128::MAX)), Big::new(1))
        );
    }
}

#[cfg(test)]
mod switch_step_tests {
    use super::*;
    use crate::tests::{farm_with, good_at, level, level_rules, shipped_production_fixture};
    use crate::{
        EconomyState, HerdYield, derive_level_sums, run_monthly_production,
        run_monthly_production_switching, validate_level_records,
    };
    use ck_sim::Canonical;

    const YEAR: u16 = 768;

    fn on(month: u8, year: u16) -> Date {
        Date {
            year,
            month,
            day: 1,
            hour: 12,
        }
    }

    /// The March fixture's rules and place, with the demand carried by a population that wants 100 oats and all the fuel it can
    /// get, since the monthly step has no jobs: a level's oats are worth 100 a year to it, and its wood 600.
    fn march() -> (Rules, EconomyState, LandCounts) {
        let mut rules = level_rules();
        // The march weighs the oats and the wood of its levels; their by-products have their own witness.
        crate::fixtures::without_byproducts(&mut rules);
        rules.fertility_reference_pm = 1000;
        rules
            .seasons
            .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0]);
        rules.seasons.insert(
            "hardwood".into(),
            vec![250, 250, 0, 0, 0, 0, 0, 0, 0, 0, 250, 250],
        );
        let oats = good_at(&rules, "oats");
        rules.goods[oats].hunger_centi = 36_500;
        rules
            .diet_profiles
            .insert("peasant".into(), BTreeMap::from([("oats".into(), 1000)]));
        rules
            .pop_types
            .iter_mut()
            .find(|p| p.id == "peasant")
            .unwrap()
            .fuel_need_milli_day = 1000;
        let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        def.herds.clear();
        def.methods.truncate(4);
        // These tests isolate generic capacity switching; retain a fixed-output sea method.
        def.methods[1].id = "test_sea".into();
        def.methods[1].resource = "sea".into();
        def.methods[1].suitability = "sea".into();
        def.methods[1].size_units = 5;
        def.methods[1].jobs[0].places = 10;
        def.methods[1].made_by.clear();
        def.methods[1].annual_output = BTreeMap::from([("white_fish".into(), 8000)]);
        def.methods[1].score_share_pm = BTreeMap::from([("white_fish".into(), 1000)]);
        def.methods[0].annual_output = BTreeMap::from([("oats".into(), 100)]);
        def.methods[2].annual_output = BTreeMap::from([("hardwood".into(), 600)]);
        let mut state = shipped_production_fixture(&rules);
        farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
        let place = &mut state.places[0];
        place.buildings.truncate(1);
        place.buildings[0].herds.fill(0);
        for pop in &mut place.pops {
            pop.workers = 0;
            pop.dependents = 0;
        }
        place.pops[0].workers = 100;
        let land = LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 10), ("forest".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
            fertile_cells: 10,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
            sea: 0,
            ..Default::default()
        };
        (rules, state, land)
    }

    fn step_at(
        rules: &Rules,
        state: &mut EconomyState,
        land: &LandCounts,
        date: Date,
        prices: u64,
    ) -> crate::ProductionLedger {
        // Settlement witnesses explicitly stage their candidate; cadence is covered separately.
        let place = &mut state.places[0];
        let price_vector = vec![prices; rules.goods.len()];
        for index in 0..place.buildings.len() {
            if place.buildings[index].planned_move.is_some() {
                continue;
            }
            let look = look_in_year_with_test_offers(
                rules,
                place,
                land,
                index,
                date.month,
                Some(date.year),
                &price_vector,
                &BTreeMap::new(),
            )
            .unwrap();
            if let Some(answer) = look.answer {
                let entry = &look.moves[answer];
                let fallback = MovePlan {
                    sources: vec![entry.level],
                    grounds: vec![entry.ground.clone()],
                };
                let selected = entry.plan.as_ref().unwrap_or(&fallback);
                let building = &place.buildings[index];
                let sources = selected
                    .sources
                    .iter()
                    .map(|number| {
                        let record = building
                            .level_records
                            .iter()
                            .find(|record| record.number == *number)
                            .unwrap();
                        super::super::PlannedSource {
                            number: record.number,
                            method: record.method,
                            ground: record.ground.clone(),
                        }
                    })
                    .collect();
                place.buildings[index].planned_move = Some(super::super::PlannedMove {
                    records_version: building.records_version,
                    sources,
                    target: u32::try_from(entry.method).unwrap(),
                    grounds: selected.grounds.clone(),
                });
            }
        }
        apply_plans(rules, state, land, date, prices)
    }

    fn apply_plans(
        rules: &Rules,
        state: &mut EconomyState,
        land: &LandCounts,
        date: Date,
        prices: u64,
    ) -> crate::ProductionLedger {
        let day = vec![vec![prices; rules.goods.len()]];
        let place_id = state.places[0].id.clone();
        run_monthly_production_switching(
            rules,
            state,
            date,
            &BTreeMap::new(),
            &BTreeMap::from([(place_id, land.clone())]),
            &day,
        )
        .unwrap()
    }

    fn step(
        rules: &Rules,
        state: &mut EconomyState,
        land: &LandCounts,
        date: Date,
    ) -> crate::ProductionLedger {
        step_at(rules, state, land, date, 1)
    }

    fn held(state: &EconomyState, good: usize) -> u64 {
        let place = &state.places[0];
        place.pops.iter().map(|p| p.stock[good]).sum::<u64>()
            + place.buildings.iter().map(|b| b.stock[good]).sum::<u64>()
    }

    fn methods(state: &EconomyState, building: usize) -> Vec<u32> {
        state.places[0].buildings[building]
            .level_records
            .iter()
            .map(|record| record.method)
            .collect()
    }

    #[test]
    fn planned_move_survives_save_and_drops_if_records_were_renumbered() {
        let (rules, mut state, land) = march();
        let farm = &mut state.places[0].buildings[0];
        farm.planned_move = Some(super::super::PlannedMove {
            records_version: farm.records_version,
            sources: vec![super::super::PlannedSource {
                number: 0,
                method: 0,
                ground: Some("pasture".into()),
            }],
            target: 2,
            grounds: vec![Some("forest".into())],
        });
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let mut reader = ck_sim::Reader::new(&bytes);
        let mut loaded = EconomyState::decode(&mut reader).unwrap();
        reader.finish().unwrap();
        assert_eq!(loaded.to_bytes().unwrap(), bytes);
        super::super::rehydrate_market_prices(&rules, &mut loaded).unwrap();
        let mut changed = loaded.clone();
        let building = &mut changed.places[0].buildings[0];
        let mut replacement = building.level_records[0].clone();
        replacement.number = 1;
        building.level_records.push(replacement);
        building.level_records.remove(0);
        building.level_records[0].number = 0;
        building.records_version += 1;
        apply_plans(&rules, &mut changed, &land, on(3, YEAR), 1);
        assert_eq!(methods(&changed, 0), vec![0]);
        assert!(changed.places[0].buildings[0].planned_move.is_none());
        apply_plans(&rules, &mut loaded, &land, on(3, YEAR), 1);
        assert_eq!(methods(&loaded, 0), vec![2]);
        assert_eq!(loaded.places[0].buildings[0].records_version, 1);
        assert!(loaded.places[0].buildings[0].planned_move.is_none());
    }

    #[test]
    fn a_decision_day_saves_a_move_until_the_next_first() {
        let (mut rules, mut state, land) = march();
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.look = LookCadence::Winter;
        let place = &mut state.places[0];
        place.id = "place19".into();
        place.month_opening_prices_milli = vec![1; rules.goods.len()];
        for method in &def.methods {
            for job in &method.jobs {
                place.buildings[0]
                    .wage_offers
                    .entry(job.id.clone())
                    .or_insert(0);
            }
        }
        let decision = Date {
            year: YEAR,
            month: 11,
            day: 14,
            hour: 12,
        };
        assert!(look_on_day(LookCadence::Winter, "place19", 0, decision).unwrap());
        plan_place_switches(&rules, place, &land, decision, 0).unwrap();
        assert_eq!(place.buildings[0].level_records[0].method, 0);
        assert!(place.buildings[0].planned_move.is_some());
        apply_plans(&rules, &mut state, &land, on(12, YEAR), 1);
        assert_eq!(methods(&state, 0), vec![2]);
        assert!(state.places[0].buildings[0].planned_move.is_none());
    }

    #[test]
    fn joint_daily_path_plans_a_farm_move_on_its_winter_day() {
        let (mut rules, mut state, land) = march();
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.look = LookCadence::Winter;
        let place = &mut state.places[0];
        place.id = "place19".into();
        place.month_opening_prices_milli = vec![1; rules.goods.len()];
        place.prices_milli = vec![1; rules.goods.len()];
        place.price_drift_carries = vec![0; rules.goods.len()];
        for method in &def.methods {
            for job in &method.jobs {
                place.buildings[0]
                    .wage_offers
                    .entry(job.id.clone())
                    .or_insert(0);
            }
        }
        for pop in &mut place.pops {
            pop.employment.truncate(place.buildings.len());
        }
        crate::tests::prepare_test_people(place);
        let cells = place
            .pops
            .iter()
            .map(|pop| pop.cells.clone())
            .collect::<Vec<_>>();
        let states = crate::disease::seed_place(
            &rules.diseases.disease,
            &cells,
            &mut ck_sim::Stream::new(0, "disease.place", ck_sim::GameTime::from_hours(0)),
            false,
        )
        .unwrap();
        for (pop, disease) in place.pops.iter_mut().zip(states) {
            pop.disease_state = disease;
        }
        for pop in &mut place.pops {
            pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
            pop.consumption.ticking_carries = vec![0; rules.goods.len()];
        }
        let id = place.id.clone();
        let named = BTreeMap::from([(
            id.clone(),
            vec![crate::population::Population::default(); place.pops.len()],
        )]);
        let shelter = BTreeMap::from([(id.clone(), 0)]);
        let neighbours = BTreeMap::from([(id.clone(), Vec::new())]);
        let lands = BTreeMap::from([(id, land)]);
        let empty = BTreeMap::new();
        let date = Date {
            year: YEAR,
            month: 11,
            day: 14,
            hour: 12,
        };
        assert!(look_on_day(LookCadence::Winter, "place19", 0, date).unwrap());
        crate::run_joint_daily_economy(
            &rules,
            &mut state,
            date,
            &crate::JointDailyInputs {
                named: &named,
                quality: &empty,
                shelter: &shelter,
                recruitment: &neighbours,
                disease_neighbours: &neighbours,
                disease_sea_neighbours: &neighbours,
                land: &lands,
                trade: &neighbours,
                degree_hours: &shelter,
                seed: 0,
                latitudes: &BTreeMap::new(),
                marriage_law: false,
            },
        )
        .unwrap();
        assert_eq!(methods(&state, 0), vec![0]);
        assert!(
            state.places[0].buildings[0].planned_move.is_some(),
            "the joint path must perform the scheduled look"
        );
    }

    #[test]
    fn a_planned_opening_is_dropped_when_its_free_capacity_is_taken() {
        let (rules, mut state, land) = march();
        let building = &mut state.places[0].buildings[0];
        building.units += 5;
        building.planned_move = Some(super::super::PlannedMove {
            records_version: building.records_version,
            sources: Vec::new(),
            target: 2,
            grounds: vec![Some("forest".into())],
        });
        building.units -= 5;
        apply_plans(&rules, &mut state, &land, on(3, YEAR), 1);
        assert_eq!(methods(&state, 0), vec![0]);
        assert!(state.places[0].buildings[0].planned_move.is_none());
    }

    #[test]
    fn a_non_growing_move_is_mature_and_drops_old_accounts() {
        let (rules, mut state, land) = march();
        crate::tests::stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
        let oats = good_at(&rules, "oats");
        let wood = good_at(&rules, "hardwood");
        state.places[0].buildings[0].level_records[0]
            .unpaid_work
            .insert("oats".into(), Big::new(50 * 144_000));
        let mut baseline = state.clone();
        run_monthly_production(&rules, &mut baseline, on(3, YEAR)).unwrap();
        step(&rules, &mut state, &land, on(3, YEAR));
        let farm = &state.places[0].buildings[0];
        assert_eq!(
            farm.level_records,
            vec![LevelRecord {
                paused: false,
                number: 0,
                method: 2,
                ground: Some("forest".into()),
                paydays: 13,
                unpaid_work: BTreeMap::new(),
                upkeep_year: BTreeMap::new(),
                last_switch: Some((YEAR, 3)),
                byproduct_carries: BTreeMap::new(),
                paydays_at_pause: None,
                paused_month: None,
            }]
        );
        assert_eq!(farm.method_levels, vec![0, 0, 1, 0]);
        let def = definition(&rules, farm).unwrap();
        assert_eq!(
            (
                farm.method_suitability.clone(),
                farm.herd_grazing_sums.clone()
            ),
            derive_level_sums(&rules, def, &farm.level_records).unwrap()
        );
        // The building's levels, workers, carries, wage history and stores are as the month's production left them.
        let base = &baseline.places[0].buildings[0];
        assert_eq!(
            (
                farm.levels,
                &farm.employment,
                &farm.production_carries,
                &farm.wage_history,
                &farm.paid_history,
                &farm.paid_years,
                &farm.wage_offers,
                &farm.fee_pending,
                &farm.stock,
            ),
            (
                base.levels,
                &base.employment,
                &base.production_carries,
                &base.wage_history,
                &base.paid_history,
                &base.paid_years,
                &base.wage_offers,
                &base.fee_pending,
                &base.stock,
            )
        );
        // What the level had worked for and not been paid is gone, and nothing was paid for it.
        assert_eq!(held(&state, oats), held(&baseline, oats));
        validate_level_records(&rules, &BTreeMap::new(), &state).unwrap();
        // The level is paid nothing on 1 April, and in November seven twelfths of its month of wood; it does not move again.
        let mut paid = Vec::new();
        for month in 4..=12_u8 {
            let ledger = step(&rules, &mut state, &land, on(month, YEAR));
            let record = &state.places[0].buildings[0].level_records[0];
            assert_eq!(
                (record.method, record.last_switch, record.paydays),
                (2, Some((YEAR, 3)), 13)
            );
            assert_eq!(ledger.produced[oats], 0, "month {month}: no crop");
            paid.push(ledger.produced[wood]);
        }
        assert_eq!(paid[0], 0, "April");
        assert_eq!(
            (paid[7], paid[8]),
            (149, 150),
            "mature wood after its own upkeep"
        );
    }

    #[test]
    fn a_level_that_switched_this_year_is_not_tried_and_is_tried_again_in_the_next() {
        let (rules, state, land) = march();
        let prices = vec![1; rules.goods.len()];
        for (switched, tried) in [
            (Some((YEAR, 3)), false),
            (Some((YEAR - 1, 12)), true),
            (None, true),
        ] {
            let mut case = state.clone();
            case.places[0].buildings[0].level_records[0].last_switch = switched;
            let looked = look_in_year_with_test_offers(
                &rules,
                &case.places[0],
                &land,
                0,
                3,
                Some(YEAR),
                &prices,
                &BTreeMap::new(),
            )
            .unwrap();
            assert_eq!(!looked.moves.is_empty(), tried, "{switched:?}");
            step(&rules, &mut case, &land, on(3, YEAR));
            assert_eq!(methods(&case, 0) == vec![2], tried, "{switched:?}");
            let record = &case.places[0].buildings[0].level_records[0];
            assert_eq!(
                record.last_switch,
                if tried { Some((YEAR, 3)) } else { switched }
            );
        }
    }

    #[test]
    fn a_switch_unlocks_next_month_and_across_december() {
        let (rules, mut state, land) = march();
        let prices = vec![1; rules.goods.len()];
        for (stamp, year, month, eligible) in [
            ((YEAR, 5), YEAR, 5, false),
            ((YEAR, 5), YEAR, 6, true),
            ((YEAR, 12), YEAR + 1, 1, true),
        ] {
            state.places[0].buildings[0].level_records[0].last_switch = Some(stamp);
            let result = look_in_year_with_test_offers(
                &rules,
                &state.places[0],
                &land,
                0,
                month,
                Some(year),
                &prices,
                &BTreeMap::new(),
            )
            .unwrap();
            assert_eq!(
                !result.moves.is_empty(),
                eligible,
                "{stamp:?} at {year}-{month}"
            );
        }
    }

    #[test]
    fn equal_size_look_groups_records_and_picks_the_lower_unpaid_account() {
        let (rules, mut state, mut land) = march();
        land.land_cells.insert("forest".into(), 8);
        farm_with(
            &rules,
            &mut state,
            vec![
                level(0, 0, Some("pasture"), 13),
                level(1, 0, Some("pasture"), 13),
            ],
        );
        state.places[0].buildings[0].herds.fill(0);
        state.places[0].buildings[0].level_records[1]
            .unpaid_work
            .insert("oats".into(), Big::new(50 * 144_000));
        let prices = vec![1; rules.goods.len()];
        let result = look_in_year_with_test_offers(
            &rules,
            &state.places[0],
            &land,
            0,
            3,
            Some(YEAR),
            &prices,
            &BTreeMap::new(),
        )
        .unwrap();
        assert!(
            result
                .moves
                .iter()
                .any(|entry| entry.method == 2 && entry.level == 0)
        );
        assert!(
            !result
                .moves
                .iter()
                .any(|entry| entry.method == 2 && entry.level == 1)
        );
        let best = &result.moves[result.answer.unwrap()];
        assert_eq!((best.method, best.level), (2, 0));
    }

    #[test]
    fn two_levels_that_pass_move_one_a_month_the_larger_surplus_first() {
        let (rules, mut state, mut land) = march();
        land.land_cells.insert("forest".into(), 8);
        farm_with(
            &rules,
            &mut state,
            vec![
                level(0, 0, Some("pasture"), 13),
                level(1, 0, Some("pasture"), 13),
            ],
        );
        state.places[0].buildings[0].herds.fill(0);
        state.places[0].buildings[0].level_records[0]
            .unpaid_work
            .insert("oats".into(), Big::new(50 * 144_000));
        step(&rules, &mut state, &land, on(3, YEAR));
        assert_eq!(
            methods(&state, 0),
            vec![0, 2],
            "level 1, with nothing unpaid, has the larger surplus"
        );
        step(&rules, &mut state, &land, on(4, YEAR));
        assert_eq!(
            methods(&state, 0),
            vec![2, 2],
            "level 0 is looked at again in April, with level 1 among the other levels"
        );
        let years: Vec<_> = state.places[0].buildings[0]
            .level_records
            .iter()
            .map(|record| record.last_switch)
            .collect();
        assert_eq!(years, vec![Some((YEAR, 4)), Some((YEAR, 3))]);
    }

    /// Two farms in one place, the earlier first, each with one level at sea and fish nobody wants.
    fn two_farms(rooms: u64) -> (Rules, EconomyState, LandCounts) {
        let (mut rules, mut state, mut land) = march();
        let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        def.methods[1].annual_output = BTreeMap::from([("white_fish".into(), 1)]);
        farm_with(&rules, &mut state, vec![level(0, 1, None, 13)]);
        let mut second = state.places[0].buildings[0].clone();
        second.employment[0].workers = 10;
        state.places[0].buildings.push(second);
        state.places[0].pops[0].workers = 200;
        // Rent room: each land level of a farm costs 2,000.
        land.fertility_pm = BTreeMap::from([("pasture".into(), rooms * 2000)]);
        land.land_cells.remove("forest");
        land.fertile_cells = 10;
        (rules, state, land)
    }

    #[test]
    fn separately_planned_moves_use_the_shared_look_day_snapshot() {
        // Both decisions are staged before either is applied; neither can see the other's future output.
        let (mut rules, mut state, mut land) = march();
        crate::tests::stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
        let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        // This synthetic method grows, to exercise the slow-output forecast.
        def.methods[3].grows = true;
        def.methods[3].annual_output = BTreeMap::from([("peat".into(), 600)]);
        rules
            .pop_types
            .iter_mut()
            .find(|p| p.id == "peasant")
            .unwrap()
            .fuel_need_milli_day = 100;
        let mut second = state.places[0].buildings[0].clone();
        second.employment[0].workers = 10;
        state.places[0].buildings.push(second);
        // Four people burn 146 of heat a year. A level that moves to turf at 1 March is paid 225 of peat in its first year (the
        // slow start), which gives 157 of heat: the first level's coming output is all the place wants.
        state.places[0].pops[0].workers = 4;
        state.places[0].buildings[0].employment[0].workers = 10;
        land.land_cells = BTreeMap::from([("pasture".into(), 10), ("bog".into(), 8)]);
        land.fertility_pm = BTreeMap::from([("pasture".into(), 10_000)]);
        let mut roomy = state.clone();
        step(&rules, &mut state, &land, on(3, YEAR));
        assert_eq!(
            (methods(&state, 0), methods(&state, 1)),
            (vec![3], vec![3]),
            "both earlier decisions remain valid when land is available"
        );
        // With the place wanting twice the heat both levels move: it is the want, not the room, that stopped the second.
        roomy.places[0].pops[0].workers = 8;
        step(&rules, &mut roomy, &land, on(3, YEAR));
        assert_eq!((methods(&roomy, 0), methods(&roomy, 1)), (vec![3], vec![3]));
    }

    #[test]
    fn planned_moves_recheck_shared_land_in_building_order() {
        for (rooms, expected) in [
            (0, (vec![1], vec![1])),
            (1, (vec![0], vec![1])),
            (2, (vec![0], vec![0])),
        ] {
            let (rules, mut state, land) = two_farms(rooms);
            for building in &mut state.places[0].buildings {
                building.planned_move = Some(super::super::PlannedMove {
                    records_version: building.records_version,
                    sources: vec![super::super::PlannedSource {
                        number: 0,
                        method: 1,
                        ground: None,
                    }],
                    target: 0,
                    grounds: vec![Some("pasture".into())],
                });
            }
            apply_plans(&rules, &mut state, &land, on(3, YEAR), 1);
            assert_eq!(
                (methods(&state, 0), methods(&state, 1)),
                expected,
                "rooms: {rooms}"
            );
            assert!(
                state.places[0]
                    .buildings
                    .iter()
                    .all(|building| building.planned_move.is_none())
            );
        }
    }

    #[test]
    fn two_wood_methods_of_different_names_share_the_forests_cells() {
        // A second building type that is the farm under another name, with its wood method under another name too: the two take
        // cells from the same forest, and the earlier building gets the last four.
        let (mut rules, mut state, mut land) = march();
        let mut other = rules
            .buildings
            .iter()
            .find(|b| b.id == "farm")
            .unwrap()
            .clone();
        other.id = "farm2".into();
        other.methods[2].id = "wood_focus2".into();
        rules.buildings.push(other);
        rules
            .footprint_m2_per_unit
            .insert("farm2".into(), rules.footprint_m2_per_unit["farm"]);
        rules
            .housing_class
            .insert("farm2".into(), rules.housing_class["farm"].clone());
        rules
            .housing_milli_per_unit
            .insert("farm2".into(), rules.housing_milli_per_unit["farm"]);
        let mut second = state.places[0].buildings[0].clone();
        second.kind = "farm2".into();
        state.places[0].buildings.push(second);
        state.places[0].pops[0].workers = 200;
        land.land_cells.insert("forest".into(), 4);
        step(&rules, &mut state, &land, on(3, YEAR));
        assert_eq!(
            (methods(&state, 0), methods(&state, 1)),
            (vec![2], vec![0]),
            "four forest cells are one wood level, whatever its method is called"
        );
        // With eight cells both move.
        let mut roomy = state.clone();
        for building in &mut roomy.places[0].buildings {
            let record = &mut building.level_records[0];
            record.method = 0;
            record.ground = Some("pasture".into());
            record.last_switch = None;
            record.paydays = 13;
            building.method_levels = vec![1, 0, 0, 0];
            building.method_suitability = state.places[0].buildings[1].method_suitability.clone();
        }
        let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        for building in &mut roomy.places[0].buildings {
            (building.method_suitability, building.herd_grazing_sums) =
                derive_level_sums(&rules, def, &building.level_records).unwrap();
        }
        land.land_cells.insert("forest".into(), 8);
        step(&rules, &mut roomy, &land, on(3, YEAR));
        assert_eq!((methods(&roomy, 0), methods(&roomy, 1)), (vec![2], vec![2]));
    }

    /// The surplus the look finds for the level's move to wood on this state, as (negative, numerator, denominator).
    fn wood_surplus(
        rules: &Rules,
        state: &EconomyState,
        land: &LandCounts,
        month: u8,
    ) -> (bool, u128, u128) {
        let looked = look_in_year_with_test_offers(
            rules,
            &state.places[0],
            land,
            0,
            month,
            Some(YEAR),
            &vec![1; rules.goods.len()],
            &BTreeMap::new(),
        )
        .unwrap();
        let item = looked.moves.iter().find(|m| m.method == 2).unwrap();
        (
            item.surplus.negative,
            item.surplus.magnitude.numerator.to_u128().unwrap(),
            item.surplus.magnitude.denominator.to_u128().unwrap(),
        )
    }

    #[test]
    fn a_level_waits_for_the_harvest_is_paid_its_crop_and_then_moves() {
        // Wood is worth 500 from 1 August. The level has worked 13,200,000 144,000ths of oats (91 and two thirds) and not been
        // paid, and in September it is paid its whole crop.
        let (mut rules, mut state, land) = march();
        crate::tests::stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
        // A growing candidate keeps the slow-start cost in this harvest witness.
        let wood = &mut rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "farm")
            .unwrap()
            .methods[2];
        wood.grows = true;
        wood.annual_output.insert("hardwood".into(), 500);
        let oats = good_at(&rules, "oats");
        // The month's production adds to the account, so what is seeded is what makes the account 13,200,000 afterwards.
        let mut probe = state.clone();
        run_monthly_production(&rules, &mut probe, on(8, YEAR)).unwrap();
        let worked = probe.places[0].buildings[0].level_records[0].unpaid_work["oats"]
            .to_u128()
            .unwrap();
        assert!(worked < 13_200_000);
        state.places[0].buildings[0].level_records[0]
            .unpaid_work
            .insert("oats".into(), Big::new(13_200_000 - worked));
        step(&rules, &mut state, &land, on(8, YEAR));
        assert_eq!(methods(&state, 0), vec![0], "no move on 1 August");
        assert_eq!(
            state.places[0].buildings[0].level_records[0].unpaid_work["oats"],
            Big::new(13_200_000)
        );
        assert_eq!(
            wood_surplus(&rules, &state, &land, 8),
            (true, 70_487, 3_000),
            "the surplus includes the forecast upkeep cost"
        );
        // The September payday pays the crop. A later look sees no unpaid work and can plan the move.
        let mut paid = state.clone();
        let ledger = run_monthly_production(&rules, &mut paid, on(9, YEAR)).unwrap();
        assert_eq!(ledger.produced[oats], 100, "the whole crop is paid");
        assert_eq!(
            paid.places[0].buildings[0].level_records[0].unpaid_work["oats"],
            Big::default()
        );
        assert_eq!(
            wood_surplus(&rules, &paid, &land, 9),
            (false, 79_513, 3_000)
        );
        let ledger = apply_plans(&rules, &mut state, &land, on(9, YEAR), 1);
        assert_eq!(ledger.produced[oats], 100, "the crop is paid once");
        assert_eq!(
            methods(&state, 0),
            vec![0],
            "without an earlier plan it stays"
        );
        assert_eq!(held(&state, oats), held(&paid, oats));
    }

    #[test]
    fn a_field_on_forest_releases_its_share_but_wood_then_uses_the_joint_budget() {
        // The only ground is four forest cells. A field and a wood level each use the whole joint budget, so releasing the field
        // admits wood, but the later building cannot add another field after wood claims all four cells.
        let (mut rules, mut state, mut land) = march();
        rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "farm")
            .unwrap()
            .methods[1]
            .annual_output = BTreeMap::from([("white_fish".into(), 1)]);
        farm_with(&rules, &mut state, vec![level(0, 0, Some("forest"), 13)]);
        let mut second = state.places[0].buildings[0].clone();
        second.employment[0].workers = 10;
        {
            let record = &mut second.level_records[0];
            record.method = 1;
            record.ground = None;
            record.unpaid_work = BTreeMap::new();
            second.method_levels = vec![0, 1, 0, 0];
        }
        let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        (second.method_suitability, second.herd_grazing_sums) =
            derive_level_sums(&rules, def, &second.level_records).unwrap();
        state.places[0].buildings.push(second);
        state.places[0].pops[0].workers = 200;
        land.land_cells = BTreeMap::from([("forest".into(), 4)]);
        land.fertility_pm = BTreeMap::from([("forest".into(), 2000)]);
        land.fertile_cells = 4;
        // Before the move the field holds the room: the second building cannot try the field.
        let blocked = look_in_year_with_test_offers(
            &rules,
            &state.places[0],
            &land,
            1,
            3,
            Some(YEAR),
            &vec![1; rules.goods.len()],
            &BTreeMap::new(),
        )
        .unwrap();
        assert!(blocked.moves.iter().all(|m| m.method != 0));
        step(&rules, &mut state, &land, on(3, YEAR));
        let first = &state.places[0].buildings[0];
        assert_eq!(first.level_records[0].method, 2);
        assert_eq!(first.level_records[0].ground.as_deref(), Some("forest"));
        assert_eq!(first.method_levels, vec![0, 0, 1, 0]);
        // The later building stays at sea: wood now owns the terrain's full share.
        let later = &state.places[0].buildings[1];
        assert_eq!(later.level_records[0].method, 1);
        assert_eq!(later.level_records[0].ground, None);
        assert_eq!(later.method_levels, vec![0, 1, 0, 0]);
    }

    #[test]
    fn the_sea_is_not_used_up_by_a_move_to_it_and_needs_one_sea_cell() {
        let (mut rules, mut state, mut land) = march();
        let fish = good_at(&rules, "white_fish");
        rules.goods[fish].hunger_centi = 36_500;
        rules.diet_profiles.insert(
            "peasant".into(),
            BTreeMap::from([("white_fish".into(), 1000)]),
        );
        let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        def.methods[1].annual_output = BTreeMap::from([("white_fish".into(), 100)]);
        farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
        let mut second = state.places[0].buildings[0].clone();
        second.employment[0].workers = 10;
        state.places[0].buildings.push(second);
        state.places[0].pops[0].workers = 200;
        land.land_cells.remove("forest");
        // With no sea cell in the catchment neither level is tried at sea and neither moves.
        step(&rules, &mut state.clone(), &land, on(3, YEAR));
        let mut dry = state.clone();
        step(&rules, &mut dry, &land, on(3, YEAR));
        assert_eq!((methods(&dry, 0), methods(&dry, 1)), (vec![0], vec![0]));
        // With one sea cell the earlier building's level moves, and the later building's look still finds the sea open.
        land.sea = 1;
        step(&rules, &mut state, &land, on(3, YEAR));
        assert_eq!((methods(&state, 0), methods(&state, 1)), (vec![1], vec![1]));
        for building in &state.places[0].buildings {
            assert_eq!(building.level_records[0].ground, None);
        }
        assert_eq!(land.sea, 1);
    }

    /// A farm of ten levels on mixed farming with a herd of cattle that gives three goods, fish wanted so that a level passes
    /// for the sea, no births or deaths, and prices that make a posted wage show.
    fn culling(head: u64) -> (Rules, EconomyState, LandCounts, usize) {
        let mut rules = level_rules();
        rules.fertility_reference_pm = 1000;
        for species in &mut rules.herd_species {
            species.births_pm_year = 0;
            species.deaths_pm_year = 0;
        }
        let cattle = rules
            .herd_species
            .iter()
            .position(|s| s.animal == "cattle")
            .unwrap();
        rules.herd_species[cattle].yields.push(HerdYield {
            good: "mutton".into(),
            units: 5,
        });
        let fish = good_at(&rules, "white_fish");
        rules.goods[fish].hunger_centi = 36_500;
        rules.diet_profiles.insert(
            "peasant".into(),
            BTreeMap::from([("white_fish".into(), 1000)]),
        );
        let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        def.herds.retain(|name, _| name == "cattle");
        def.methods.retain(|method| {
            method
                .herding
                .as_ref()
                .is_none_or(|species| species == "cattle")
        });
        for method in &mut def.methods {
            method.recipes.retain(|recipe| match &recipe.input {
                super::super::RecipeInput::Good(_) | super::super::RecipeInput::Class(_) => true,
                super::super::RecipeInput::Milk(species)
                | super::super::RecipeInput::Butcher(species)
                | super::super::RecipeInput::Shear(species) => species == "cattle",
            });
        }
        def.methods.retain(|method| {
            method.herding.is_some()
                || !method.recipes.is_empty()
                || !method.annual_output.is_empty()
        });
        def.methods[0].annual_output = BTreeMap::from([("oats".into(), 100)]);
        def.methods[1].id = "test_sea".into();
        def.methods[1].resource = "sea".into();
        def.methods[1].suitability = "sea".into();
        def.methods[1].size_units = 5;
        def.methods[1].jobs[0].places = 10;
        def.methods[1].made_by.clear();
        def.methods[1].annual_output = BTreeMap::from([("white_fish".into(), 8000)]);
        def.methods[1].score_share_pm = BTreeMap::from([("white_fish".into(), 1000)]);
        let mut state = shipped_production_fixture(&rules);
        farm_with(
            &rules,
            &mut state,
            (0..10).map(|n| level(n, 0, Some("pasture"), 13)).collect(),
        );
        let place = &mut state.places[0];
        place.buildings.truncate(1);
        place.buildings[0].herds.fill(0);
        place.buildings[0].herds[cattle] = head;
        for pop in &mut place.pops {
            pop.workers = 0;
            pop.dependents = 0;
        }
        place.pops[0].workers = 20_000;
        place.prices_milli = vec![1000; rules.goods.len()];
        let land = LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 40)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 40_000)]),
            fertile_cells: 40,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 40)]),
            sea: 1,
            ..Default::default()
        };
        (rules, state, land, cattle)
    }

    #[test]
    fn a_roomless_herd_stays_without_automatic_slaughter_after_a_switch() {
        let (rules, state, land, cattle) = culling(118);
        let (beef, hides, mutton, oats) = (
            good_at(&rules, "beef"),
            good_at(&rules, "hides"),
            good_at(&rules, "mutton"),
            good_at(&rules, "oats"),
        );
        let september = on(9, YEAR);
        let mut baseline = state.clone();
        let paid = run_monthly_production(&rules, &mut baseline, september).unwrap();
        let mut moved = state.clone();
        let ledger = step_at(&rules, &mut moved, &land, september, 1000);
        // One level moves to fishing; the roomless herd has only payday's natural deaths.
        assert_eq!(methods(&moved, 0).iter().filter(|m| **m == 1).count(), 1);
        assert_eq!(
            moved.places[0].buildings[0].herds[cattle],
            baseline.places[0].buildings[0].herds[cattle]
        );
        assert_eq!(ledger.herd_slaughter[cattle], 0);
        assert_eq!(ledger.places[0].herd_slaughter[cattle], 0);
        assert_eq!(ledger.herd_arrivals[cattle], 0);
        // No carcass or hide appears merely because the level moved.
        for good in [beef, hides, mutton] {
            assert_eq!(ledger.produced[good], paid.produced[good], "{good}");
            assert_eq!(
                held(&moved, good) + ledger.lost[good],
                held(&baseline, good) + paid.lost[good],
                "{good}"
            );
        }
        // The crop was paid once at payday and not again.
        assert_eq!(ledger.produced[oats], paid.produced[oats]);
        // Payday's split, carried on: the posted wage, paid heads and year are what payday posted.
        let after = &moved.places[0].buildings[0];
        let before = &baseline.places[0].buildings[0];
        assert_eq!(
            (&after.wage_history, &after.paid_history, &after.paid_years),
            (
                &before.wage_history,
                &before.paid_history,
                &before.paid_years
            )
        );
        // The farm's overhead is a tenth: 900 of every thousand go to wages, the rest is passed on.
        assert_eq!(after.wage_arrears, before.wage_arrears);
        assert_eq!(after.fee_pending[beef], 0);
        // The herd adds up for the pass, for the place and kind.
        let place = &ledger.places[0];
        assert_eq!(
            place.herds_before[cattle] + place.herd_births[cattle] + place.herd_arrivals[cattle],
            place.herds_after[cattle] + place.herd_deaths[cattle] + place.herd_slaughter[cattle]
        );
        // With 100 head nothing is slaughtered.
        let (rules, mut small, land, cattle) = culling(100);
        let ledger = step_at(&rules, &mut small, &land, september, 1000);
        assert_eq!(
            small.places[0].buildings[0].herds[cattle] + ledger.herd_deaths[cattle],
            100
        );
        assert_eq!(ledger.herd_slaughter[cattle], 0);
        assert_eq!(ledger.produced[beef], 0);
    }

    #[test]
    fn a_roomless_switch_is_not_a_second_payday() {
        let (rules, state, land, _) = culling(118);
        let beef = good_at(&rules, "beef");
        let september = on(9, YEAR);
        let mut baseline = state.clone();
        run_monthly_production(&rules, &mut baseline, september).unwrap();
        let mut moved = state.clone();
        step_at(&rules, &mut moved, &land, september, 1000);
        let (after, before) = (
            &moved.places[0].buildings[0],
            &baseline.places[0].buildings[0],
        );
        // A cull creates no new wage or claim.
        assert_eq!(after.wage_arrears, before.wage_arrears);
        assert_eq!(after.wage_current, before.wage_current);
        assert_eq!(after.production_carries, before.production_carries);
        assert_eq!(
            after.last_made, before.last_made,
            "a switch cull is not payday output"
        );
        assert_eq!(held(&moved, beef), held(&baseline, beef));
    }

    /// The cull fixture made ready for the whole daily step: valid price, pop and employment dimensions.
    fn daily_culling(head: u64) -> (Rules, EconomyState, LandCounts, usize) {
        let (rules, mut state, land, cattle) = culling(head);
        let place = &mut state.places[0];
        place.price_drift_carries = vec![0; rules.goods.len()];
        for pop in &mut place.pops {
            pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
            pop.consumption.ticking_carries = vec![0; rules.goods.len()];
            pop.employment.truncate(1);
            pop.consumption.necessities_pm = 1000;
            pop.consumption.niceties_pm = 1000;
            pop.consumption.luxuries_pm = 1000;
        }
        place.pops[0].workers = 24_000;
        place.pops[0].employment = vec![place.buildings[0].employment[0].clone()];
        (rules, state, land, cattle)
    }

    #[test]
    fn a_roomless_switch_creates_no_carcass_stock_or_wage_claims() {
        let (rules, state, land, _) = culling(118);
        let mut baseline = state.clone();
        run_monthly_production(&rules, &mut baseline, on(9, YEAR)).unwrap();
        let mut moved = state;
        let ledger = step_at(&rules, &mut moved, &land, on(9, YEAR), 1000);
        for good in [
            good_at(&rules, "beef"),
            good_at(&rules, "mutton"),
            good_at(&rules, "hides"),
        ] {
            assert_eq!(
                held(&moved, good) + ledger.lost[good],
                held(&baseline, good)
            );
        }
        assert_eq!(
            moved.places[0].buildings[0].wage_arrears,
            baseline.places[0].buildings[0].wage_arrears
        );
    }

    #[test]
    fn a_roomless_switch_creates_no_overflow_or_wage() {
        let (rules, mut state, land, _) = culling(118);
        let beef = good_at(&rules, "beef");
        state.places[0].pops[0].workers = 40;
        state.places[0].pops[0].stock[beef] = 1_000;
        let mut baseline = state.clone();
        run_monthly_production(&rules, &mut baseline, on(9, YEAR)).unwrap();
        let mut moved = state;
        let ledger = step_at(&rules, &mut moved, &land, on(9, YEAR), 1000);
        let place = &moved.places[0];
        assert_eq!(
            place.pops.iter().map(|p| p.stock[beef]).collect::<Vec<_>>(),
            vec![1_000, 0, 0],
            "the cull pays no wages"
        );
        assert_eq!(place.buildings[0].stock[beef], 0);
        assert_eq!(ledger.lost[beef], 0);
        assert_eq!(place.counters.current.lost[beef], 0);
        assert_eq!(place.pops[0].counters.current.losses, 0);
        assert_eq!(ledger.produced[beef], 0);
        assert_eq!(held(&moved, beef), 1_000);
        // The wage carry stands and the posted pay is what payday posted.
        let farm = &place.buildings[0];
        let before = &baseline.places[0].buildings[0];
        assert_eq!(farm.wage_arrears, before.wage_arrears);
        assert_eq!(
            (&farm.wage_history, &farm.paid_history, &farm.paid_years),
            (
                &before.wage_history,
                &before.paid_history,
                &before.paid_years
            )
        );
    }

    #[test]
    fn roomless_deaths_and_emergency_butchering_are_two_ledgers() {
        let (rules, mut state, land, cattle) = daily_culling(118);
        state.places[0].pops[0].consumption.necessities_pm = 400;
        state.places[0].pops[0].workers = 60_000;
        crate::tests::prepare_test_people(&mut state.places[0]);
        let lands = BTreeMap::from([("fixture".to_owned(), land)]);
        let mut day = state.clone();
        let ledger = crate::run_daily_economy_with_land(
            &rules,
            &mut day,
            on(9, YEAR),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &lands,
        )
        .unwrap();
        // The production pass records natural deaths; emergency slaughter belongs to the later daily ledger.
        assert_eq!(ledger.herd_slaughter[cattle], 0);
        let place = &ledger.places[0];
        assert_eq!(place.herds_before[cattle], 118);
        assert_eq!(place.herds_after[cattle], 109);
        assert_eq!(
            place.herds_before[cattle] + place.herd_births[cattle] + place.herd_arrivals[cattle],
            place.herds_after[cattle] + place.herd_deaths[cattle] + place.herd_slaughter[cattle]
        );
        // The day's own ledger starts from the herd surviving payday.
        let eating = ledger.daily_consumption.as_ref().unwrap();
        assert_eq!(eating.herds_before[cattle], 109);
        assert!(eating.herd_slaughter[cattle] > 0);
        assert_eq!(
            eating.herds_before[cattle] - eating.herd_slaughter[cattle],
            eating.herds_after[cattle]
        );
        assert_eq!(
            day.places[0].buildings[0].herds[cattle],
            eating.herds_after[cattle]
        );
    }

    #[test]
    fn founders_arrive_in_a_herd_that_has_none_and_are_not_births() {
        let (rules, mut state, _, cattle) = culling(0);
        let (first, second) = switch_sea_levels_to_cattle(&rules, &mut state);
        assert_eq!(
            first.herd_arrivals[cattle], 10,
            "two founders for each of five new records"
        );
        assert_eq!(first.herd_births[cattle], 0);
        assert_eq!(
            second.herd_arrivals[cattle], 0,
            "an existing herd gets no founders"
        );
        assert_eq!(state.places[0].buildings[0].herds[cattle], 10);
    }

    #[test]
    fn a_founder_herd_respects_the_hard_cap() {
        let (mut rules, mut state, _, cattle) = culling(0);
        rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap()
            .herds
            .get_mut("cattle")
            .unwrap()
            .maximum = 1;
        let (first, _) = switch_sea_levels_to_cattle(&rules, &mut state);
        assert_eq!(first.herd_arrivals[cattle], 10);
        assert_eq!(first.herd_deaths[cattle], 0);
    }

    fn switch_sea_levels_to_cattle(
        rules: &Rules,
        state: &mut EconomyState,
    ) -> (
        super::super::PlaceProductionLedger,
        super::super::PlaceProductionLedger,
    ) {
        let def = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap();
        let target = def
            .methods
            .iter()
            .position(|method| method.herding.as_deref() == Some("cattle"))
            .unwrap();
        let place = &mut state.places[0];
        let farm = &mut place.buildings[0];
        for record in &mut farm.level_records {
            record.method = 1;
            record.ground = None;
            record.unpaid_work.clear();
        }
        farm.method_levels = vec![0; def.methods.len()];
        farm.method_levels[1] = 10;
        (farm.method_suitability, farm.herd_grazing_sums) =
            derive_level_sums(rules, def, &farm.level_records).unwrap();
        for method in &def.methods {
            for job in &method.jobs {
                farm.wage_offers.entry(job.id.clone()).or_insert(0);
            }
        }
        let zero = Fraction::integer(0);
        let mut entry = MoveLook {
            level: 0,
            method: target,
            ground: Some("pasture".into()),
            plan: Some(MovePlan {
                sources: vec![0],
                grounds: vec![Some("pasture".into()); 5],
            }),
            staying: zero.clone(),
            switching: zero.clone(),
            unpaid: zero.clone(),
            slow_start: zero.clone(),
            herd_cost: zero.clone(),
            surplus: SignedFraction::difference(&zero, &zero),
        };
        let mut first = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        let prices = place.prices_milli.clone();
        make_move(
            rules, place, 0, &entry, YEAR, 3, &prices, 1000, &mut first, 0,
        )
        .unwrap();
        let sea = place.buildings[0]
            .level_records
            .iter()
            .find(|record| record.method == 1)
            .unwrap()
            .number;
        entry.level = sea;
        entry.plan.as_mut().unwrap().sources = vec![sea];
        let mut second = super::super::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        let prices = place.prices_milli.clone();
        make_move(
            rules,
            place,
            0,
            &entry,
            YEAR + 1,
            3,
            &prices,
            1000,
            &mut second,
            0,
        )
        .unwrap();
        (first, second)
    }

    #[test]
    fn a_bog_level_that_moves_to_turf_leaves_the_crop_suitability_to_the_pasture_level() {
        // A farm with one level on pasture and one field on bog ground, where the place wants fuel and peat is cut: the bog
        // level moves to turf, the pasture level (which has worked for more) does not, and the farm's sums follow the records.
        // Neither crop nor turf provides herd room, so the cattle have roomless mortality but no automatic cull.
        let (mut rules, mut state, mut land) = march();
        for species in &mut rules.herd_species {
            species.births_pm_year = 0;
            species.deaths_pm_year = 0;
        }
        let cattle = rules
            .herd_species
            .iter()
            .position(|s| s.animal == "cattle")
            .unwrap();
        let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        def.herds
            .insert("cattle".into(), crate::HerdCapacity { maximum: 12 });
        def.methods[3].annual_output = BTreeMap::from([("peat".into(), 600)]);
        let peat = good_at(&rules, "peat");
        rules
            .seasons
            .insert("peat".into(), vec![0, 0, 0, 0, 0, 0, 0, 500, 500, 0, 0, 0]);
        farm_with(
            &rules,
            &mut state,
            vec![
                level(0, 0, Some("pasture"), 13),
                level(1, 0, Some("bog"), 13),
            ],
        );
        state.places[0].buildings[0].herds[cattle] = 18;
        state.places[0].buildings[0].level_records[0]
            .unpaid_work
            .insert("oats".into(), Big::new(500 * 144_000));
        land.land_cells = BTreeMap::from([("pasture".into(), 10), ("bog".into(), 8)]);
        land.fertility_pm = BTreeMap::from([("pasture".into(), 10_000), ("bog".into(), 8_000)]);
        land.fertile_cells = 18;
        let oats = good_at(&rules, "oats");
        let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let pasture = u64::from(method_suitability_pm(
            &rules,
            def,
            &def.methods[0],
            "oats",
            Some("pasture"),
        ));
        let both = state.places[0].buildings[0].method_suitability[0][oats];
        assert!(
            both > pasture,
            "the bog level adds to the crop's suitability"
        );
        let ledger = step(&rules, &mut state, &land, on(3, YEAR));
        let farm = &state.places[0].buildings[0];
        assert_eq!(
            farm.level_records
                .iter()
                .map(|r| (r.method, r.ground.as_deref(), r.last_switch))
                .collect::<Vec<_>>(),
            vec![
                (0, Some("pasture"), None),
                (3, Some("bog"), Some((YEAR, 3)))
            ]
        );
        assert_eq!(farm.herds[cattle], 17);
        assert_eq!(ledger.herd_slaughter[cattle], 0);
        assert_eq!(ledger.herd_arrivals[cattle], 0);
        assert_eq!(farm.method_levels, vec![1, 0, 0, 1]);
        // The crop's suitability is the pasture level's alone, and neither record contributes grazing.
        assert_eq!(farm.method_suitability[0][oats], pasture);
        assert_eq!(
            farm.method_suitability[3][peat],
            u64::from(method_suitability_pm(
                &rules,
                def,
                &def.methods[3],
                "peat",
                Some("bog")
            ))
        );
        let cattle = rules
            .herd_species
            .iter()
            .position(|s| s.animal == "cattle")
            .unwrap();
        assert_eq!(farm.herd_grazing_sums[cattle], 0);
        assert_eq!(
            farm.herd_grazing_sums,
            derive_level_sums(&rules, def, &farm.level_records)
                .unwrap()
                .1
        );
    }

    fn next_day(mut date: Date) -> Date {
        if date.day == ck_sim::days_in_month(date.year, date.month).unwrap() {
            date.day = 1;
            if date.month == 12 {
                date.month = 1;
                date.year += 1;
            } else {
                date.month += 1;
            }
        } else {
            date.day += 1;
        }
        date
    }

    /// The march fixture where nothing but oats is wanted, so that no move ever passes.
    fn quiet() -> (Rules, EconomyState, LandCounts) {
        let (mut rules, mut state, land) = march();
        // The place burns no fuel and wants no fish, so wood and fish are worth nothing to it: the forest is tried, and no move
        // passes.
        rules
            .pop_types
            .iter_mut()
            .find(|p| p.id == "peasant")
            .unwrap()
            .fuel_need_milli_day = 0;
        let place = &mut state.places[0];
        place.pops[0].workers = 20;
        place.prices_milli = rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect();
        place.price_drift_carries = vec![0; rules.goods.len()];
        for pop in &mut place.pops {
            pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
            pop.consumption.ticking_carries = vec![0; rules.goods.len()];
            pop.employment.truncate(1);
            pop.consumption.necessities_pm = 1000;
            pop.consumption.niceties_pm = 1000;
            pop.consumption.luxuries_pm = 1000;
        }
        (rules, state, land)
    }

    #[test]
    fn where_no_move_passes_two_years_are_day_for_day_the_build_without_switching() {
        let (rules, state, land) = quiet();
        // Wood is tried, and no move passes.
        let tried = look_with_test_offers(
            &rules,
            &state.places[0],
            &land,
            0,
            3,
            &vec![1000; rules.goods.len()],
            &BTreeMap::new(),
        )
        .unwrap();
        assert!(!tried.moves.is_empty() && tried.answer.is_none());
        let mut state = state;
        crate::tests::prepare_test_people(&mut state.places[0]);
        let mut plain = state.clone();
        let mut switching = state;
        let lands = BTreeMap::from([("fixture".to_owned(), land)]);
        let mut date = Date {
            year: YEAR,
            month: 1,
            day: 1,
            hour: 12,
        };
        for _ in 0..=(2 * 365) {
            let (a, b) = (
                crate::run_daily_economy(&rules, &mut plain, date).unwrap(),
                crate::run_daily_economy_with_land(
                    &rules,
                    &mut switching,
                    date,
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &lands,
                )
                .unwrap(),
            );
            assert_eq!(a, b, "{date:?}");
            assert_eq!(plain, switching, "{date:?}");
            date = next_day(date);
        }
    }

    /// The march fixture made ready for the whole daily step (valid dimensions), with the place's own prices.
    fn daily_march(wood_price: u64) -> (Rules, EconomyState, LandCounts) {
        let (rules, mut state, land) = march();
        let place = &mut state.places[0];
        place.pops[0].workers = 110;
        place.prices_milli = rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect();
        place.prices_milli[good_at(&rules, "hardwood")] = wood_price;
        place.price_drift_carries = vec![0; rules.goods.len()];
        for pop in &mut place.pops {
            pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
            pop.consumption.ticking_carries = vec![0; rules.goods.len()];
            pop.employment.truncate(1);
            pop.consumption.necessities_pm = 1000;
            pop.consumption.niceties_pm = 1000;
            pop.consumption.luxuries_pm = 1000;
        }
        (rules, state, land)
    }

    #[test]
    fn saved_month_opening_prices_drive_the_later_daily_look() {
        let (mut rules, mut state, land) = daily_march(5_000);
        rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "farm")
            .unwrap()
            .look = LookCadence::Winter;
        state.places[0].id = "place19".into();
        let wool_index = good_at(&rules, "wool");
        rules.goods[wool_index].stacked_outside = true;
        state.places[0].pops[0].stock[wool_index] = 1_000_000;
        let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        for method in &def.methods {
            for job in &method.jobs {
                state.places[0].buildings[0]
                    .wage_offers
                    .entry(job.id.clone())
                    .or_insert(0);
            }
        }
        let oats = good_at(&rules, "oats");
        let wood = good_at(&rules, "hardwood");
        state.places[0].prices_milli[oats] = 15_000;
        let opening = state.places[0].prices_milli.clone();
        state.places[0].month_opening_prices_milli = opening.clone();
        state.places[0].prices_milli[wood] = 1;
        crate::fixtures::save_fixture_prices(&mut state);
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let mut reader = ck_sim::Reader::new(&bytes);
        let mut loaded = EconomyState::decode(&mut reader).unwrap();
        reader.finish().unwrap();
        crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
        assert_eq!(loaded.places[0].month_opening_prices_milli, opening);
        assert_eq!(loaded.places[0].prices_milli[wood], 1);
        let mut without_snapshot = loaded.clone();
        without_snapshot.places[0].month_opening_prices_milli[wood] = 1;
        let run = |state: &mut EconomyState, day| {
            crate::run_daily_economy_with_land(
                &rules,
                state,
                Date {
                    year: YEAR,
                    month: 11,
                    day,
                    hour: 12,
                },
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::from([("place19".to_owned(), land.clone())]),
            )
            .unwrap()
        };
        for day in 10..=14 {
            run(&mut loaded, day);
            run(&mut without_snapshot, day);
        }
        assert_eq!(loaded.places[0].month_opening_prices_milli, opening);
        assert_eq!(methods(&loaded, 0), vec![0]);
        assert!(loaded.places[0].buildings[0].planned_move.is_some());
        assert!(
            without_snapshot.places[0].buildings[0]
                .planned_move
                .is_none()
        );
    }

    /// Run five years through the daily decision and monthly application paths.
    #[expect(
        clippy::too_many_lines,
        reason = "The replay keeps its fixture, daily loop and save checks together."
    )]
    fn replay() -> Vec<(u16, u8, usize, u32, u32, u32)> {
        let (mut rules, mut state, mut land, _) = culling(80);
        let shipped = level_rules();
        rules.herd_species = shipped.herd_species;
        let cattle = rules
            .herd_species
            .iter()
            .position(|s| s.animal == "cattle")
            .unwrap();
        rules.herd_species[cattle].yields.push(HerdYield {
            good: "mutton".into(),
            units: 5,
        });
        for good in ["oats", "white_fish"] {
            let index = good_at(&rules, good);
            rules.goods[index].hunger_centi = 36_500;
        }
        rules.diet_profiles.insert(
            "peasant".into(),
            BTreeMap::from([("oats".into(), 500), ("white_fish".into(), 500)]),
        );
        rules
            .pop_types
            .iter_mut()
            .find(|p| p.id == "peasant")
            .unwrap()
            .fuel_need_milli_day = 1000;
        let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        def.look = LookCadence::Winter;
        for (index, good) in ["oats", "white_fish", "hardwood", "peat"]
            .into_iter()
            .enumerate()
        {
            def.methods[index].annual_output = BTreeMap::from([(good.into(), 1000)]);
        }
        let mut second = state.places[0].buildings[0].clone();
        second.herds[cattle] = 60;
        let first_employment = state.places[0].buildings[0].employment.clone();
        for (index, pop) in state.places[0].pops.iter_mut().enumerate() {
            pop.employment = vec![
                first_employment[index].clone(),
                second.employment[index].clone(),
            ];
            pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
            pop.consumption.ticking_carries = vec![0; rules.goods.len()];
        }
        state.places[0].buildings.push(second);
        crate::tests::prepare_test_people(&mut state.places[0]);
        state.places[0].price_drift_carries = vec![0; rules.goods.len()];
        land.land_cells.insert("forest".into(), 12);
        land.land_cells.insert("bog".into(), 6);
        let (oats, fish, wood, peat) = (
            good_at(&rules, "oats"),
            good_at(&rules, "white_fish"),
            good_at(&rules, "hardwood"),
            good_at(&rules, "peat"),
        );
        let lands = BTreeMap::from([("fixture".to_owned(), land)]);
        let mut moves = Vec::new();
        for year in YEAR..YEAR + 5 {
            for month in 1..=12_u8 {
                let dear = [fish, wood, peat, oats, fish][usize::from(year - YEAR)];
                state.places[0].prices_milli = vec![100; rules.goods.len()];
                state.places[0].prices_milli[dear] = 400;
                for day in 1..=super::super::days_in_month(year, month).unwrap() {
                    let before = [methods(&state, 0), methods(&state, 1)];
                    crate::run_daily_economy_with_land(
                        &rules,
                        &mut state,
                        Date {
                            year,
                            month,
                            day,
                            hour: 12,
                        },
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &lands,
                    )
                    .unwrap();
                    let after = [methods(&state, 0), methods(&state, 1)];
                    for building in 0..2 {
                        for (level, (was, now)) in
                            before[building].iter().zip(&after[building]).enumerate()
                        {
                            if was != now {
                                assert_eq!(day, 1, "a decision applies only on the first");
                                moves.push((
                                    year,
                                    month,
                                    building,
                                    u32::try_from(level).unwrap(),
                                    *was,
                                    *now,
                                ));
                            }
                        }
                    }
                }
                validate_level_records(&rules, &BTreeMap::new(), &state).unwrap();
                let saved = state.to_bytes().unwrap();
                let loaded = EconomyState::from_bytes(&saved).unwrap();
                assert_eq!(loaded.to_bytes().unwrap(), saved);
            }
        }
        moves
    }

    #[test]
    fn a_five_year_daily_replay_has_deterministic_first_of_month_moves() {
        let first = replay();
        assert!(!first.is_empty());
        assert_eq!(first, replay());
    }

    #[test]
    fn a_save_with_a_year_of_last_switch_after_the_game_is_refused_naming_the_level() {
        let (_, mut state, _) = march();
        state.places[0].buildings[0].level_records[0].last_switch = Some((YEAR, 3));
        crate::validate_switch_years(&state, YEAR, 3).unwrap();
        crate::validate_switch_years(&state, YEAR, 4).unwrap();
        for stamp in [(YEAR, 0), (YEAR, 13), (YEAR, 4)] {
            state.places[0].buildings[0].level_records[0].last_switch = Some(stamp);
            let error = crate::validate_switch_years(&state, YEAR, 3).unwrap_err();
            assert!(
                error.contains("fixture") && error.contains("farm") && error.contains("level 0")
            );
        }
        state.places[0].buildings[0].level_records[0].last_switch = Some((YEAR - 1, 12));
        crate::validate_switch_years(&state, YEAR, 1).unwrap();
        state.places[0].buildings[0].level_records[0].last_switch = Some((YEAR, 3));
        let error = crate::validate_switch_years(&state, YEAR - 1, 3).unwrap_err();
        assert!(
            error.contains("fixture") && error.contains("farm") && error.contains("level 0"),
            "{error}"
        );
        let bytes = state.to_bytes().unwrap();
        let loaded = EconomyState::from_bytes(&bytes).unwrap();
        assert_eq!(loaded.to_bytes().unwrap(), bytes);
        assert_eq!(
            loaded.places[0].buildings[0].level_records[0].last_switch,
            Some((YEAR, 3))
        );
    }
}
#[expect(
    clippy::too_many_arguments,
    reason = "A standing level is valued against its place and month"
)]
fn monthly_level_value(
    rules: &Rules,
    def: &BuildingType,
    prices: &[u64],
    method: &Method,
    ground: Option<&str>,
    month: u8,
    quality: u16,
    waters: &super::PlaceWaters,
) -> Result<Fraction, DataError> {
    let units = method_units(
        rules,
        def,
        method,
        ground,
        quality,
        waters,
        Span::Month(month),
    )?;
    let mut sum = Fraction::integer(0);
    for (index, quantity) in units.iter().enumerate() {
        if quantity.numerator == Big::default() {
            continue;
        }
        let price = *prices
            .get(index)
            .ok_or_else(|| missing_data("wages.prices".into(), "missing price"))?;
        sum = sum.add(&quantity.mul(&Fraction::integer(u128::from(price))));
    }
    Ok(sum)
}

/// The span a method's units are projected over.
#[derive(Clone, Copy)]
enum Span {
    /// A mature year.
    Year,
    /// One month, the numbered one: a growing method's twelfth of its year, any other method's season share.
    Month(u8),
}

/// The units of each good one standing level makes over a span at full staffing and maturity: its annual output on its ground and its
/// fixed by-products (CK-495: brushwood, which no ground, fertility or water changes and which keeps its season on a growing method),
/// and the goods made of the weight of its grain (straw). A good no job of the method makes counts for nothing.
fn method_units(
    rules: &Rules,
    def: &BuildingType,
    method: &Method,
    ground: Option<&str>,
    quality: u16,
    waters: &super::PlaceWaters,
    span: Span,
) -> Result<Vec<Fraction>, DataError> {
    let mut units = vec![Fraction::integer(0); rules.goods.len()];
    let entries = method
        .annual_output
        .iter()
        .map(|(good, annual)| (good, annual, false))
        .chain(
            method
                .byproducts
                .iter()
                .map(|(good, annual)| (good, annual, true)),
        );
    for (good, annual, fixed) in entries {
        if herd_supplies(rules, def, good) {
            continue;
        }
        let has_maker = method.jobs.iter().any(|job| {
            job.places > 0
                && method
                    .made_by
                    .get(good)
                    .map_or(!job.manager, |id| *id == job.id)
        });
        if !has_maker {
            continue;
        }
        let idx = rules
            .goods
            .iter()
            .position(|item| item.id == *good)
            .ok_or_else(|| missing_data(format!("goods.{good}"), "missing good"))?;
        let (suitability, q, reference) = if fixed {
            (1000, 1, 1)
        } else if method.resource == "usable_land" {
            (
                method_suitability_pm(rules, def, method, good, ground),
                quality,
                rules.fertility_reference_pm,
            )
        } else {
            (
                method_suitability_pm(rules, def, method, good, ground),
                1,
                1,
            )
        };
        if reference == 0 {
            return Err(missing_data(
                "fertility_reference_pm".into(),
                "zero denominator",
            ));
        }
        let (season, divisor) = match span {
            Span::Year => (1_u128, 1_u128),
            Span::Month(_) if method.grows && !fixed => (1, 12),
            Span::Month(month) => {
                let key = if ["oats", "barley", "peas_beans"].contains(&good.as_str()) {
                    "grain"
                } else {
                    good.as_str()
                };
                let season = rules
                    .seasons
                    .get(key)
                    .ok_or_else(|| missing_data(format!("seasons.{key}"), "missing season"))?;
                (u128::from(season[usize::from(month - 1)]), 1000)
            }
        };
        let (annual_numerator, annual_denominator) = if fixed {
            (u128::from(*annual), 1)
        } else {
            super::water::annual_mean(&method.id, good, *annual, waters)
        };
        units[idx] = units[idx].add(&amount(
            &[
                annual_numerator,
                u128::from(suitability),
                u128::from(q),
                season,
            ],
            &[1000, u128::from(reference), divisor, annual_denominator],
        ));
    }
    add_weight_byproducts(rules, method, &mut units)?;
    Ok(units)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Business projections use the same normal output valuation as wage offers."
)]
pub(super) fn normal_forecast_value(
    rules: &Rules,
    def: &BuildingType,
    prices: &[u64],
    method: &Method,
    ground: Option<&str>,
    month: u8,
    quality: u16,
    waters: &super::PlaceWaters,
) -> Result<num_rational::BigRational, DataError> {
    Ok(as_rational(&monthly_level_value(
        rules, def, prices, method, ground, month, quality, waters,
    )?))
}

/// Signed full-staffing herd growth value of one standing record per month.
fn monthly_herding_value(
    rules: &Rules,
    def: &BuildingType,
    prices: &[u64],
    method: &Method,
    ground: Option<&str>,
) -> Result<SignedFraction, DataError> {
    let Some(name) = &method.herding else {
        return Ok(SignedFraction::difference(
            &Fraction::integer(0),
            &Fraction::integer(0),
        ));
    };
    let species = rules
        .herd_species
        .iter()
        .find(|species| species.animal == *name)
        .ok_or_else(|| missing_data("herds.value".into(), "unknown species"))?;
    let room = def
        .herds
        .get(name)
        .ok_or_else(|| missing_data("herds.value".into(), "species not kept"))?
        .maximum;
    let grazing = ground
        .and_then(|terrain| rules.grazing.get(terrain))
        .and_then(|values| values.get(name))
        .copied()
        .unwrap_or(0);
    let good = rules
        .goods
        .iter()
        .position(|good| good.id == *name)
        .ok_or_else(|| missing_data("herds.value".into(), "animal price missing"))?;
    let price = *prices
        .get(good)
        .ok_or_else(|| missing_data("herds.value".into(), "animal price missing"))?;
    let magnitude = amount(
        &[
            u128::from(room),
            u128::from(grazing),
            7,
            u128::from(species.births_pm_year.abs_diff(species.deaths_pm_year)),
            u128::from(price),
        ],
        &[1000, 10, 1000, 12],
    );
    Ok(SignedFraction {
        negative: species.births_pm_year < species.deaths_pm_year
            && magnitude.numerator != Big::default(),
        magnitude,
    })
}

fn paid_share(
    pops: &[PopState],
    building: &BuildingState,
    job: &super::ProductionJob,
    owners: &[u64],
) -> Fraction {
    let mut filled = 0_u128;
    let mut paid = 0_u128;
    for (index, entry) in building.employment.iter().enumerate() {
        let count = u128::from(entry.jobs.get(&job.id).copied().unwrap_or(0));
        filled += count;
        if owners.get(index).copied().unwrap_or(0) == 0 {
            paid += count;
        }
    }
    if filled > 0 {
        return Fraction::ratio(paid, filled);
    }
    let eligible = pops
        .iter()
        .enumerate()
        .filter(|(_, pop)| pop.workers > 0 && job.pop_types.contains(&pop.kind))
        .collect::<Vec<_>>();
    if !eligible.is_empty()
        && eligible
            .iter()
            .all(|(index, _)| owners.get(*index).copied().unwrap_or(0) > 0)
    {
        Fraction::integer(0)
    } else {
        Fraction::integer(1)
    }
}

fn monthly_forecast_values(
    rules: &Rules,
    place: &PlaceState,
    building_index: usize,
    def: &BuildingType,
    month: u8,
    month_days: u64,
    quality: u16,
) -> Result<Vec<num_rational::BigRational>, DataError> {
    let reserves = super::no_building_fuel_reserves(rules, place, &place.prices_milli);
    monthly_forecast_values_with_reserve(
        rules,
        place,
        building_index,
        def,
        month,
        month_days,
        quality,
        &reserves[building_index],
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The forecast shares one recipe and upkeep allocation."
)]
fn monthly_forecast_values_with_reserve(
    rules: &Rules,
    place: &PlaceState,
    building_index: usize,
    def: &BuildingType,
    month: u8,
    month_days: u64,
    quality: u16,
    reserved: &[u64],
) -> Result<Vec<num_rational::BigRational>, DataError> {
    use num_bigint::BigInt;
    use num_rational::BigRational;
    let prices = &place.prices_milli;
    let mut source = place.buildings[building_index].clone();
    if reserved.len() != source.stock.len() {
        return Err(missing_data(
            "upkeep.forecast".into(),
            "reserve dimensions differ",
        ));
    }
    for (stock, reserved) in source.stock.iter_mut().zip(reserved) {
        *stock = stock.checked_sub(*reserved).ok_or_else(|| {
            missing_data("upkeep.forecast".into(), "survival reserve exceeds stock")
        })?;
    }
    let mut projection =
        super::recipe::monthly_recipe_projection(rules, def, &source, month, month_days, prices)?;
    let year = place.supply_year;
    let year_days = if ck_sim::days_in_month(year, 2)
        .map_err(|error| missing_data("upkeep.forecast".into(), &error.to_string()))?
        == 29
    {
        366
    } else {
        365
    };
    let mut needs = super::upkeep::schedule_levels_exact(
        def,
        &mut projection.projected,
        &projection.pools,
        &projection.staffed,
        super::upkeep::Period {
            day_scale: 1,
            month_days,
            year_days,
            closes_year: month == 12,
        },
    )?;
    needs.extend(super::upkeep::container_needs(
        def,
        &projection.projected,
        &projection.nominal,
    )?);
    let original = needs.clone();
    let mut mature = projection.projected.clone();
    for record in &mut mature.level_records {
        record.paydays = 13;
    }
    let full_staff = projection
        .pools
        .iter()
        .map(|pool| pool.places)
        .collect::<Vec<_>>();
    let forestry_nominal = super::forestry_level_nominal(
        rules,
        def,
        &mature,
        &projection.pools,
        &full_staff,
        1,
        1000,
        month,
    )?;
    let own_wood = super::upkeep::forestry_own_wood(
        rules,
        def,
        &projection.projected,
        &forestry_nominal,
        &mut needs,
    )?;
    let allocated = super::upkeep::allocate_building(
        rules,
        prices,
        &mut projection.projected,
        &vec![0; rules.goods.len()],
        &needs,
    )?;
    let factors = super::upkeep::factors_after_own_wood(
        projection.nominal.len(),
        &original,
        &needs,
        &allocated,
    )?;
    for (index, record) in projection.projected.level_records.iter().enumerate() {
        let method = def
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("upkeep.forecast".into(), "unknown method"))?;
        let mut gross = as_rational(&monthly_level_value(
            rules,
            def,
            prices,
            method,
            record.ground.as_deref(),
            month,
            quality,
            &place.waters,
        )?);
        for (id, amount) in &projection.nominal[index] {
            let good = rules
                .goods
                .iter()
                .position(|good| good.id == *id)
                .ok_or_else(|| missing_data("upkeep.forecast".into(), "unknown output"))?;
            gross += amount * BigInt::from(prices[good]);
        }
        let own = if own_wood[index] > BigRational::from_integer(0.into()) {
            let good = rules
                .goods
                .iter()
                .position(|good| good.id == "hardwood")
                .ok_or_else(|| missing_data("upkeep.forecast".into(), "missing hardwood"))?;
            &own_wood[index] * BigInt::from(prices[good])
        } else {
            BigRational::from_integer(0.into())
        };
        projection.values[index] -=
            &own + (gross - &own) * (BigRational::from_integer(1.into()) - &factors[index]);
    }
    for (need, allocation) in needs.iter().zip(&allocated) {
        for (&opened, &price) in allocation.opened.iter().zip(prices) {
            projection.values[need.level] -= BigInt::from(opened) * BigInt::from(price);
        }
    }
    Ok(projection.values)
}

#[expect(
    clippy::too_many_arguments,
    reason = "The decision uses one frozen building, ownership and price snapshot."
)]
fn monthly_level_profit(
    rules: &Rules,
    pops: &[PopState],
    prices: &[u64],
    building: &BuildingState,
    def: &BuildingType,
    record: &LevelRecord,
    owners: &[u64],
    month: u8,
    quality: u16,
    waters: &super::PlaceWaters,
) -> Result<SignedFraction, DataError> {
    let method = def
        .methods
        .get(record.method as usize)
        .ok_or_else(|| missing_data("pause.method".into(), "unknown method"))?;
    let mut value = monthly_level_value(
        rules,
        def,
        prices,
        method,
        record.ground.as_deref(),
        month,
        quality,
        waters,
    )?;
    let herd = monthly_herding_value(rules, def, prices, method, record.ground.as_deref())?;
    let mut wages = Fraction::integer(0);
    if herd.negative {
        wages = wages.add(&herd.magnitude);
    } else {
        value = value.add(&herd.magnitude);
    }
    for job in &method.jobs {
        let offer = building
            .wage_offers
            .get(&job.id)
            .copied()
            .ok_or_else(|| missing_data("pause.offer".into(), "missing committed offer"))?;
        let cost = Fraction::integer(u128::from(job.places) * u128::from(offer))
            .mul(&paid_share(pops, building, job, owners));
        wages = wages.add(&cost);
    }
    Ok(SignedFraction::difference(&value, &wages))
}

#[expect(
    clippy::too_many_arguments,
    reason = "The rank pass uses the same frozen decision inputs for every job."
)]
fn ranked_jobs(
    rules: &Rules,
    pops: &[PopState],
    prices: &[u64],
    building: &BuildingState,
    def: &BuildingType,
    owners: &[u64],
    month: u8,
    month_days: u64,
    quality: u16,
    forecast: Option<&[num_rational::BigRational]>,
    waters: &super::PlaceWaters,
) -> Result<Vec<String>, DataError> {
    let levels = super::working_method_levels(building)?;
    let pools = building_job_pools(def, &levels)?;
    let recipe_values = if let Some(forecast) = forecast {
        forecast.to_vec()
    } else {
        super::recipe::monthly_recipe_values(rules, def, building, month, month_days, prices)?
    };
    if recipe_values.len() != building.level_records.len() {
        return Err(missing_data(
            "recipe.forecast".into(),
            "record dimensions do not match",
        ));
    }
    let mut ranked = Vec::new();
    for (order, pool) in pools.iter().enumerate() {
        let mut best: Option<SignedFraction> = None;
        for (index, record) in building
            .level_records
            .iter()
            .enumerate()
            .filter(|(_, record)| !record.paused)
        {
            let method = def
                .methods
                .get(record.method as usize)
                .ok_or_else(|| missing_data("pause.method".into(), "unknown method"))?;
            if !method.jobs.iter().any(|job| job.id == pool.job.id) {
                continue;
            }
            let weight = method
                .jobs
                .iter()
                .map(|job| u128::from(job.places) * u128::from(job.wage_weight_pm))
                .sum::<u128>();
            if weight == 0 {
                continue;
            }
            let profit = monthly_level_profit(
                rules, pops, prices, building, def, record, owners, month, quality, waters,
            )?
            .add(&SignedFraction::from_rational(&recipe_values[index]));
            let per_place = SignedFraction {
                negative: profit.negative,
                magnitude: profit.magnitude.mul(&Fraction::ratio(1000, weight)),
            };
            if best
                .as_ref()
                .is_none_or(|old| per_place.cmp(old) == Ordering::Greater)
            {
                best = Some(per_place);
            }
        }
        ranked.push((pool.job.manager, order, pool.job.id.clone(), best));
    }
    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| match (&a.3, &b.3) {
                (Some(left), Some(right)) => right.cmp(left),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            })
            .then_with(|| a.1.cmp(&b.1))
    });
    Ok(ranked.into_iter().map(|(_, _, id, _)| id).collect())
}

pub(super) fn rescale_carries_between(
    rules: &Rules,
    building: &mut BuildingState,
    definition: &BuildingType,
    old_levels: &[u32],
    levels: &[u32],
) -> Result<(), DataError> {
    let old = building_job_pools(definition, old_levels)?;
    let new = building_job_pools(definition, levels)?;
    let old_zero = vec![0; old.len()];
    let new_zero = vec![0; new.len()];
    for (method_index, row) in building.production_carries.iter_mut().enumerate() {
        let method = definition.methods.get(method_index).ok_or_else(|| {
            missing_data(
                "production.carries".into(),
                "method dimensions do not match",
            )
        })?;
        for (index, carry) in row.iter_mut().enumerate() {
            let good = rules.goods.get(index).ok_or_else(|| {
                missing_data("production.carries".into(), "good dimensions do not match")
            })?;
            let (_, before) = good_staffing(method, &good.id, &old, &old_zero, 1)?;
            let (_, after) = good_staffing(method, &good.id, &new, &new_zero, 1)?;
            *carry = if before == 0 || after == 0 {
                0
            } else {
                mul_div_floor(*carry, u128::from(after), u128::from(before)).ok_or_else(|| {
                    missing_data("production.carries".into(), "carry rescale overflow")
                })?
            };
        }
    }
    Ok(())
}

#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "Tests supply the same frozen transfer inputs as production."
)]
fn trim_and_rank_jobs(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    definition: &BuildingType,
    building_index: usize,
    month: u8,
    quality: u16,
) -> Result<(), DataError> {
    let days = ck_sim::days_in_month(1, month)
        .map_err(|error| missing_data("employment.month".into(), &error.to_string()))?;
    trim_and_rank_jobs_for_days(
        rules,
        prices,
        pops,
        building,
        definition,
        building_index,
        month,
        u64::from(days),
        quality,
        None,
        &super::PlaceWaters::default(),
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "One transfer releases excess, freezes ranks and places the released workers."
)]
fn trim_and_rank_jobs_for_days(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    definition: &BuildingType,
    building_index: usize,
    month: u8,
    month_days: u64,
    quality: u16,
    forecast: Option<&[num_rational::BigRational]>,
    waters: &super::PlaceWaters,
) -> Result<(), DataError> {
    let mut pools = building_job_pools(definition, &super::working_method_levels(building)?)?;
    if building.employment.len() != pops.len() {
        return Err(missing_data(
            "employment.jobs".into(),
            "employment dimensions do not match",
        ));
    }
    let mut released = vec![0_u64; pops.len()];
    let ids = building
        .employment
        .iter()
        .flat_map(|entry| entry.jobs.keys().cloned())
        .collect::<std::collections::BTreeSet<_>>();
    for id in ids {
        let counts = building
            .employment
            .iter()
            .map(|entry| entry.jobs.get(&id).copied().unwrap_or(0))
            .collect::<Vec<_>>();
        let total = counts
            .iter()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "job worker total overflow"))?;
        let places = pools
            .iter()
            .find(|pool| pool.job.id == id)
            .map_or(0, |pool| pool.places);
        let excess = give(total.saturating_sub(places), &counts)?;
        for (i, entry) in building.employment.iter_mut().enumerate() {
            released[i] = released[i]
                .checked_add(excess[i])
                .ok_or_else(|| missing_data("employment.jobs".into(), "release overflow"))?;
            let remaining = counts[i] - excess[i];
            if remaining == 0 {
                entry.jobs.remove(&id);
            } else {
                entry.jobs.insert(id.clone(), remaining);
            }
        }
    }
    for entry in &mut building.employment {
        entry.workers = entry
            .jobs
            .values()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "worker count overflow"))?;
    }
    // Resolving the temporary, post-release snapshot must not abandon a farm
    // before its released workers have had a chance to take the new jobs.
    let mut snapshot = building.clone();
    let owners = super::resolve_owner_shares_for(pops, std::slice::from_mut(&mut snapshot), 0)?;
    let order = ranked_jobs(
        rules, pops, prices, building, definition, &owners, month, month_days, quality, forecast,
        waters,
    )?;
    pools.sort_by_key(|pool| {
        order
            .iter()
            .position(|id| *id == pool.job.id)
            .unwrap_or(usize::MAX)
    });
    for pool in &pools {
        let occupied = building
            .employment
            .iter()
            .map(|entry| entry.jobs.get(&pool.job.id).copied().unwrap_or(0))
            .try_fold(0_u64, u64::checked_add)
            .ok_or_else(|| missing_data("employment.jobs".into(), "job worker total overflow"))?;
        let eligible = released
            .iter()
            .zip(pops.iter())
            .map(|(&count, pop)| {
                let minimum = super::wages::pop_minimum_wage(rules, prices, pop, &pop.kind)
                    .ok_or_else(|| {
                        missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                    })?;
                let offer = building.wage_offers.get(&pool.job.id).copied().unwrap_or(0);
                Ok(
                    if pool.job.pop_types.contains(&pop.kind) && offer >= minimum {
                        count
                    } else {
                        0
                    },
                )
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let awards = give(pool.places.saturating_sub(occupied), &eligible)?;
        for (i, award) in awards.into_iter().enumerate() {
            if award > 0 {
                *building.employment[i]
                    .jobs
                    .entry(pool.job.id.clone())
                    .or_default() += award;
                released[i] -= award;
            }
        }
    }
    for (pop, entry) in pops.iter_mut().zip(&mut building.employment) {
        entry
            .jobs
            .retain(|id, _| pools.iter().any(|pool| pool.job.id == *id));
        entry.workers = entry
            .jobs
            .values()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "worker count overflow"))?;
        pop.employment[building_index] = entry.clone();
    }
    super::resolve_owner_shares_for(pops, std::slice::from_mut(building), 0)?;
    Ok(())
}

#[derive(Clone, Copy)]
enum HeldPosition {
    Build(usize, usize),
    Expedition(usize, usize, usize),
}

#[derive(Clone)]
struct HeldPlace {
    started: u64,
    pop: usize,
    position: HeldPosition,
    row: super::away::AwayRow,
}

fn held_places(trade: &super::trade::PlaceTrade, building: usize, job: &str) -> Vec<HeldPlace> {
    let mut rows = Vec::new();
    for (index, task) in trade.jobs.iter().enumerate() {
        if let Some(hands) = &task.hands {
            for (row_index, row) in hands.rows.iter().enumerate() {
                if row.building.is_some_and(|value| value as usize == building)
                    && row.job.as_deref() == Some(job)
                {
                    rows.push(HeldPlace {
                        started: hands.started,
                        pop: hands.pop as usize,
                        position: HeldPosition::Build(index, row_index),
                        row: row.clone(),
                    });
                }
            }
        }
    }
    for (trip_index, trip) in trade.expeditions.iter().enumerate() {
        for (group_index, group) in trip.groups.iter().enumerate() {
            for (row_index, row) in group.rows.iter().enumerate() {
                if row.building.is_some_and(|value| value as usize == building)
                    && row.job.as_deref() == Some(job)
                {
                    rows.push(HeldPlace {
                        started: trip.left,
                        pop: group.pop as usize,
                        position: HeldPosition::Expedition(trip_index, group_index, row_index),
                        row: row.clone(),
                    });
                }
            }
        }
    }
    rows.sort_by_key(|row| (row.started, row.pop));
    rows
}

/// Apply the sex and held-place rule to a changed building, then try the released home workers in transfer order.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The shared switch and pause settlement uses the complete dated building context."
)]
fn settle_sex_jobs(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    trade: &mut super::trade::PlaceTrade,
    definition: &BuildingType,
    building_index: usize,
    place_id: &str,
    when: ck_sim::GameTime,
    seed: u64,
    month: u8,
    quality: u16,
    forecast: Option<&[num_rational::BigRational]>,
    waters: &super::PlaceWaters,
) -> Result<(), DataError> {
    use super::population::Sex;
    let failure = || {
        missing_data(
            "employment.settlement".into(),
            "invalid sex roster, held place or arithmetic",
        )
    };
    if building.employment.len() != pops.len()
        || building
            .employment
            .iter()
            .any(|entry| !entry.sex_totals_valid())
    {
        return Err(failure());
    }
    let pools = building_job_pools(definition, &super::working_method_levels(building)?)?;
    let ids = building
        .employment
        .iter()
        .flat_map(|entry| entry.jobs.keys().cloned())
        .collect::<std::collections::BTreeSet<_>>();
    let mut released = Vec::<(usize, Sex)>::new();
    for id in ids {
        let pool = pools.iter().find(|pool| pool.job.id == id);
        let places = pool.map_or(0, |pool| pool.places);
        let maximum = |sex| {
            pool.and_then(|pool| pool.job.sex_max.as_ref())
                .map_or(1000, |max| match sex {
                    Sex::Man => max.men,
                    Sex::Woman => max.women,
                })
        };
        let limits = super::SexCounts {
            men: super::population::sex_capacity(places, maximum(Sex::Man)).ok_or_else(failure)?,
            women: super::population::sex_capacity(places, maximum(Sex::Woman))
                .ok_or_else(failure)?,
        };
        let rows = held_places(trade, building_index, &id);
        let mut home = vec![super::SexCounts::default(); pops.len()];
        for (index, entry) in building.employment.iter().enumerate() {
            home[index] = entry.sex_jobs.get(&id).cloned().unwrap_or_default();
        }
        for held in &rows {
            let target = home.get_mut(held.pop).ok_or_else(failure)?;
            let count = held
                .row
                .count
                .checked_sub(held.row.flagged)
                .ok_or_else(failure)?;
            let value = match held.row.sex {
                Sex::Man => &mut target.men,
                Sex::Woman => &mut target.women,
            };
            *value = value.checked_sub(count).ok_or_else(failure)?;
        }
        let total = home
            .iter()
            .try_fold(super::SexCounts::default(), |mut all, count| {
                all.men = all.men.checked_add(count.men)?;
                all.women = all.women.checked_add(count.women)?;
                Some(all)
            })
            .ok_or_else(failure)?;
        let away = rows.iter().map(|row| row.row.clone()).collect::<Vec<_>>();
        let target = pool
            .and_then(|pool| pool.job.sex_target.as_ref())
            .map(|target| target.women);
        let mut stream = ck_sim::Stream::new(
            seed,
            format!("switch.settlement:{place_id}:{building_index}:{id}"),
            when,
        );
        let settlement = super::away::settle(&total, &away, places, &limits, target, || {
            stream.draw() & 1 != 0
        })
        .ok_or_else(failure)?;
        for (held, count) in rows.iter().zip(settlement.flags) {
            if count == 0 {
                continue;
            }
            let row = match held.position {
                HeldPosition::Build(task, row) => {
                    &mut trade.jobs[task].hands.as_mut().ok_or_else(failure)?.rows[row]
                }
                HeldPosition::Expedition(trip, group, row) => {
                    &mut trade.expeditions[trip].groups[group].rows[row]
                }
            };
            row.flagged = row.flagged.checked_add(count).ok_or_else(failure)?;
            if !building.employment[held.pop].remove_sex_job(&id, held.row.sex, count) {
                return Err(failure());
            }
        }
        let men = home.iter().map(|count| count.men).collect::<Vec<_>>();
        let women = home.iter().map(|count| count.women).collect::<Vec<_>>();
        let mut awards = [
            give(settlement.home_released.men, &men)?,
            give(settlement.home_released.women, &women)?,
        ];
        for sex in settlement.home_order {
            let side = usize::from(sex == Sex::Woman);
            let pop = awards[side]
                .iter()
                .position(|count| *count > 0)
                .ok_or_else(failure)?;
            awards[side][pop] -= 1;
            if !building.employment[pop].remove_sex_job(&id, sex, 1) {
                return Err(failure());
            }
            released.push((pop, sex));
        }
    }
    offer_released(
        rules,
        prices,
        pops,
        building,
        definition,
        month,
        u64::from(
            ck_sim::days_in_month(when.date().map_err(|_| failure())?.year, month)
                .map_err(|_| failure())?,
        ),
        quality,
        released,
        forecast,
        waters,
    )?;
    for (pop, entry) in pops.iter_mut().zip(&building.employment) {
        pop.employment[building_index] = entry.clone();
    }
    super::resolve_owner_shares_for(pops, std::slice::from_mut(building), 0)?;
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "Returns and switches share the dated building context."
)]
fn offer_released(
    rules: &Rules,
    prices: &[u64],
    pops: &[PopState],
    building: &mut BuildingState,
    definition: &BuildingType,
    month: u8,
    month_days: u64,
    quality: u16,
    released: Vec<(usize, super::population::Sex)>,
    forecast: Option<&[num_rational::BigRational]>,
    waters: &super::PlaceWaters,
) -> Result<(), DataError> {
    use super::population::Sex;
    let failure = || {
        missing_data(
            "employment.settlement".into(),
            "invalid sex roster or arithmetic",
        )
    };
    let pools = building_job_pools(definition, &super::working_method_levels(building)?)?;
    let mut snapshot = building.clone();
    let owners = super::resolve_owner_shares_for(pops, std::slice::from_mut(&mut snapshot), 0)?;
    let order = ranked_jobs(
        rules, pops, prices, building, definition, &owners, month, month_days, quality, forecast,
        waters,
    )?;
    for (pop, sex) in released {
        for id in &order {
            let pool = pools
                .iter()
                .find(|pool| pool.job.id == *id)
                .ok_or_else(failure)?;
            if !pool.job.pop_types.contains(&pops[pop].kind) {
                continue;
            }
            let minimum =
                super::wages::pop_minimum_wage(rules, prices, &pops[pop], &pops[pop].kind)
                    .ok_or_else(failure)?;
            if building.wage_offers.get(id).copied().unwrap_or(0) < minimum {
                continue;
            }
            let mut total = 0_u64;
            let mut same = 0_u64;
            for entry in &building.employment {
                total = total
                    .checked_add(entry.jobs.get(id).copied().unwrap_or(0))
                    .ok_or_else(failure)?;
                let count = entry.sex_jobs.get(id).cloned().unwrap_or_default();
                same = same
                    .checked_add(match sex {
                        Sex::Man => count.men,
                        Sex::Woman => count.women,
                    })
                    .ok_or_else(failure)?;
            }
            let maximum = pool.job.sex_max.as_ref().map_or(1000, |max| match sex {
                Sex::Man => max.men,
                Sex::Woman => max.women,
            });
            let cap = super::population::sex_capacity(pool.places, maximum).ok_or_else(failure)?;
            if total < pool.places && same < cap {
                if !building.employment[pop].add_sex_job(id, sex, 1) {
                    return Err(failure());
                }
                break;
            }
        }
    }
    Ok(())
}

/// Offer each returning worker whose held place was released the current building's jobs.
pub(super) fn offer_flagged_returns(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    rows: &[super::away::AwayRow],
    month: u8,
    quality: u16,
    now: u64,
) -> Result<(), DataError> {
    let failure = || {
        missing_data(
            "employment.return".into(),
            "invalid returning worker or building",
        )
    };
    for row in rows {
        if row.flagged == 0 {
            continue;
        }
        if row.flagged > row.count {
            return Err(failure());
        }
        let building_index =
            usize::try_from(row.building.ok_or_else(failure)?).map_err(|_| failure())?;
        let building = place
            .buildings
            .get_mut(building_index)
            .ok_or_else(failure)?;
        let definition = definition(rules, building)?;
        if pop_index >= place.pops.len() || building.employment.len() != place.pops.len() {
            return Err(failure());
        }
        for _ in 0..row.flagged {
            offer_released(
                rules,
                &place.prices_milli,
                &place.pops,
                building,
                definition,
                month,
                u64::from(
                    ck_sim::days_in_month(
                        ck_sim::GameTime::from_hours(now)
                            .date()
                            .map_err(|_| failure())?
                            .year,
                        month,
                    )
                    .map_err(|_| failure())?,
                ),
                quality,
                vec![(pop_index, row.sex)],
                None,
                &place.waters,
            )?;
        }
        for (pop, entry) in place.pops.iter_mut().zip(&building.employment) {
            pop.employment[building_index] = entry.clone();
        }
        super::resolve_owner_shares_for(&place.pops, std::slice::from_mut(building), 0)?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum TransferSex {
    Legacy,
    Known(super::population::Sex),
}

// A missing source split is accepted only for legacy aggregate fixtures.
fn transfer_sex(
    building: &BuildingState,
    source_id: &str,
    destination: &super::JobPool,
    pop: usize,
    held: &[BTreeMap<String, super::SexCounts>],
    initialized: bool,
) -> Result<Option<TransferSex>, DataError> {
    use super::population::Sex;
    let entry = &building.employment[pop];
    let reserved = held
        .get(pop)
        .and_then(|jobs| jobs.get(source_id))
        .cloned()
        .unwrap_or_default();
    let Some(source) = entry.sex_jobs.get(source_id) else {
        if initialized || reserved.men > 0 || reserved.women > 0 {
            return Err(missing_data(
                "employment.jobs".into(),
                "held job has no sex counts",
            ));
        }
        return Ok(Some(TransferSex::Legacy));
    };
    if !entry.sex_totals_valid() {
        if !initialized && reserved.men == 0 && reserved.women == 0 {
            return Ok(Some(TransferSex::Legacy));
        }
        return Err(missing_data(
            "employment.jobs".into(),
            "inconsistent source sex counts",
        ));
    }
    for sex in [Sex::Man, Sex::Woman] {
        let (count, held_count, maximum) = match sex {
            Sex::Man => (
                source.men,
                reserved.men,
                destination.job.sex_max.as_ref().map_or(1000, |max| max.men),
            ),
            Sex::Woman => (
                source.women,
                reserved.women,
                destination
                    .job
                    .sex_max
                    .as_ref()
                    .map_or(1000, |max| max.women),
            ),
        };
        let free = count
            .checked_sub(held_count)
            .ok_or_else(|| missing_data("employment.jobs".into(), "held people exceed source"))?;
        let mut occupied = 0_u64;
        for employment in &building.employment {
            let count = employment
                .jobs
                .get(&destination.job.id)
                .copied()
                .unwrap_or(0);
            let split = employment.sex_jobs.get(&destination.job.id);
            if count > 0
                && split.is_none_or(|split| split.men.checked_add(split.women) != Some(count))
            {
                if !initialized && reserved.men == 0 && reserved.women == 0 {
                    return Ok(Some(TransferSex::Legacy));
                }
                return Err(missing_data(
                    "employment.jobs".into(),
                    "inconsistent destination sex counts",
                ));
            }
            let amount = split.map_or(0, |split| match sex {
                Sex::Man => split.men,
                Sex::Woman => split.women,
            });
            occupied = occupied
                .checked_add(amount)
                .ok_or_else(|| missing_data("employment.jobs".into(), "sex count overflow"))?;
        }
        let capacity = super::population::sex_capacity(destination.places, maximum)
            .ok_or_else(|| missing_data("employment.jobs".into(), "invalid sex maximum"))?;
        if free > 0 && occupied < capacity {
            return Ok(Some(TransferSex::Known(sex)));
        }
    }
    Ok(None)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Placement uses a frozen building and monthly price snapshot."
)]
#[cfg(test)]
pub(super) fn place_internal(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    def: &BuildingType,
    building_index: usize,
    month: u8,
    quality: u16,
    held: &[BTreeMap<String, super::SexCounts>],
) -> Result<(), DataError> {
    let days = ck_sim::days_in_month(1, month)
        .map_err(|error| missing_data("employment.month".into(), &error.to_string()))?;
    place_internal_for_days(
        rules,
        prices,
        pops,
        building,
        def,
        building_index,
        month,
        u64::from(days),
        quality,
        held,
        &super::PlaceWaters::default(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Placement uses a frozen building and monthly price snapshot."
)]
pub(super) fn place_internal_for_days(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    def: &BuildingType,
    building_index: usize,
    month: u8,
    month_days: u64,
    quality: u16,
    held: &[BTreeMap<String, super::SexCounts>],
    waters: &super::PlaceWaters,
) -> Result<(), DataError> {
    let pools = building_job_pools(def, &super::working_method_levels(building)?)?;
    let owners = super::resolve_owner_shares_for(pops, std::slice::from_mut(building), 0)?;
    let order = ranked_jobs(
        rules, pops, prices, building, def, &owners, month, month_days, quality, None, waters,
    )?;
    loop {
        let mut chosen = None;
        for (dest_rank, dest_id) in order.iter().enumerate() {
            let dest = pools
                .iter()
                .find(|pool| pool.job.id == *dest_id)
                .expect("ranked pool exists");
            let filled = building
                .employment
                .iter()
                .try_fold(0_u64, |sum, entry| {
                    sum.checked_add(entry.jobs.get(dest_id).copied().unwrap_or(0))
                })
                .ok_or_else(|| missing_data("employment.jobs".into(), "filled count overflow"))?;
            if filled >= dest.places {
                continue;
            }
            let offer = building
                .wage_offers
                .get(dest_id)
                .copied()
                .ok_or_else(|| missing_data("wages.offer".into(), "missing committed offer"))?;
            for source_id in order[dest_rank + 1..].iter().rev() {
                for (pop_index, pop) in pops.iter().enumerate() {
                    if !dest.job.pop_types.contains(&pop.kind)
                        || building.employment[pop_index]
                            .jobs
                            .get(source_id)
                            .copied()
                            .unwrap_or(0)
                            == 0
                    {
                        continue;
                    }
                    let minimum = super::wages::pop_minimum_wage(rules, prices, pop, &pop.kind)
                        .ok_or_else(|| {
                            missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                        })?;
                    if offer >= minimum {
                        let Some(sex) = transfer_sex(
                            building,
                            source_id,
                            dest,
                            pop_index,
                            held,
                            !pop.disease_state.diseases.is_empty(),
                        )?
                        else {
                            continue;
                        };
                        chosen = Some((dest_id.clone(), source_id.clone(), pop_index, sex));
                        break;
                    }
                }
                if chosen.is_some() {
                    break;
                }
            }
            if chosen.is_some() {
                break;
            }
        }
        let Some((dest, source, pop, sex)) = chosen else {
            break;
        };
        let entry = &mut building.employment[pop];
        if let TransferSex::Known(sex) = sex {
            let mut updated = entry.clone();
            if !updated.remove_sex_job(&source, sex, 1) || !updated.add_sex_job(&dest, sex, 1) {
                return Err(missing_data(
                    "employment.jobs".into(),
                    "cannot transfer sex-specific job",
                ));
            }
            *entry = updated;
        } else {
            entry.sex_jobs.clear();
            let remaining = entry.jobs[&source] - 1;
            if remaining == 0 {
                entry.jobs.remove(&source);
            } else {
                entry.jobs.insert(source, remaining);
            }
            *entry.jobs.entry(dest).or_default() += 1;
        }
        pops[pop].employment[building_index] = entry.clone();
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn monthly_pause(
    rules: &Rules,
    place: &mut PlaceState,
    month: u8,
    quality: u16,
) -> Result<(), DataError> {
    monthly_pause_seeded(
        rules,
        place,
        Date {
            year: 1,
            month,
            day: 1,
            hour: 12,
        },
        quality,
        0,
        None,
        None,
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "Pause decisions and the resulting settlement are one transaction."
)]
pub(super) fn monthly_pause_seeded(
    rules: &Rules,
    place: &mut PlaceState,
    date: Date,
    quality: u16,
    seed: u64,
    forecasts: Option<&[Vec<num_rational::BigRational>]>,
    land: Option<&LandCounts>,
) -> Result<(), DataError> {
    let month = date.month;
    let when = ck_sim::GameTime::from_date(date)
        .map_err(|_| missing_data("switch.date".into(), "invalid settlement date"))?;
    let month_days = u64::from(
        ck_sim::days_in_month(date.year, month)
            .map_err(|error| missing_data("pause.month".into(), &error.to_string()))?,
    );
    for building_index in 0..place.buildings.len() {
        if place.buildings[building_index].abandoned {
            continue;
        }
        let owners = super::resolve_owner_shares(place, building_index)?;
        let building = &place.buildings[building_index];
        if building.abandoned {
            continue;
        }
        let def = definition(rules, building)?;
        if def.methods.is_empty() {
            continue;
        }
        let recipe_values = if let Some(forecasts) = forecasts {
            forecasts.get(building_index).cloned().ok_or_else(|| {
                missing_data("recipe.forecast".into(), "building dimensions do not match")
            })?
        } else {
            monthly_forecast_values(
                rules,
                place,
                building_index,
                def,
                month,
                month_days,
                quality,
            )?
        };
        if recipe_values.len() != building.level_records.len() {
            return Err(missing_data(
                "recipe.forecast".into(),
                "record dimensions do not match",
            ));
        }
        let mut decisions = Vec::with_capacity(building.level_records.len());
        for (index, record) in building.level_records.iter().enumerate() {
            let mut profit = monthly_level_profit(
                rules,
                &place.pops,
                &place.prices_milli,
                building,
                def,
                record,
                &owners,
                month,
                quality,
                &place.waters,
            )?;
            profit = profit.add(&SignedFraction::from_rational(&recipe_values[index]));
            decisions.push(
                if record.paused
                    && land.is_some_and(|land| {
                        !super::water_access(land, &def.methods[record.method as usize].id)
                    })
                {
                    true
                } else if profit.magnitude.numerator == Big::default() {
                    record.paused
                } else {
                    profit.negative
                },
            );
        }
        if decisions
            .iter()
            .zip(&building.level_records)
            .all(|(paused, record)| *paused == record.paused)
        {
            continue;
        }
        let old_working = super::working_method_levels(building)?;
        let last_paused =
            !building.level_records.is_empty() && decisions.iter().all(|paused| *paused);
        let building = &mut place.buildings[building_index];
        // A workshop nobody was hired to keeps its opening owner through the pause: that is its one ownership state (CK-495).
        if last_paused
            && super::is_farm_like(&building.kind)
            && building.paused_owners.is_empty()
            && building.opening_owner.is_none()
        {
            building.paused_owners = owners
                .iter()
                .enumerate()
                .filter(|(_, share)| **share > 0)
                .map(|(index, share)| {
                    u32::try_from(index)
                        .map(|slot| (slot, *share))
                        .map_err(|_| missing_data("ownership".into(), "pop slot overflow"))
                })
                .collect::<Result<_, _>>()?;
        }
        for (record, paused) in building.level_records.iter_mut().zip(decisions) {
            if paused == record.paused {
                continue;
            }
            record.paused = paused;
            if paused {
                if def.methods[record.method as usize].grows {
                    record.paydays_at_pause = Some(record.paydays);
                    record.paused_month = Some((date.year, date.month));
                }
                for account in record.unpaid_work.values_mut() {
                    *account = Big::default();
                }
            } else {
                record.paydays = if def.methods[record.method as usize].grows {
                    match (record.paydays_at_pause.take(), record.paused_month.take()) {
                        (Some(saved), Some((year, month))) => {
                            let paused_at = u32::from(year) * 12 + u32::from(month);
                            let now = u32::from(date.year) * 12 + u32::from(date.month);
                            if now >= paused_at && now - paused_at < 12 {
                                saved
                            } else {
                                0
                            }
                        }
                        _ => 0,
                    }
                } else {
                    super::MATURE_PAYDAYS
                };
            }
        }
        let new_working = super::working_method_levels(building)?;
        rescale_carries_between(rules, building, def, &old_working, &new_working)?;
        let (suitability, grazing) = derive_level_sums(rules, def, &building.level_records)?;
        building.method_suitability = suitability;
        building.herd_grazing_sums = grazing;
        if place
            .pops
            .iter()
            .any(|pop| !pop.disease_state.diseases.is_empty())
        {
            settle_sex_jobs(
                rules,
                &place.prices_milli,
                &mut place.pops,
                building,
                &mut place.trade,
                def,
                building_index,
                &place.id,
                when,
                seed,
                month,
                quality,
                Some(&recipe_values),
                &place.waters,
            )?;
        } else {
            trim_and_rank_jobs_for_days(
                rules,
                &place.prices_milli,
                &mut place.pops,
                building,
                def,
                building_index,
                month,
                month_days,
                quality,
                Some(&recipe_values),
                &place.waters,
            )?;
        }
    }
    Ok(())
}

/// Price every job from one building-wide expected profit per weighted place.
#[cfg(test)]
pub(super) fn commit_wage_offers(
    rules: &Rules,
    place: &mut PlaceState,
    land: Option<&LandCounts>,
    month: u8,
    quality: u16,
) -> Result<(), DataError> {
    let days = ck_sim::days_in_month(1, month)
        .map_err(|error| missing_data("wages.month".into(), &error.to_string()))?;
    commit_wage_offers_for_days(rules, place, land, month, u64::from(days), quality).map(|_| ())
}

#[expect(
    clippy::too_many_lines,
    reason = "The frozen snapshot prices each building and every job before committing any offer."
)]
pub(super) fn commit_wage_offers_for_days(
    rules: &Rules,
    place: &mut PlaceState,
    land: Option<&LandCounts>,
    month: u8,
    month_days: u64,
    quality: u16,
) -> Result<Vec<Vec<num_rational::BigRational>>, DataError> {
    if !(1..=12).contains(&month) {
        return Err(missing_data(
            "wages.month".into(),
            "month is outside 1..=12",
        ));
    }
    let mut keeper_rates = vec![None; place.buildings.len()];
    for (index, rate) in keeper_rates.iter_mut().enumerate() {
        if place.buildings[index].storage.is_none() {
            continue;
        }
        let eligible = super::storage_keeper_pool(place, index)?;
        let mut highest = 0;
        for (pop, eligible) in place.pops.iter().zip(eligible) {
            if eligible {
                let minimum =
                    super::wages::pop_minimum_wage(rules, &place.prices_milli, pop, &pop.kind)
                        .ok_or_else(|| {
                            missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                        })?;
                highest = highest.max(minimum);
            }
        }
        *rate = Some(highest);
    }
    let usage = land.map(|_| Usage::new(rules, place)).transpose()?;
    let reserves = super::no_building_fuel_reserves(rules, place, &place.prices_milli);
    let mut committed = Vec::with_capacity(place.buildings.len());
    let mut forecasts = Vec::with_capacity(place.buildings.len());
    for (building_index, building) in place.buildings.iter().enumerate() {
        let def = definition(rules, building)?;
        if def.methods.is_empty() {
            committed.push(
                keeper_rates[building_index].map_or_else(BTreeMap::new, |rate| {
                    BTreeMap::from([("keepers".to_owned(), rate)])
                }),
            );
            forecasts.push(Vec::new());
            continue;
        }
        let all_jobs = building_job_pools(def, &vec![1; def.methods.len()])?;
        let herd = herd_output(
            rules,
            place,
            building,
            def,
            &building.herds,
            Some(&Fraction::integer(1000)),
        )?;
        let herd_value = herd
            .iter()
            .zip(&place.prices_milli)
            .fold(Fraction::integer(0), |sum, (qty, price)| {
                sum.add(&qty.mul(&Fraction::ratio(u128::from(*price), 12)))
            });
        let level_value = |method: &Method, ground: Option<&str>| {
            monthly_level_value(
                rules,
                def,
                &place.prices_milli,
                method,
                ground,
                month,
                quality,
                &place.waters,
            )
        };
        let pools = building_job_pools(def, &super::working_method_levels(building)?)?;
        let recipe_values = monthly_forecast_values_with_reserve(
            rules,
            place,
            building_index,
            def,
            month,
            month_days,
            quality,
            &reserves[building_index],
        )?;
        forecasts.push(recipe_values.clone());
        let weighted = pools.iter().fold(0_u128, |sum, pool| {
            sum + u128::from(pool.places) * u128::from(pool.job.wage_weight_pm)
        });
        let p = if weighted > 0 {
            let mut profit = herd_value.clone();
            let mut herd_loss = Fraction::integer(0);
            for (index, record) in building
                .level_records
                .iter()
                .enumerate()
                .filter(|(_, record)| !record.paused)
            {
                let method = def
                    .methods
                    .get(record.method as usize)
                    .ok_or_else(|| missing_data("wages.method".into(), "invalid method"))?;
                profit = profit.add(&level_value(method, record.ground.as_deref())?);
                let recipe = SignedFraction::from_rational(&recipe_values[index]);
                if recipe.negative {
                    herd_loss = herd_loss.add(&recipe.magnitude);
                } else {
                    profit = profit.add(&recipe.magnitude);
                }
                let growth = monthly_herding_value(
                    rules,
                    def,
                    &place.prices_milli,
                    method,
                    record.ground.as_deref(),
                )?;
                if growth.negative {
                    herd_loss = herd_loss.add(&growth.magnitude);
                } else {
                    profit = profit.add(&growth.magnitude);
                }
            }
            profit
                .saturating_sub(&herd_loss)
                .mul(&Fraction::ratio(1000, weighted))
        } else {
            let mut best = Fraction::integer(0);
            let free = free_capacity(def, building)?;
            for (method_index, method) in def.methods.iter().enumerate() {
                let places = method.jobs.iter().fold(0_u128, |sum, job| {
                    sum + u128::from(job.places) * u128::from(job.wage_weight_pm)
                });
                if places == 0 || method.size_units > building.units {
                    continue;
                }
                let mut grounds = building
                    .level_records
                    .iter()
                    .filter(|record| record.method as usize == method_index)
                    .map(|record| record.ground.clone())
                    .collect::<Vec<_>>();
                if let (Some(land), Some(usage)) = (land, usage.as_ref()) {
                    if free >= u64::from(method.size_units) {
                        grounds.extend(capacity_grounds(rules, def, land, usage, &[], method, 1));
                    }
                    for source in &building.level_records {
                        let source_method = &def.methods[source.method as usize];
                        if free + u64::from(source_method.size_units)
                            >= u64::from(method.size_units)
                        {
                            grounds.extend(capacity_grounds(
                                rules,
                                def,
                                land,
                                usage,
                                &[source],
                                method,
                                1,
                            ));
                        }
                    }
                }
                for ground in grounds {
                    let mut candidate = level_value(method, ground.as_deref())?.add(&herd_value);
                    let mut recipe_best: Option<SignedFraction> = None;
                    for (record, value) in building.level_records.iter().zip(&recipe_values) {
                        if record.method as usize == method_index {
                            let value = SignedFraction::from_rational(value);
                            if recipe_best
                                .as_ref()
                                .is_none_or(|best| value.cmp(best) == Ordering::Greater)
                            {
                                recipe_best = Some(value);
                            }
                        }
                    }
                    if let Some(recipe_best) = recipe_best {
                        candidate = if recipe_best.negative {
                            candidate.saturating_sub(&recipe_best.magnitude)
                        } else {
                            candidate.add(&recipe_best.magnitude)
                        };
                    }
                    let growth = monthly_herding_value(
                        rules,
                        def,
                        &place.prices_milli,
                        method,
                        ground.as_deref(),
                    )?;
                    candidate = if growth.negative {
                        candidate.saturating_sub(&growth.magnitude)
                    } else {
                        candidate.add(&growth.magnitude)
                    };
                    let candidate = candidate.mul(&Fraction::ratio(1000, places));
                    if candidate.cmp(&best) == Ordering::Greater {
                        best = candidate;
                    }
                }
            }
            best
        };
        let mut offers = BTreeMap::new();
        for pool in &all_jobs {
            let job = &pool.job;
            let weight = Fraction::ratio(u128::from(job.wage_weight_pm), 1000);
            let cap = p.mul(&weight);
            let share = cap.mul(&Fraction::ratio(u128::from(def.labour_share_pm), 1000));
            let minimum = place
                .pops
                .iter()
                .filter(|pop| {
                    job.pop_types.contains(&pop.kind) && (pop.workers > 0 || pop.dependents > 0)
                })
                .map(|pop| {
                    super::wages::pop_minimum_wage(rules, &place.prices_milli, pop, &pop.kind)
                        .ok_or_else(|| {
                            missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                        })
                })
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .min()
                .unwrap_or(0);
            let mut rival = 0;
            for (other_index, other) in place.buildings.iter().enumerate() {
                if other_index == building_index {
                    continue;
                }
                let other_def = definition(rules, other)?;
                if other_def.methods.is_empty() {
                    continue;
                }
                for candidate in
                    building_job_pools(other_def, &super::working_method_levels(other)?)?
                {
                    if !candidate
                        .job
                        .pop_types
                        .iter()
                        .any(|kind| job.pop_types.contains(kind))
                    {
                        continue;
                    }
                    let filled = other
                        .employment
                        .iter()
                        .map(|entry| entry.jobs.get(&candidate.job.id).copied().unwrap_or(0))
                        .sum::<u64>();
                    if candidate.places > filled {
                        rival = rival.max(
                            other
                                .wage_offers
                                .get(&candidate.job.id)
                                .copied()
                                .unwrap_or(0),
                        );
                    }
                }
            }
            let floor = Fraction::integer(u128::from(minimum)).mul(&weight);
            let rival = Fraction::integer(u128::from(rival));
            let desired = if floor.cmp(&rival) == Ordering::Greater {
                floor
            } else {
                rival
            };
            let desired = if share.cmp(&desired) == Ordering::Greater {
                share
            } else {
                desired
            };
            let offer = cap.min(&desired);
            let value = u64::try_from(
                offer
                    .numerator
                    .divmod(&offer.denominator)
                    .0
                    .to_u128()
                    .ok_or_else(|| missing_data("wages.offer".into(), "offer exceeds u128"))?,
            )
            .map_err(|_| missing_data("wages.offer".into(), "offer exceeds u64"))?;
            offers.insert(job.id.clone(), value);
        }
        committed.push(offers);
    }
    for (building, offers) in place.buildings.iter_mut().zip(committed) {
        if building.storehouse_accounts.is_none() {
            building.wage_offers = offers;
        }
    }
    Ok(forecasts)
}

/// Full-staffing annual production plus herd assets and recurring products at base prices.
#[cfg(test)]
pub(super) fn business_value(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    building_index: usize,
    quality: u16,
) -> Result<u64, DataError> {
    business_value_at(
        rules,
        place,
        building,
        building_index,
        quality,
        Date {
            year: 1,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
}

pub(super) fn business_value_at(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    building_index: usize,
    quality: u16,
    date: Date,
) -> Result<u64, DataError> {
    let def = definition(rules, building)?;
    let mut total = Fraction::integer(0);
    let mut herd_loss = Fraction::integer(0);
    let base_prices = rules
        .goods
        .iter()
        .map(|good| {
            good.base_price
                .checked_mul(1000)
                .ok_or_else(|| missing_data("business.value".into(), "base price overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let building_reserves = super::no_building_fuel_reserves(rules, place, &base_prices);
    let reserved = building_reserves
        .get(building_index)
        .ok_or_else(|| missing_data("business.upkeep".into(), "unknown building"))?;
    let context = super::recipe::BusinessUpkeep {
        reserved,
        quality,
        waters: &place.waters,
    };
    let recipes = SignedFraction::from_rational(&super::recipe::yearly_business_value(
        rules,
        def,
        building,
        date.year,
        date.month,
        &base_prices,
        &context,
    )?);
    if recipes.negative {
        herd_loss = herd_loss.add(&recipes.magnitude);
    } else {
        total = total.add(&recipes.magnitude);
    }
    for record in &building.level_records {
        let method = def
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("business.method".into(), "invalid method"))?;
        let growth =
            monthly_herding_value(rules, def, &base_prices, method, record.ground.as_deref())?;
        let yearly = growth.magnitude.mul(&Fraction::integer(12));
        if growth.negative {
            herd_loss = herd_loss.add(&yearly);
        } else {
            total = total.add(&yearly);
        }
        let units = method_units(
            rules,
            def,
            method,
            record.ground.as_deref(),
            quality,
            &place.waters,
            Span::Year,
        )?;
        for (quantity, good) in units.iter().zip(&rules.goods) {
            total =
                total.add(&quantity.mul(&Fraction::integer(u128::from(good.base_price) * 1000)));
        }
    }
    let products = herd_output(
        rules,
        place,
        building,
        def,
        &building.herds,
        Some(&Fraction::integer(1000)),
    )?;
    for (quantity, good) in products.iter().zip(&rules.goods) {
        total = total.add(&quantity.mul(&Fraction::integer(u128::from(good.base_price) * 1000)));
    }
    for (species, heads) in rules.herd_species.iter().zip(&building.herds) {
        let good = rules
            .goods
            .iter()
            .find(|good| good.id == species.animal)
            .ok_or_else(|| {
                missing_data(format!("goods.{}", species.animal), "missing animal good")
            })?;
        total = total.add(&amount(
            &[u128::from(*heads), u128::from(good.base_price), 1000],
            &[1],
        ));
    }
    total = total.saturating_sub(&herd_loss);
    u64::try_from(
        total
            .numerator
            .divmod(&total.denominator)
            .0
            .to_u128()
            .ok_or_else(|| missing_data("business.value".into(), "value exceeds u128"))?,
    )
    .map_err(|_| missing_data("business.value".into(), "value exceeds u64"))
}
