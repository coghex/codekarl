//! Weighted raw suitability, pooled accrual, effective staffing days, manager factor, and herd limits.

use super::RawYield;

/// How the levels' carrying factors enter an exact yield: each level's weight and the one scale they are divided by.
/// While every level makes the whole both are 1, and the yield is reckoned in the smaller numbers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CarryScale {
    carried: bool,
}

impl CarryScale {
    /// The scale of a sum over all of a building's levels.
    pub(crate) fn for_building(building: &crate::BuildingState) -> Self {
        Self {
            carried: building
                .level_records
                .iter()
                .any(|record| record.ore_factor_pm != 1000),
        }
    }

    /// The scale of one level alone.
    pub(crate) fn for_level(record: &crate::LevelRecord) -> Self {
        Self {
            carried: record.ore_factor_pm != 1000,
        }
    }

    /// A level's weight on this scale.
    pub(crate) fn of(self, record: &crate::LevelRecord) -> u16 {
        if self.carried {
            record.ore_factor_pm
        } else {
            1
        }
    }

    /// What the weights are divided by.
    pub(crate) fn scale(self) -> u16 {
        if self.carried { 1000 } else { 1 }
    }
}

/// Sum each active level's suitability, maturity and already-fixed upkeep factor.
/// A building with a level that fetches from beyond the place's land also includes each level's carrying factor; the
/// caller then divides by 1000.
/// Fixed by-products ignore ground suitability, as in the accepted monthly model.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The pooled sum keeps every per-level factor before its one rounding."
)]
pub fn weighted_suitability(
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    method_index: usize,
    good: &str,
    fixed: bool,
    quality: Option<&crate::FarmlandQuality>,
    upkeep_pm: &[u16],
) -> Option<u128> {
    weighted_over(
        rules,
        definition,
        building,
        method_index,
        good,
        fixed,
        quality,
        upkeep_pm,
        |_| true,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "The pooled sum keeps every per-level factor before its one rounding."
)]
fn weighted_over(
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    method_index: usize,
    good: &str,
    fixed: bool,
    quality: Option<&crate::FarmlandQuality>,
    upkeep_pm: &[u16],
    counts: impl Fn(&crate::LevelRecord) -> bool,
) -> Option<u128> {
    if upkeep_pm.len() != building.level_records.len() {
        return None;
    }
    let carry = CarryScale::for_building(building);
    let method = definition.methods.get(method_index)?;
    building
        .level_records
        .iter()
        .zip(upkeep_pm)
        .filter(|(record, _)| {
            !record.paused
                && usize::try_from(record.method).ok() == Some(method_index)
                && counts(record)
        })
        .try_fold(0_u128, |sum, (record, &factor)| {
            let suitability = if fixed {
                1000
            } else {
                crate::method_suitability_pm(
                    rules,
                    definition,
                    method,
                    good,
                    record.ground.as_deref(),
                )
            };
            let value = u128::from(suitability)
                .checked_mul(u128::from(record.paydays.saturating_sub(1)))?
                .checked_mul(u128::from(factor))?
                .checked_mul(carry.of(record).into())?
                .checked_mul(quality.map_or(1, |quality| {
                    u128::from(quality.on(record.ground.as_deref()))
                }))?;
            sum.checked_add(value)
        })
}

/// Sum active-level suitability and maturity with exact, unrounded factors.
/// The result uses the same 1,000 scale as [`weighted_suitability`].
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The pooled sum keeps every per-level factor before its one rounding."
)]
pub fn weighted_suitability_exact(
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    method_index: usize,
    good: &str,
    fixed: bool,
    quality: Option<&crate::FarmlandQuality>,
    factors: &[crate::fractions::Fraction],
) -> Option<ck_sim::exact_ratio::ExactRatio> {
    weighted_exact_over(
        rules,
        definition,
        building,
        method_index,
        good,
        fixed,
        quality,
        factors,
        |_| true,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "The pooled sum keeps every per-level factor before its one rounding."
)]
fn weighted_exact_over(
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    method_index: usize,
    good: &str,
    fixed: bool,
    quality: Option<&crate::FarmlandQuality>,
    factors: &[crate::fractions::Fraction],
    counts: impl Fn(&crate::LevelRecord) -> bool,
) -> Option<ck_sim::exact_ratio::ExactRatio> {
    use ck_sim::exact_ratio::ExactRatio as R;
    if factors.len() != building.level_records.len() {
        return None;
    }
    let carry = CarryScale::for_building(building);
    let method = definition.methods.get(method_index)?;
    let mut sum = R::ZERO;
    for (record, factor) in building.level_records.iter().zip(factors) {
        if factor.cmp(&crate::fractions::Fraction::integer(1)) == std::cmp::Ordering::Greater {
            return None;
        }
        if record.paused
            || usize::try_from(record.method).ok() != Some(method_index)
            || !counts(record)
        {
            continue;
        }
        let suitability = if fixed {
            1000
        } else {
            crate::method_suitability_pm(rules, definition, method, good, record.ground.as_deref())
        };
        let weighted = num_bigint::BigInt::from(suitability)
            * num_bigint::BigInt::from(record.paydays.saturating_sub(1))
            * num_bigint::BigInt::from(carry.of(record))
            * num_bigint::BigInt::from(
                quality.map_or(1, |quality| quality.on(record.ground.as_deref())),
            )
            * 1000;
        sum += R::from_integer(weighted) * factor.to_exact_ratio();
    }
    Some(sum)
}

/// The production days and the share of them left after repair that one level can use: a level held by its boat uses no more
/// than its places (CK-740).
pub(crate) fn within_the_boat(
    record: &crate::LevelRecord,
    (filled, places): (u64, u64),
    work_share: Option<ck_sim::exact_ratio::ExactRatio>,
) -> (u64, Option<ck_sim::exact_ratio::ExactRatio>) {
    use ck_sim::exact_ratio::ExactRatio as R;
    let one = R::ONE;
    let days = R::from(filled) * work_share.as_ref().unwrap_or(&one);
    if record.held_by_boat() && days > R::from(places) {
        (places, work_share.map(|_| one))
    } else {
        (filled, work_share)
    }
}

/// The part of a strong crew's day that a level held by its boat cannot use: the crew cuts more than its places would, and the
/// boat carries no more (CK-740). None where every crew is within its places or no working level of the method is so held.
fn beyond_the_boat(
    building: &crate::BuildingState,
    method_index: usize,
    (filled, places): (u64, u64),
    work_share: &ck_sim::exact_ratio::ExactRatio,
) -> Option<ck_sim::exact_ratio::ExactRatio> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let held = building.level_records.iter().any(|record| {
        !record.paused
            && record.held_by_boat()
            && usize::try_from(record.method).ok() == Some(method_index)
    });
    if !held || filled <= places {
        return None;
    }
    let days = R::from(filled) * work_share;
    let places = R::from(places);
    (days > places).then(|| (&days - &places) / &days)
}

/// Accrue a non-water raw output or fixed by-product for one method and good.
/// The caller supplies the day's fixed level upkeep factors and routes the returned units.
/// Herd products, date-keyed catches and weight-based by-products have their own paths.
///
/// # Errors
/// Returns an error for malformed saved dimensions, calendar data or arithmetic overflow.
#[expect(
    clippy::too_many_arguments,
    reason = "One daily yield uses the frozen attendance, upkeep and calendar snapshots."
)]
pub fn accrue_raw_good(
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    building_index: u32,
    method_index: usize,
    good_index: usize,
    annual: u64,
    fixed: bool,
    quality_pm: &crate::FarmlandQuality,
    date: ck_sim::Date,
    today: &std::collections::BTreeMap<(u32, u32, String), u64>,
    upkeep_pm: &[u16],
    withheld_micro: u128,
) -> Result<u64, crate::DataError> {
    let fail = || crate::missing_data("production.daily".into(), "invalid daily raw yield");
    let pools = crate::building_job_pools(definition, building)?;
    let staffed = pooled_effective_days(building_index, &pools, today).ok_or_else(fail)?;
    let manager =
        effective_manager_factor(definition, building, &pools, &staffed).ok_or_else(fail)?;
    accrue_raw_pooled(
        rules,
        definition,
        building,
        method_index,
        good_index,
        annual,
        fixed,
        quality_pm,
        date,
        (&pools, &staffed, manager),
        upkeep_pm,
        withheld_micro,
        rules.goods.get(good_index).ok_or_else(fail)?.base_price,
        None,
    )
}

/// Add a day's work of a method's levels to what the building has under way of a good.
///
/// # Errors
/// Returns an error if the levels or the crew do not fit the building, or a total overflows.
#[expect(
    clippy::too_many_arguments,
    reason = "The building stage shares one frozen crew snapshot across its raw goods."
)]
pub fn accrue_raw_pooled(
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    method_index: usize,
    good_index: usize,
    annual: u64,
    fixed: bool,
    quality_pm: &crate::FarmlandQuality,
    date: ck_sim::Date,
    crew: (&[crate::JobPool], &[u64], u64),
    upkeep_pm: &[u16],
    withheld_micro: u128,
    opening_price: u64,
    work_share: Option<&ck_sim::exact_ratio::ExactRatio>,
) -> Result<u64, crate::DataError> {
    let fail = || crate::missing_data("production.daily".into(), "invalid daily raw yield");
    let method = definition.methods.get(method_index).ok_or_else(fail)?;
    let good = rules.goods.get(good_index).ok_or_else(fail)?;
    let (pools, staffed, manager) = crew;
    let (filled, places) = crate::good_staffing(
        method,
        &good.id,
        pools,
        staffed,
        1_000_000,
        rules.body.ceiling_pm(),
    )?;
    if places == 0 {
        return Ok(0);
    }
    let (quality, reference) = if method.resource == "usable_land" && !fixed {
        (Some(quality_pm), u64::from(rules.fertility_reference_pm))
    } else {
        (None, 1)
    };
    let weighted = weighted_suitability(
        rules,
        definition,
        building,
        method_index,
        &good.id,
        fixed,
        quality,
        upkeep_pm,
    )
    .ok_or_else(fail)?;
    let season_key = crate::production_season(method, &good.id);
    let season = *rules
        .seasons
        .get(season_key)
        .and_then(|months| {
            date.month
                .checked_sub(1)
                .and_then(|month| months.get(usize::from(month)))
        })
        .ok_or_else(fail)?;
    let month_days = ck_sim::days_in_month(date.year, date.month).map_err(|_| fail())?;
    let yield_today = RawYield {
        annual,
        season_pm: season,
        weighted_suitability: weighted,
        weighted_scale: CarryScale::for_building(building).scale(),
        filled,
        places,
        manager_pm: u16::try_from(manager).map_err(|_| fail())?,
        // Each level's own quality is in the weighted sum, so the sum is floored once.
        quality: 1,
        quality_reference: reference,
        month_days,
    };
    let carry = *building
        .production_carries
        .get(method_index)
        .and_then(|row| row.get(good_index))
        .ok_or_else(fail)?;
    let one = ck_sim::exact_ratio::ExactRatio::ONE;
    let share = work_share.unwrap_or(&one);
    let condition = building.condition.value;
    let made =
        if let Some(beyond) = beyond_the_boat(building, method_index, (filled, places), share) {
            weighted_over(
                rules,
                definition,
                building,
                method_index,
                &good.id,
                fixed,
                quality,
                upkeep_pm,
                crate::LevelRecord::held_by_boat,
            )
            .and_then(|held| {
                let exact = |amount| ck_sim::exact_ratio::ExactRatio::from_unsigned(amount, 1);
                let weighted = exact(weighted) - exact(held) * beyond;
                let withheld =
                    ck_sim::exact_ratio::ExactRatio::from_unsigned(withheld_micro, 1_000_000);
                yield_today.accrue_with_exact_weight(carry, &weighted, share, &withheld, condition)
            })
        } else {
            let day = if share == &one {
                yield_today.accrue_at_condition(carry, withheld_micro, condition)
            } else {
                yield_today.accrue_at_work_and_condition(carry, share, withheld_micro, condition)
            };
            day.zip(yield_today.full_at_work(share, withheld_micro))
                .map(|((units, next), full)| (units, next, full))
        };
    let (units, next, full) = made.ok_or_else(fail)?;
    let value = full * num_bigint::BigInt::from(opening_price);
    building
        .condition
        .production_value
        .accrue(&value)
        .map_err(|_| fail())?;
    building.production_carries[method_index][good_index] = next;
    Ok(units)
}

/// Accrue one raw good with exact per-level tool and shortage factors.
///
/// # Errors
/// Rejects invalid dimensions, factors, calendar or arithmetic.
#[expect(
    clippy::too_many_arguments,
    reason = "A raw yield shares its frozen attendance, factor and calendar inputs."
)]
pub fn accrue_raw_pooled_exact(
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    method_index: usize,
    good_index: usize,
    annual: u64,
    fixed: bool,
    quality_pm: &crate::FarmlandQuality,
    date: ck_sim::Date,
    crew: (&[crate::JobPool], &[u64], u64),
    upkeep_factors: &[crate::fractions::Fraction],
    withheld: &ck_sim::exact_ratio::ExactRatio,
    opening_price: u64,
    work_share: Option<&ck_sim::exact_ratio::ExactRatio>,
) -> Result<u64, crate::DataError> {
    let fail = || crate::missing_data("production.daily".into(), "invalid daily raw yield");
    let method = definition.methods.get(method_index).ok_or_else(fail)?;
    let good = rules.goods.get(good_index).ok_or_else(fail)?;
    let (pools, staffed, manager) = crew;
    let (filled, places) = crate::good_staffing(
        method,
        &good.id,
        pools,
        staffed,
        1_000_000,
        rules.body.ceiling_pm(),
    )?;
    if places == 0 {
        return Ok(0);
    }
    let (quality, reference) = if method.resource == "usable_land" && !fixed {
        (Some(quality_pm), u64::from(rules.fertility_reference_pm))
    } else {
        (None, 1)
    };
    let mut weighted = weighted_suitability_exact(
        rules,
        definition,
        building,
        method_index,
        &good.id,
        fixed,
        quality,
        upkeep_factors,
    )
    .ok_or_else(fail)?;
    let season_key = crate::production_season(method, &good.id);
    let season = *rules
        .seasons
        .get(season_key)
        .and_then(|months| {
            date.month
                .checked_sub(1)
                .and_then(|month| months.get(usize::from(month)))
        })
        .ok_or_else(fail)?;
    let month_days = ck_sim::days_in_month(date.year, date.month).map_err(|_| fail())?;
    let carried = CarryScale::for_building(building);
    let yield_today = RawYield {
        annual,
        season_pm: season,
        weighted_suitability: 1,
        weighted_scale: carried.scale(),
        filled,
        places,
        manager_pm: u16::try_from(manager).map_err(|_| fail())?,
        // Each level's own quality is in the weighted sum, so the sum is floored once.
        quality: 1,
        quality_reference: reference,
        month_days,
    };
    let carry = *building
        .production_carries
        .get(method_index)
        .and_then(|row| row.get(good_index))
        .ok_or_else(fail)?;
    let one = ck_sim::exact_ratio::ExactRatio::ONE;
    let share = work_share.unwrap_or(&one);
    if let Some(beyond) = beyond_the_boat(building, method_index, (filled, places), share) {
        let held = weighted_exact_over(
            rules,
            definition,
            building,
            method_index,
            &good.id,
            fixed,
            quality,
            upkeep_factors,
            crate::LevelRecord::held_by_boat,
        )
        .ok_or_else(fail)?;
        weighted -= held * beyond;
    }
    let (units, next, full) = yield_today
        .accrue_with_exact_weight(carry, &weighted, share, withheld, building.condition.value)
        .ok_or_else(fail)?;
    let value = full * num_bigint::BigInt::from(opening_price);
    building
        .condition
        .production_value
        .accrue(&value)
        .map_err(|_| fail())?;
    building.production_carries[method_index][good_index] = next;
    Ok(units)
}

/// Effective millionth-days, keyed by building, pop and job.
pub(crate) type JobDays = std::collections::BTreeMap<(u32, u32, String), u64>;

/// The men and women of each (building, pop, job) at work this morning: the held crew less the hands away and the labour
/// shifts that are not serving today (CK-459 §2.4: the factor reads the cells of the workers present in the snapshot). A job
/// with no entry is read at its held crew.
pub(crate) type PresentCrews = std::collections::BTreeMap<(u32, u32, String), [u64; 2]>;

/// Pool one building's present effective millionth-days by active job.
/// A held job that no active method pools contributes no production.
#[must_use]
pub fn pooled_effective_days(
    building: u32,
    pools: &[crate::JobPool],
    today: &std::collections::BTreeMap<(u32, u32, String), u64>,
) -> Option<Vec<u64>> {
    let mut by_job = std::collections::BTreeMap::<&str, u64>::new();
    for ((_, _, job), days) in today
        .range((building, 0, String::new())..)
        .take_while(|((id, _, _), _)| *id == building)
    {
        let total = by_job.entry(job).or_default();
        *total = total.checked_add(*days)?;
    }
    pools
        .iter()
        .map(|pool| {
            let days = by_job.get(pool.job.id.as_str()).copied().unwrap_or(0);
            Some(days.min(pool.places.checked_mul(1_000_000)?))
        })
        .collect()
}

/// The exact share of a raw good's ordinary producer days left after repair.
///
/// # Errors
/// Rejects mismatched pools or a remainder above the original staffing.
pub fn remaining_raw_work_share(
    method: &crate::Method,
    good: &str,
    pools: &[crate::JobPool],
    original_micro: &[u64],
    remaining: &[ck_sim::exact_ratio::ExactRatio],
) -> Result<ck_sim::exact_ratio::ExactRatio, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || crate::missing_data("production.attendance".into(), "invalid remaining raw work");
    if pools.len() != original_micro.len() || pools.len() != remaining.len() {
        return Err(fail());
    }
    let selected = method.made_by.get(good);
    let mut original = 0_u64;
    let mut exact = R::ZERO;
    for ((pool, &prior), after) in pools.iter().zip(original_micro).zip(remaining) {
        if after < &R::ZERO || after > &R::from_signed(i128::from(prior), 1_000_000) {
            return Err(fail());
        }
        if selected.map_or(!pool.job.manager, |id| pool.job.id == *id) {
            original = original.checked_add(prior).ok_or_else(fail)?;
            exact += after;
        }
    }
    if original == 0 {
        return Ok(R::ONE);
    }
    Ok(exact / R::from_signed(i128::from(original), 1_000_000))
}

fn gcd(mut left: u128, mut right: u128) -> u128 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

// Floor only after adding all pool shares. Big integers are an overflow fallback,
// not rational objects or a per-day saved fraction.
pub(super) fn floor_fraction_sum(parts: &[(u128, u128)]) -> Option<u64> {
    let mut numerator = 0_u128;
    let mut denominator = 1_u128;
    let mut wide = false;
    for &(part, divisor) in parts {
        if divisor == 0 {
            return None;
        }
        let common = gcd(denominator, divisor);
        let left = divisor / common;
        let right = denominator / common;
        let next = numerator
            .checked_mul(left)
            .and_then(|a| part.checked_mul(right).and_then(|b| a.checked_add(b)))
            .zip(denominator.checked_mul(left));
        let Some((n, d)) = next else {
            wide = true;
            break;
        };
        let reduced = gcd(n, d);
        numerator = n / reduced;
        denominator = d / reduced;
    }
    if !wide {
        return u64::try_from(numerator / denominator).ok();
    }
    let mut numerator = num_bigint::BigUint::from(0_u8);
    let mut denominator = num_bigint::BigUint::from(1_u8);
    for &(part, divisor) in parts {
        if divisor == 0 {
            return None;
        }
        numerator = numerator * divisor + num_bigint::BigUint::from(part) * &denominator;
        denominator *= divisor;
    }
    u64::try_from(numerator / denominator).ok()
}

/// A morning's production days per job pool: the nominal pooled days, and for a job with a factor above or below one,
/// `⌊nominal × factor⌋` in millionth-days, held to `places × 1,000 × max_pm` (CK-459 §2.4). One vector, read by every
/// production reader alike. `factors` is empty (or all one) for a building with no heavy job.
#[must_use]
pub fn production_days(
    pools: &[crate::JobPool],
    nominal: &[u64],
    factors: &[ck_sim::exact_ratio::ExactRatio],
    max_pm: i64,
) -> Option<Vec<u64>> {
    use num_bigint::BigInt;
    if pools.len() != nominal.len() || (!factors.is_empty() && factors.len() != pools.len()) {
        return None;
    }
    let one = ck_sim::exact_ratio::ExactRatio::ONE;
    let mut result = Vec::with_capacity(nominal.len());
    for (index, (&days, pool)) in nominal.iter().zip(pools).enumerate() {
        let Some(factor) = factors.get(index).filter(|factor| **factor != one) else {
            result.push(days);
            continue;
        };
        let scaled = (factor * BigInt::from(days)).floor().to_integer();
        let cap = u128::from(pool.places)
            .checked_mul(1000)?
            .checked_mul(u128::try_from(max_pm).ok()?)?;
        result.push(u64::try_from(u128::try_from(scaled).ok()?.min(cap)).ok()?);
    }
    Some(result)
}

/// The post-repair production days of each pool in whole workers' days (CK-459 §2.4 with CK-499's repair work): the pool's
/// production days `produced` (the nominal pooled days scaled by the strength factor, floored to a millionth-day and held to
/// the ceiling) times the exact fraction `exact ÷ nominal` that remains after the repair take. Raw output and catches read
/// that same fraction of `produced` through `remaining_raw_work_share`, so every reader of a job pool has one boundary: the
/// floor is taken once before the repair, the remainder stays exact. `None` for mismatched lengths or a remainder above the
/// nominal days.
#[must_use]
pub fn production_days_exact(
    nominal: &[u64],
    produced: &[u64],
    exact: &[ck_sim::exact_ratio::ExactRatio],
) -> Option<Vec<ck_sim::exact_ratio::ExactRatio>> {
    if nominal.len() != produced.len() || nominal.len() != exact.len() {
        return None;
    }
    let mut result = Vec::with_capacity(exact.len());
    for ((&prior, &made), after) in nominal.iter().zip(produced).zip(exact) {
        if after > &ck_sim::exact_ratio::ExactRatio::from_signed(i128::from(prior), 1_000_000) {
            return None;
        }
        if prior == 0 || made == prior {
            result.push(after.clone());
        } else {
            result.push(
                after
                    * ck_sim::exact_ratio::ExactRatio::from_signed(
                        i128::from(made),
                        i128::from(prior),
                    ),
            );
        }
    }
    Some(result)
}

/// Attribute pooled effective days to levels by each level's places in every job.
/// Each level's sum is floored once to a whole millionth-day.
///
/// # Errors
/// Returns an error when levels, pools, saved staffing or totals do not agree.
pub fn level_staffed_micro(
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    pools: &[crate::JobPool],
    staffed: &[u64],
) -> Result<Vec<u64>, crate::DataError> {
    let fail = || crate::missing_data("production.attendance".into(), "invalid level attribution");
    if pools.len() != staffed.len() {
        return Err(fail());
    }
    for (pool, &days) in pools.iter().zip(staffed) {
        if days > pool.places.checked_mul(1_000_000).ok_or_else(fail)? {
            return Err(fail());
        }
    }
    let mut totals = vec![0_u64; pools.len()];
    let mut result = Vec::with_capacity(building.level_records.len());
    for record in &building.level_records {
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(fail)?;
        let mut parts = Vec::new();
        if !record.paused {
            for job in &method.jobs {
                let index = pools
                    .iter()
                    .position(|pool| pool.job.id == job.id)
                    .ok_or_else(fail)?;
                let places = record.places_of(job.places);
                totals[index] = totals[index].checked_add(places).ok_or_else(fail)?;
                let pool = pools[index].places;
                if pool != 0 {
                    parts.push((
                        u128::from(staffed[index]) * u128::from(places),
                        u128::from(pool),
                    ));
                } else if places != 0 || staffed[index] != 0 {
                    return Err(fail());
                }
            }
        }
        result.push(floor_fraction_sum(&parts).ok_or_else(fail)?);
    }
    if totals
        .iter()
        .zip(pools)
        .any(|(total, pool)| *total != pool.places)
    {
        return Err(fail());
    }
    Ok(result)
}

/// Attribute exact remaining pooled days to each level after repair takes work.
///
/// # Errors
/// Rejects inconsistent levels, pools, negative staffing or overfilled pools.
pub fn level_staffed_exact(
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    pools: &[crate::JobPool],
    staffed: &[ck_sim::exact_ratio::ExactRatio],
) -> Result<Vec<ck_sim::exact_ratio::ExactRatio>, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || {
        crate::missing_data(
            "production.attendance".into(),
            "invalid exact level attribution",
        )
    };
    let zero = R::ZERO;
    if pools.len() != staffed.len() {
        return Err(fail());
    }
    for (pool, days) in pools.iter().zip(staffed) {
        if days < &zero || days > &R::from(pool.places) {
            return Err(fail());
        }
    }
    let mut totals = vec![0_u64; pools.len()];
    let mut result = Vec::with_capacity(building.level_records.len());
    for record in &building.level_records {
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(fail)?;
        let mut attributed = zero.clone();
        if !record.paused {
            for job in &method.jobs {
                let index = pools
                    .iter()
                    .position(|pool| pool.job.id == job.id)
                    .ok_or_else(fail)?;
                let places = record.places_of(job.places);
                totals[index] = totals[index].checked_add(places).ok_or_else(fail)?;
                if pools[index].places != 0 {
                    attributed +=
                        &staffed[index] * R::new(places.into(), pools[index].places.into());
                } else if places != 0 || staffed[index] != zero {
                    return Err(fail());
                }
            }
        }
        result.push(attributed);
    }
    if totals
        .iter()
        .zip(pools)
        .any(|(total, pool)| *total != pool.places)
    {
        return Err(fail());
    }
    Ok(result)
}

/// Calculate this morning's manager factor from the same effective job-days.
#[must_use]
pub fn effective_manager_factor(
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    pools: &[crate::JobPool],
    staffed: &[u64],
) -> Option<u64> {
    if pools.len() != staffed.len() {
        return None;
    }
    let levels = crate::working_method_levels(building).ok()?;
    if !definition.methods.is_empty() && levels.len() != definition.methods.len() {
        return None;
    }
    let working = levels
        .iter()
        .try_fold(0_u64, |sum, &n| sum.checked_add(u64::from(n)))?;
    if working == 0 && building.levels > 0 {
        return Some(u64::from(definition.penalty_pm));
    }
    if !pools.iter().any(|pool| pool.job.manager) {
        return Some(1000);
    }
    let managed = if definition.methods.is_empty() {
        working
    } else {
        definition
            .methods
            .iter()
            .zip(&levels)
            .filter(|(method, _)| method.jobs.iter().any(|job| job.manager))
            .try_fold(0_u64, |sum, (_, n)| sum.checked_add(u64::from(*n)))?
    };
    let capacity = managed.checked_mul(1_000_000)?;
    if capacity == 0 {
        return Some(1000);
    }
    let present = pools
        .iter()
        .zip(staffed)
        .filter(|(pool, _)| pool.job.manager)
        .try_fold(0_u64, |sum, (_, days)| sum.checked_add(*days))?;
    let missing = capacity.saturating_sub(present.min(capacity));
    let penalty = u128::from(definition.penalty_pm) * u128::from(missing) / u128::from(capacity);
    1000_u64.checked_sub(u64::try_from(penalty).ok()?)
}

/// Today's staffed herd limits, flooring only after all herder pools have
/// contributed. Standing room includes paused herding levels as before.
///
/// # Errors
/// Returns an error for inconsistent pools, levels or overflowing head counts.
pub fn herd_soft_limits(
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    pools: &[crate::JobPool],
    staffed_micro: &[u64],
) -> Result<Vec<Option<u64>>, crate::DataError> {
    let fail = || crate::missing_data("production.herd".into(), "invalid daily herd capacity");
    if pools.len() != staffed_micro.len() {
        return Err(fail());
    }
    let rooms = crate::herd_rooms(rules, building)?;
    let mut result = Vec::with_capacity(rooms.len());
    for (species, room) in rules.herd_species.iter().zip(rooms) {
        let Some(room) = room else {
            result.push(None);
            continue;
        };
        let mut supported = crate::fractions::Fraction::integer(0);
        for (pool, &filled) in pools.iter().zip(staffed_micro) {
            if pool.places == 0 {
                if filled != 0 {
                    return Err(fail());
                }
                continue;
            }
            // A strong crew's production days run up to the body ceiling above the nominal ones (CK-459 §2.4).
            let most = u128::from(pool.places)
                * 1_000_000
                * u128::try_from(rules.body.factor_max_pm.max(1000)).map_err(|_| fail())?
                / 1000;
            if u128::from(filled) > most {
                return Err(fail());
            }
            let mut places = 0_u64;
            for record in building
                .level_records
                .iter()
                .filter(|record| !record.paused)
            {
                let method = definition
                    .methods
                    .get(record.method as usize)
                    .ok_or_else(fail)?;
                if method.herding.as_deref() == Some(species.animal.as_str())
                    && method.producer.as_deref() == Some(pool.job.id.as_str())
                {
                    let count = method
                        .jobs
                        .iter()
                        .find(|job| job.id == pool.job.id)
                        .map_or(0, |job| u64::from(job.places));
                    places = places.checked_add(count).ok_or_else(fail)?;
                }
            }
            let workers = crate::fractions::Fraction::ratio(
                u128::from(filled),
                u128::from(pool.places) * 1_000_000,
            );
            let contribution = workers
                .mul(&crate::fractions::Fraction::integer(u128::from(places)))
                .mul(&crate::fractions::Fraction::integer(u128::from(
                    species.head_per_herder,
                )));
            supported = supported.add(&contribution);
        }
        let whole = supported
            .numerator
            .divmod(&supported.denominator)
            .0
            .to_u128()
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(fail)?;
        result.push(Some(room.min(whole)));
    }
    Ok(result)
}

/// Save each shearing level's exact effective work for the closing payday.
///
/// # Errors
/// Returns an error for inconsistent levels or unsupported mixed recipe kinds.
pub fn save_shearing_work(
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    work: &[Vec<(u32, crate::fractions::Fraction)>],
) -> Result<(), crate::DataError> {
    let fail = || crate::missing_data("production.shearing".into(), "invalid daily shear work");
    if work.len() != definition.methods.len() {
        return Err(fail());
    }
    let mut next = building
        .level_records
        .iter()
        .map(|record| record.shear_month.clone())
        .collect::<Vec<_>>();
    for (index, method) in definition.methods.iter().enumerate() {
        if !method
            .recipes
            .iter()
            .any(|recipe| matches!(recipe.input, crate::RecipeInput::Shear(_)))
        {
            continue;
        }
        if work[index]
            .iter()
            .any(|(_, days)| *days != crate::fractions::Fraction::integer(0))
            && method
                .recipes
                .iter()
                .any(|recipe| !matches!(recipe.input, crate::RecipeInput::Shear(_)))
        {
            return Err(fail());
        }
        for (number, days) in &work[index] {
            let level = building
                .level_records
                .iter()
                .position(|record| {
                    record.number == *number && record.method as usize == index && !record.paused
                })
                .ok_or_else(fail)?;
            next[level].add_work(days).ok_or_else(fail)?;
        }
    }
    for (record, basis) in building.level_records.iter_mut().zip(next) {
        record.shear_month = basis;
    }
    Ok(())
}
