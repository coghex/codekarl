//! Fixed-tick production constants, unpaid carry accounting, milk/raw yields, catch days, and exact accrual.

use super::{effective_manager_factor, pooled_effective_days, production_days};

/// Fixed production ticks per whole unit: 12 × 10⁹ × lcm(28, 29, 30, 31).
pub const TICKS_PER_UNIT: u128 = 12_000_000_000 * 377_580;

/// Post one exact daily unpaid-work contribution using its saved month-to-date basis.
/// Positive work floors cumulatively; a negative debit rounds up and cannot take the account below zero.
/// The return value is `None` without changing either value for an invalid denominator or basis.
pub fn accrue_unpaid_daily(
    account: &mut crate::bigint::Big,
    basis: &mut crate::daily_rounding::MonthlyRound,
    factors: &[u128],
    denominator: u128,
    negative: bool,
) -> Option<()> {
    if denominator == 0 {
        return None;
    }
    let small = factors
        .iter()
        .try_fold(1_u128, |product, &factor| product.checked_mul(factor));
    let (whole, remainder) = if let Some(numerator) = small {
        (
            crate::bigint::Big::new(numerator / denominator),
            numerator % denominator,
        )
    } else {
        let (whole, remainder) =
            crate::bigint::product(factors).divmod(&crate::bigint::Big::new(denominator));
        (whole, remainder.to_u128()?)
    };
    let direction = if negative {
        crate::daily_rounding::Direction::Up
    } else {
        crate::daily_rounding::Direction::Down
    };
    let rounded = basis.add(remainder, denominator, direction)?;
    let amount = whole.add(&crate::bigint::Big::new(u128::from(rounded)));
    *account = if negative {
        account.sub(&amount).unwrap_or_default()
    } else {
        account.add(&amount)
    };
    Some(())
}

/// Post an unpaid-work contribution with an exact additional production factor.
/// The cumulative fractional posting retains its direction across reloads.
#[must_use]
pub fn accrue_unpaid_daily_exact(
    account: &mut crate::bigint::Big,
    basis: &mut crate::daily_rounding::MonthlyRound,
    factors: &[u128],
    denominator: u128,
    factor: &crate::fractions::Fraction,
    negative: bool,
) -> Option<()> {
    use crate::bigint::Big;
    use crate::daily_rounding::Direction;
    use crate::fractions::Fraction;
    if denominator == 0 || factor.cmp(&Fraction::integer(1)).is_gt() {
        return None;
    }
    let numerator = crate::bigint::product(factors).mul(&factor.numerator);
    let denominator = Big::new(denominator).mul(&factor.denominator);
    if denominator == Big::default() {
        return None;
    }
    let (whole, remainder) = numerator.divmod(&denominator);
    let direction = if negative {
        Direction::Up
    } else {
        Direction::Down
    };
    let rounded = basis.add_fraction(&Fraction::new(remainder, denominator), direction)?;
    let amount = whole.add(&Big::new(u128::from(rounded)));
    *account = if negative {
        account.sub(&amount).unwrap_or_default()
    } else {
        account.add(&amount)
    };
    Some(())
}

/// Whole-number inputs for one method and good's raw yield in its current season.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawYield {
    /// Annual output at full suitability and staffing.
    pub annual: u64,
    /// Current month's season share in per-mille.
    pub season_pm: u16,
    /// Sum over working levels of suitability × maturity twelfths × upkeep factor.
    pub weighted_suitability: u128,
    /// Denominator for an additional exact per-level output factor.
    pub weighted_scale: u16,
    /// Filled and available places on the same effective-day basis.
    pub filled: u64,
    /// Available places on the same effective-day basis.
    pub places: u64,
    /// Manager factor in per-mille.
    pub manager_pm: u16,
    /// Fertility or resource quality and its reference, in the same units.
    pub quality: u64,
    /// Fertility or resource quality reference.
    pub quality_reference: u64,
    /// Number of days in the current calendar month.
    pub month_days: u8,
}

/// Exact daily work and head-month yield for one milk product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MilkDay {
    /// Live milkable heads.
    pub heads: u64,
    /// Effective available work-days as an exact fraction.
    pub work_numerator: u128,
    /// Denominator of effective work-days.
    pub work_denominator: u128,
    /// Head-months in one recipe batch.
    pub head_months_per_batch: u64,
    /// Denominator of the head-month quantity in one batch.
    pub head_months_denominator: u64,
    /// Work-day thousandths needed per batch.
    pub work_milli_per_batch: u64,
    /// Output-unit thousandths made per batch.
    pub output_milli_per_batch: u64,
    /// The already-fixed upkeep factor in per-mille.
    pub output_factor_pm: u16,
    /// The current month's milk season share in per-mille.
    pub season_pm: u16,
    /// Days in the current month.
    pub month_days: u8,
}

impl MilkDay {
    /// Return the exact work-limited head-days as a numerator and denominator.
    #[must_use]
    pub fn head_days(self) -> Option<(u128, u128)> {
        if self.work_denominator == 0
            || self.work_milli_per_batch == 0
            || self.head_months_per_batch == 0
            || self.head_months_denominator == 0
            || !(28..=31).contains(&self.month_days)
        {
            return None;
        }
        if self.season_pm == 0 {
            return Some((0, 1));
        }
        let work_heads = self
            .work_numerator
            .checked_mul(1000)?
            .checked_mul(u128::from(self.head_months_per_batch))?
            .checked_mul(u128::from(self.month_days))?;
        let work_denominator = self
            .work_denominator
            .checked_mul(u128::from(self.work_milli_per_batch))?
            .checked_mul(u128::from(self.head_months_denominator))?;
        let head_limit = u128::from(self.heads).checked_mul(work_denominator)?;
        Some((work_heads.min(head_limit), work_denominator))
    }

    /// Return the exact work-days spent on those heads, for the shared recipe budget.
    #[must_use]
    pub fn work_used(self) -> Option<(u128, u128)> {
        let (heads, denominator) = self.head_days()?;
        let numerator = heads
            .checked_mul(u128::from(self.work_milli_per_batch))?
            .checked_mul(u128::from(self.head_months_denominator))?;
        let denominator = denominator
            .checked_mul(1000)?
            .checked_mul(u128::from(self.head_months_per_batch))?
            .checked_mul(u128::from(self.month_days))?;
        Some((numerator, denominator))
    }

    /// Accrue the work-limited milk in fixed ticks, retaining fractional output.
    #[must_use]
    pub fn accrue(self, carry: u128) -> Option<(u64, u128)> {
        let (head_numerator, work_denominator) = self.head_days()?;
        let denominator = work_denominator
            .checked_mul(1000)?
            .checked_mul(1000)?
            .checked_mul(1000)?
            .checked_mul(u128::from(self.head_months_per_batch))?
            .checked_mul(u128::from(self.month_days))?;
        accrue_factors(
            carry,
            &[
                head_numerator,
                u128::from(self.output_milli_per_batch),
                u128::from(self.output_factor_pm),
                u128::from(self.season_pm),
                u128::from(self.head_months_denominator),
            ],
            denominator,
        )
    }
}

/// Add an exact whole-integer fraction of a physical unit to a fixed-tick
/// production carry, flooring the day's tick gain once.
#[must_use]
pub fn accrue_fraction(carry: u128, amount: &crate::fractions::Fraction) -> Option<(u64, u128)> {
    if carry >= TICKS_PER_UNIT || amount.denominator == crate::bigint::Big::default() {
        return None;
    }
    if let (Some(numerator), Some(denominator)) =
        (amount.numerator.to_u128(), amount.denominator.to_u128())
    {
        return accrue(carry, numerator, denominator);
    }
    let tick_gain = amount
        .numerator
        .mul(&crate::bigint::Big::new(TICKS_PER_UNIT))
        .divmod(&amount.denominator)
        .0;
    let total = tick_gain.add(&crate::bigint::Big::new(carry));
    let (whole, remaining) = total.divmod(&crate::bigint::Big::new(TICKS_PER_UNIT));
    Some((u64::try_from(whole.to_u128()?).ok()?, remaining.to_u128()?))
}

/// Return the existing date-keyed catch draw for this one day.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The draw uses its complete place, level and date key."
)]
pub fn catch_factor(
    seed: u64,
    place: &str,
    building: usize,
    level: u32,
    date: ck_sim::Date,
    good: &str,
    sigma: u16,
    good_sigma: u16,
    rough: u16,
) -> u128 {
    crate::water::day_factor(
        seed, place, building, level, date, good, sigma, good_sigma, rough,
    )
}

/// Frozen inputs used to accrue one method's catch on its own date.
pub struct CatchDay<'a> {
    /// Economy definitions and the source building kind.
    pub rules: &'a crate::Rules,
    /// Definition of the producing building.
    pub definition: &'a crate::BuildingType,
    /// Local sea conditions.
    pub waters: &'a crate::PlaceWaters,
    /// Seed and place identify the deterministic draw.
    pub seed: u64,
    /// Stable place identifier.
    pub place: &'a str,
    /// Building, method and good indexes.
    pub building_index: usize,
    /// Producing method index.
    pub method_index: usize,
    /// Produced good index.
    pub good_index: usize,
    /// Annual output for methods other than the split sea catch.
    pub annual: u64,
    /// Today's calendar date.
    pub date: ck_sim::Date,
    /// The morning's effective worker days.
    pub today: &'a std::collections::BTreeMap<(u32, u32, String), u64>,
    /// Each pool's exact output factor for the morning, in pool order; empty is one for every job (CK-459 §2.4).
    pub scales: &'a [ck_sim::exact_ratio::ExactRatio],
    /// Fixed tools factors for the building's ordered level records.
    pub upkeep_pm: &'a [u16],
    /// Opening market price in milli-value per unit.
    pub opening_price: u64,
}

impl CatchDay<'_> {
    /// Accrue this day's catch into the fixed method-and-good tick carry.
    ///
    /// # Errors
    /// Returns an error for inconsistent records, invalid calendar data or arithmetic overflow.
    pub fn accrue(&self, building: &mut crate::BuildingState) -> Result<u64, crate::DataError> {
        self.accrue_with_work(building, None)
    }

    /// Accrue the catch using an exact post-repair share of its producer work.
    ///
    /// # Errors
    /// Rejects invalid work, saved state, calendar data or arithmetic.
    pub fn accrue_with_work(
        &self,
        building: &mut crate::BuildingState,
        work_share: Option<&ck_sim::exact_ratio::ExactRatio>,
    ) -> Result<u64, crate::DataError> {
        self.accrue_inner(building, work_share, None)
    }

    /// Accrue the catch with exact per-level tool and other-shortage factors.
    ///
    /// # Errors
    /// Rejects invalid factors, work, saved state or calendar data.
    pub fn accrue_with_exact_factors(
        &self,
        building: &mut crate::BuildingState,
        work_share: Option<&ck_sim::exact_ratio::ExactRatio>,
        factors: &[crate::fractions::Fraction],
    ) -> Result<u64, crate::DataError> {
        self.accrue_inner(building, work_share, Some(factors))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The catch combines per-level draws with one fixed carry."
    )]
    fn accrue_inner(
        &self,
        building: &mut crate::BuildingState,
        work_share: Option<&ck_sim::exact_ratio::ExactRatio>,
        exact_factors: Option<&[crate::fractions::Fraction]>,
    ) -> Result<u64, crate::DataError> {
        let fail = || crate::missing_data("production.catch".into(), "invalid daily catch");
        let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
        let one = ck_sim::exact_ratio::ExactRatio::ONE;
        let work_share = work_share.unwrap_or(&one);
        if work_share < &zero || work_share > &one {
            return Err(fail());
        }
        let method = self
            .definition
            .methods
            .get(self.method_index)
            .ok_or_else(fail)?;
        let good = self.rules.goods.get(self.good_index).ok_or_else(fail)?;
        let job = method.jobs.first().ok_or_else(fail)?;
        let spread = crate::water::spreads(&method.id).ok_or_else(fail)?;
        if self.upkeep_pm.len() != building.level_records.len()
            || exact_factors.is_some_and(|factors| {
                factors.len() != building.level_records.len()
                    || factors.iter().any(|factor| {
                        factor.cmp(&crate::fractions::Fraction::integer(1))
                            == std::cmp::Ordering::Greater
                    })
            })
        {
            return Err(fail());
        }
        let pools = crate::building_job_pools(self.definition, building)?;
        let staffed = pooled_effective_days(
            u32::try_from(self.building_index).map_err(|_| fail())?,
            &pools,
            self.today,
        )
        .ok_or_else(fail)?;
        let Some(pool_index) = pools.iter().position(|pool| pool.job.id == job.id) else {
            return Ok(0);
        };
        let pool = &pools[pool_index];
        if pool.places == 0 {
            return Ok(0);
        }
        let month = usize::from(self.date.month.checked_sub(1).ok_or_else(fail)?);
        let rough = if method.id == "sea_fishing" {
            *self.waters.rough_pm.get(month).ok_or_else(fail)?
        } else {
            0
        };
        if rough > 1000 {
            return Err(fail());
        }
        let mut total_places = 0_u64;
        let mut factor_sum = 0_u128;
        let mut exact_sum = ck_sim::exact_ratio::ExactRatio::ZERO;
        for (level, (record, &upkeep)) in building
            .level_records
            .iter()
            .zip(self.upkeep_pm)
            .enumerate()
        {
            if record.paused {
                continue;
            }
            let level_method = self
                .definition
                .methods
                .get(record.method as usize)
                .ok_or_else(fail)?;
            let places = level_method
                .jobs
                .iter()
                .find(|entry| entry.id == job.id)
                .map_or(0, |entry| u64::from(entry.places));
            total_places = total_places.checked_add(places).ok_or_else(fail)?;
            if record.method as usize == self.method_index && places > 0 {
                let factor = catch_factor(
                    self.seed,
                    self.place,
                    self.building_index,
                    record.number,
                    self.date,
                    &good.id,
                    spread.0,
                    spread.1,
                    rough,
                );
                if let Some(exact) = exact_factors {
                    exact_sum += ck_sim::exact_ratio::ExactRatio::from_integer(
                        num_bigint::BigInt::from(factor) * 1000,
                    ) * exact[level].to_exact_ratio();
                } else {
                    factor_sum = factor_sum
                        .checked_add(factor.checked_mul(u128::from(upkeep)).ok_or_else(fail)?)
                        .ok_or_else(fail)?;
                }
            }
        }
        if total_places != pool.places {
            return Err(fail());
        }
        if exact_factors.is_none() && factor_sum == 0
            || exact_factors.is_some() && exact_sum == zero
        {
            return Ok(0);
        }
        let season = *self
            .rules
            .seasons
            .get(&good.id)
            .and_then(|months| months.get(month))
            .ok_or_else(fail)?;
        let days = ck_sim::days_in_month(self.date.year, self.date.month).map_err(|_| fail())?;
        let manager = effective_manager_factor(self.definition, building, &pools, &staffed)
            .ok_or_else(fail)?;
        // The catch is production: it reads the job's production days, the manager factor the nominal ones.
        let produced =
            production_days(&pools, &staffed, self.scales, self.rules.body.factor_max_pm)
                .ok_or_else(fail)?;
        let (annual, annual_den) =
            crate::water::annual_mean(&method.id, &good.id, self.annual, self.waters);
        let denominator = [
            annual_den,
            u128::from(pool.places),
            1_000_000,
            1_000_000_000,
            1000,
            1000,
            1000,
            u128::from(1000 - rough),
            u128::from(days),
        ]
        .into_iter()
        .try_fold(1_u128, u128::checked_mul)
        .ok_or_else(fail)?;
        if denominator == 0 {
            return Err(fail());
        }
        let factors = [
            annual,
            u128::from(produced[pool_index]),
            if exact_factors.is_some() {
                1
            } else {
                factor_sum
            },
            u128::from(season),
            u128::from(manager),
            1000,
        ];
        let condition = building.condition.value;
        let carry = building
            .production_carries
            .get(self.method_index)
            .and_then(|row| row.get(self.good_index))
            .ok_or_else(fail)?;
        if *carry >= TICKS_PER_UNIT {
            return Err(fail());
        }
        let (units, next) = if exact_factors.is_none() && condition >= 60_000 && work_share == &one
        {
            accrue_factors(*carry, &factors, denominator)
        } else {
            let numerator = factors
                .iter()
                .fold(num_bigint::BigInt::from(1), |a, &b| a * b);
            let multiplier = if exact_factors.is_some() {
                &exact_sum
            } else {
                &one
            };
            let exact = ck_sim::exact_ratio::ExactRatio::new(numerator, denominator.into())
                * multiplier
                * work_share
                * ck_sim::exact_ratio::ExactRatio::new(condition.min(60_000).into(), 60_000.into());
            let gain = (exact * num_bigint::BigInt::from(TICKS_PER_UNIT)).to_integer();
            u128::try_from(gain).ok().and_then(|gain| {
                let total = carry.checked_add(gain % TICKS_PER_UNIT)?;
                let whole = (gain / TICKS_PER_UNIT).checked_add(total / TICKS_PER_UNIT)?;
                Some((u64::try_from(whole).ok()?, total % TICKS_PER_UNIT))
            })
        }
        .ok_or_else(fail)?;
        let numerator = factors
            .iter()
            .fold(num_bigint::BigInt::from(1), |a, &b| a * b);
        let multiplier = if exact_factors.is_some() {
            &exact_sum
        } else {
            &one
        };
        let value = ck_sim::exact_ratio::ExactRatio::new(
            numerator * self.opening_price,
            denominator.into(),
        ) * multiplier
            * work_share;
        building
            .condition
            .production_value
            .accrue(&value)
            .map_err(|_| fail())?;
        building.production_carries[self.method_index][self.good_index] = next;
        Ok(units)
    }
}

impl RawYield {
    /// Exact full-condition yield after the producer work share and own tools.
    #[must_use]
    pub fn full_at_work(
        self,
        work_share: &ck_sim::exact_ratio::ExactRatio,
        withheld_micro: u128,
    ) -> Option<ck_sim::exact_ratio::ExactRatio> {
        use ck_sim::exact_ratio::ExactRatio as R;
        if work_share < &R::ZERO || work_share > &R::ONE {
            return None;
        }
        let (factors, denominator) = self.ratio()?;
        let numerator = factors
            .iter()
            .fold(num_bigint::BigInt::from(1), |a, &b| a * b);
        let yield_today = R::new(numerator, denominator.into()) * work_share
            - R::from_unsigned(withheld_micro, 1_000_000);
        (yield_today >= R::ZERO).then_some(yield_today)
    }

    /// Accrue a raw yield with an exact suitability sum and work share.
    /// Returns whole units, fixed tick carry, and full-condition exact output.
    ///
    /// `withheld` is the exact physical-unit amount retained as an own input.
    #[must_use]
    pub fn accrue_with_exact_weight(
        mut self,
        carry: u128,
        weighted: &ck_sim::exact_ratio::ExactRatio,
        work_share: &ck_sim::exact_ratio::ExactRatio,
        withheld: &ck_sim::exact_ratio::ExactRatio,
        condition: u32,
    ) -> Option<(u64, u128, ck_sim::exact_ratio::ExactRatio)> {
        use ck_sim::exact_ratio::ExactRatio as R;
        let zero = R::ZERO;
        let one = R::ONE;
        if carry >= TICKS_PER_UNIT
            || condition > 120_000
            || weighted < &zero
            || work_share < &zero
            || work_share > &one
            || withheld < &zero
        {
            return None;
        }
        self.weighted_suitability = 1;
        let (factors, denominator) = self.ratio()?;
        let numerator = factors
            .iter()
            .fold(num_bigint::BigInt::from(1), |a, &b| a * b);
        let full = R::new(numerator, denominator.into()) * weighted * work_share - withheld;
        if full < zero {
            return None;
        }
        let output = &full * R::new(condition.min(60_000).into(), 60_000.into());
        let gain = u128::try_from((output * num_bigint::BigInt::from(TICKS_PER_UNIT)).to_integer())
            .ok()?;
        let total = carry.checked_add(gain % TICKS_PER_UNIT)?;
        let whole = (gain / TICKS_PER_UNIT).checked_add(total / TICKS_PER_UNIT)?;
        Some((u64::try_from(whole).ok()?, total % TICKS_PER_UNIT, full))
    }

    /// Apply an exact remaining-work share and condition before tick rounding.
    #[must_use]
    pub fn accrue_at_work_and_condition(
        self,
        carry: u128,
        work_share: &ck_sim::exact_ratio::ExactRatio,
        withheld_micro: u128,
        condition: u32,
    ) -> Option<(u64, u128)> {
        if carry >= TICKS_PER_UNIT {
            return None;
        }
        let output = self.full_at_work(work_share, withheld_micro)?
            * ck_sim::exact_ratio::ExactRatio::new(condition.min(60_000).into(), 60_000.into());
        let gain = u128::try_from((output * num_bigint::BigInt::from(TICKS_PER_UNIT)).to_integer())
            .ok()?;
        let total = carry.checked_add(gain % TICKS_PER_UNIT)?;
        let whole = (gain / TICKS_PER_UNIT).checked_add(total / TICKS_PER_UNIT)?;
        Some((u64::try_from(whole).ok()?, total % TICKS_PER_UNIT))
    }

    /// The yield of the day as factors over one divisor. None if an amount does not fit.
    #[must_use]
    pub fn ratio(self) -> Option<([u128; 6], u128)> {
        if !(28..=31).contains(&self.month_days)
            // Filled places can pass the places by a heavy crew's output factor (CK-459 §2.4), which the body rules hold
            // to at most four.
            || self.filled > self.places.saturating_mul(4)
            || self.places == 0
            || self.quality_reference == 0
            || self.weighted_scale == 0
        {
            return None;
        }
        let denominator = u128::from(self.places)
            .checked_mul(12_000_000_000)?
            .checked_mul(u128::from(self.quality_reference))?
            .checked_mul(u128::from(self.weighted_scale))?
            .checked_mul(1000)?
            .checked_mul(u128::from(self.month_days))?;
        Some((
            [
                u128::from(self.annual),
                self.weighted_suitability,
                u128::from(self.season_pm),
                u128::from(self.filled),
                u128::from(self.manager_pm),
                u128::from(self.quality),
            ],
            denominator,
        ))
    }

    /// Advance the fixed tick carry by this day's exact yield, with one floor.
    #[must_use]
    pub fn accrue(self, carry: u128) -> Option<(u64, u128)> {
        let (factors, denominator) = self.ratio()?;
        accrue_factors(carry, &factors, denominator)
    }

    /// Deduct own tools from exact output before flooring once into fixed ticks.
    /// `withheld_micro` is the sum of physical milliunits times each level's per-mille factor.
    #[must_use]
    pub fn accrue_after_own_tools(self, carry: u128, withheld_micro: u128) -> Option<(u64, u128)> {
        if carry >= TICKS_PER_UNIT {
            return None;
        }
        if withheld_micro == 0 {
            return self.accrue(carry);
        }
        let (factors, denominator) = self.ratio()?;
        let fast = factors
            .iter()
            .try_fold(1_u128, |a, &b| a.checked_mul(b))
            .and_then(|n| n.checked_mul(1_000_000))
            .zip(withheld_micro.checked_mul(denominator))
            .zip(denominator.checked_mul(1_000_000));
        if let Some(((gross, withheld), scaled_denominator)) = fast {
            return accrue_factors(carry, &[gross.checked_sub(withheld)?], scaled_denominator);
        }
        let gross = factors
            .iter()
            .fold(num_bigint::BigUint::from(1_u8), |a, &b| a * b)
            * 1_000_000_u64;
        let withheld = num_bigint::BigUint::from(withheld_micro) * denominator;
        if gross < withheld {
            return None;
        }
        let gain = (gross - withheld) * TICKS_PER_UNIT
            / (num_bigint::BigUint::from(denominator) * 1_000_000_u64);
        let gain = u128::try_from(gain).ok()?;
        let total = carry.checked_add(gain % TICKS_PER_UNIT)?;
        let whole = (gain / TICKS_PER_UNIT).checked_add(total / TICKS_PER_UNIT)?;
        Some((u64::try_from(whole).ok()?, total % TICKS_PER_UNIT))
    }

    /// Apply condition after deducting tools, before the single tick rounding.
    #[must_use]
    pub fn accrue_at_condition(
        self,
        carry: u128,
        withheld_micro: u128,
        condition: u32,
    ) -> Option<(u64, u128)> {
        if condition >= 60_000 {
            return self.accrue_after_own_tools(carry, withheld_micro);
        }
        if carry >= TICKS_PER_UNIT {
            return None;
        }
        let (factors, denominator) = self.ratio()?;
        let gross = factors
            .iter()
            .fold(num_bigint::BigUint::from(1_u8), |a, &b| a * b)
            * 1_000_000_u64;
        let withheld = num_bigint::BigUint::from(withheld_micro) * denominator;
        if gross < withheld {
            return None;
        }
        let gain = (gross - withheld) * condition * TICKS_PER_UNIT
            / (num_bigint::BigUint::from(denominator) * 1_000_000_u64 * 60_000_u64);
        let gain = u128::try_from(gain).ok()?;
        let total = carry.checked_add(gain % TICKS_PER_UNIT)?;
        let whole = (gain / TICKS_PER_UNIT).checked_add(total / TICKS_PER_UNIT)?;
        Some((u64::try_from(whole).ok()?, total % TICKS_PER_UNIT))
    }

    /// Floor this day's nominal output to physical milliunits without using a saved carry.
    /// Forestry supplies tools from its own nominal output before its factor is fixed.
    #[must_use]
    pub fn nominal_milli(self) -> Option<u64> {
        let (factors, denominator) = self.ratio()?;
        let mut numerator = factors.to_vec();
        numerator.push(1000);
        let (milli, _) = crate::payday_division(&numerator, 0, denominator)?;
        u64::try_from(milli).ok()
    }
}

/// Add one day's exact amount, flooring once to a tick, and return whole output
/// and the remaining fixed-tick carry.
///
/// Returns `None` for a zero denominator, an out-of-range carry, or output that
/// cannot be represented. The multiplication uses the economy's exact wide
/// integer division and never constructs a rational value.
#[must_use]
pub fn accrue(carry: u128, daily_numerator: u128, daily_denominator: u128) -> Option<(u64, u128)> {
    if carry >= TICKS_PER_UNIT || daily_denominator == 0 {
        return None;
    }
    let gain = crate::mul_div_floor(daily_numerator, TICKS_PER_UNIT, daily_denominator)?;
    let remainder = carry.checked_add(gain % TICKS_PER_UNIT)?;
    let whole = (gain / TICKS_PER_UNIT).checked_add(remainder / TICKS_PER_UNIT)?;
    Some((u64::try_from(whole).ok()?, remainder % TICKS_PER_UNIT))
}

/// Accrue a daily gain expressed as a product of factors, with one final tick-floor.
/// Uses the whole-number wide-product fallback when the numerator does not fit `u128`.
#[must_use]
pub fn accrue_factors(carry: u128, factors: &[u128], denominator: u128) -> Option<(u64, u128)> {
    if carry >= TICKS_PER_UNIT || denominator == 0 {
        return None;
    }
    let mut numerator = Vec::with_capacity(factors.len() + 1);
    numerator.extend_from_slice(factors);
    numerator.push(TICKS_PER_UNIT);
    let (gain, _) = crate::payday_division(&numerator, 0, denominator)?;
    let total = carry.checked_add(gain % TICKS_PER_UNIT)?;
    let whole = (gain / TICKS_PER_UNIT).checked_add(total / TICKS_PER_UNIT)?;
    Some((u64::try_from(whole).ok()?, total % TICKS_PER_UNIT))
}
