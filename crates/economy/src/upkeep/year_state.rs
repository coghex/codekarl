//! Year-to-date upkeep schedules, shearing month accumulators, and exact unit helpers.

use super::{BigInt, Canonical, CanonicalError, DataError, ExactRatio, Reader, missing_data};

pub(super) fn is_zero(value: &ExactRatio) -> bool {
    value.is_zero()
}

pub(super) fn is_negative(value: &ExactRatio) -> bool {
    value.is_negative()
}

pub(super) fn zero_rational() -> ExactRatio {
    ExactRatio::ZERO
}

pub(super) fn one_rational() -> ExactRatio {
    ExactRatio::ONE
}

pub(super) fn rational_u128(n: u128, d: u128) -> ExactRatio {
    ExactRatio::from_unsigned(n, d)
}

/// If `value >= 0` is an exact multiple of `1 / 1_000_000` fitting in `u128`, return `value * 1_000_000`.
pub(super) fn exact_micro_u128(value: &ExactRatio) -> Option<u128> {
    let (n, d) = value.unsigned_parts()?;
    if 1_000_000 % d != 0 {
        return None;
    }
    n.checked_mul(1_000_000 / d)
}

/// If `value >= 0` and `floor(value * 1000)` fits in `u128`, return `floor(value * 1000)`.
pub(super) fn floor_milli_u128(value: &ExactRatio) -> Option<u128> {
    let (n, d) = value.unsigned_parts()?;
    if let Some(scaled) = n.checked_mul(1000) {
        return Some(scaled / d);
    }
    let whole = (n / d).checked_mul(1000)?;
    let rem = (n % d).checked_mul(1000)? / d;
    whole.checked_add(rem)
}

/// A level's scheduled upkeep and staffed time in the current calendar year.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct YearToDate {
    /// Staffed worker-days, in millionths, accumulated in the current year.
    pub worker_days_micro: u64,
    /// Exact fractional remainder of a millionth-day after repair takes work.
    pub worker_days_fraction: ExactRatio,
    /// Need already scheduled, in thousandths of a class unit.
    pub scheduled_milli: u64,
}

/// The closing month's tools basis for a shearing level (CK-519 §6.3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShearMonth {
    /// Tools needed, in whole thousandths of a class unit.
    pub needed_milli: u64,
    /// Exact supplied class milliunits in thousandths, retained across the month.
    pub supplied_micro: u128,
    /// Exact effective producer work-days, including the daily manager factor.
    pub worked_days: crate::daily_rounding::MonthlyRound,
    /// Exact closing-month production-tool need and the two supplied shares.
    pub exact_tools: ShearTools,
}

/// The exact tool basis accumulated for the closing month's wool clip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShearTools {
    /// Total scheduled need, with one thousandth of a tool for each day of work whose wear rounds to nothing (CK-778).
    pub need: ExactRatio,
    /// Need supplied with iron tools.
    pub iron: ExactRatio,
    /// Need that a stone and a stick from the ground stood in for.
    pub pairs: ExactRatio,
}

impl ShearTools {
    /// Add one day's shares atomically, preserving their exact fractions.
    ///
    /// # Errors
    /// Rejects negative shares or supplies greater than the need.
    pub fn add_day(
        &mut self,
        need: &ExactRatio,
        iron: &ExactRatio,
        pairs: &ExactRatio,
    ) -> Result<(), DataError> {
        self.factor()?;
        crate::building_condition::production_tool_factor(need, iron, pairs)
            .map_err(|problem| missing_data("upkeep.shearing".into(), problem))?;
        self.need += need;
        self.iron += iron;
        self.pairs += pairs;
        Ok(())
    }

    /// Exact factor for the entire closing month, before condition.
    ///
    /// # Errors
    /// Rejects inconsistent saved shares.
    pub fn factor(&self) -> Result<ExactRatio, DataError> {
        crate::building_condition::production_tool_factor(&self.need, &self.iron, &self.pairs)
            .map_err(|problem| missing_data("upkeep.shearing".into(), problem))
    }
}

impl Canonical for ShearMonth {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.needed_milli.encode(out)?;
        self.supplied_micro.encode(out)?;
        self.worked_days.encode(out)?;
        if self.exact_tools.factor().is_err() {
            return Err(CanonicalError::BadTag {
                ty: "shearing tools",
                tag: 0,
            });
        }
        crate::trade_data::expedition::encode_ratio(&self.exact_tools.need, out)?;
        crate::trade_data::expedition::encode_ratio(&self.exact_tools.iron, out)?;
        crate::trade_data::expedition::encode_ratio(&self.exact_tools.pairs, out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let value = Self {
            needed_milli: u64::decode(input)?,
            supplied_micro: u128::decode(input)?,
            worked_days: crate::daily_rounding::MonthlyRound::decode(input)?,
            exact_tools: ShearTools {
                need: crate::trade_data::expedition::decode_ratio(input)?,
                iron: crate::trade_data::expedition::decode_ratio(input)?,
                pairs: crate::trade_data::expedition::decode_ratio(input)?,
            },
        };
        if value.exact_tools.factor().is_err() {
            return Err(CanonicalError::BadTag {
                ty: "shearing tools",
                tag: 0,
            });
        }
        Ok(value)
    }
}

impl ShearMonth {
    /// Add a day's need in class milliunits and exact supply in thousandths of a milliunit.
    ///
    /// # Errors
    /// Returns an error if supply exceeds need or either saved total overflows.
    pub fn add_day(&mut self, needed: u64, supplied: u128) -> Result<(), DataError> {
        let fail = || {
            missing_data(
                "upkeep.shearing".into(),
                "invalid or overflowing tools basis",
            )
        };
        if supplied > u128::from(needed) * 1000 {
            return Err(fail());
        }
        let new_needed = self.needed_milli.checked_add(needed).ok_or_else(fail)?;
        let new_supplied = self.supplied_micro.checked_add(supplied).ok_or_else(fail)?;
        self.needed_milli = new_needed;
        self.supplied_micro = new_supplied;
        Ok(())
    }

    /// Accumulate one day's exact effective shearer work.
    #[must_use]
    pub fn add_work(&mut self, work: &crate::fractions::Fraction) -> Option<()> {
        self.worked_days
            .add_fraction(work, crate::daily_rounding::Direction::Down)?;
        Some(())
    }

    /// Exact accumulated work for the closing month's clip.
    #[must_use]
    pub fn work(&self) -> Option<crate::fractions::Fraction> {
        self.worked_days.as_fraction()
    }

    /// The per-mille clip factor for the whole closing month.
    #[must_use]
    pub fn factor_pm(&self) -> Option<u16> {
        if !self.worked_days.is_valid()
            || self.supplied_micro > u128::from(self.needed_milli) * 1000
        {
            return None;
        }
        if self.needed_milli == 0 {
            return Some(1000);
        }
        let whole_milli = self.supplied_micro / 1000;
        let supplied = whole_milli * 1000 / u128::from(self.needed_milli);
        u16::try_from(supplied.max(800)).ok()
    }
}

impl Canonical for YearToDate {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        if self.worker_days_fraction < ExactRatio::ZERO
            || self.worker_days_fraction >= ExactRatio::ONE
        {
            return Err(CanonicalError::BadTag {
                ty: "upkeep staffed fraction",
                tag: 0,
            });
        }
        self.worker_days_micro.encode(out)?;
        crate::trade_data::expedition::encode_ratio(&self.worker_days_fraction, out)?;
        self.scheduled_milli.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let value = Self {
            worker_days_micro: u64::decode(input)?,
            worker_days_fraction: crate::trade_data::expedition::decode_ratio(input)?,
            scheduled_milli: u64::decode(input)?,
        };
        if value.worker_days_fraction >= ExactRatio::ONE {
            return Err(CanonicalError::BadTag {
                ty: "upkeep staffed fraction",
                tag: 0,
            });
        }
        Ok(value)
    }
}

impl YearToDate {
    /// Add exact worker-days, retaining any fractional millionth across days.
    ///
    /// # Errors
    /// Rejects negative work, invalid carry or an overflowing accumulated total.
    pub fn add_day_exact(&mut self, days: &ExactRatio) -> Result<(), DataError> {
        let fail = || missing_data("upkeep.year".into(), "invalid exact staffed time");
        let zero = ExactRatio::ZERO;
        if days < &zero
            || self.worker_days_fraction < zero
            || self.worker_days_fraction >= ExactRatio::ONE
        {
            return Err(fail());
        }
        let micro = days * ExactRatio::from(1_000_000) + &self.worker_days_fraction;
        let whole = u64::try_from(micro.to_integer()).map_err(|_| fail())?;
        let next = self.worker_days_micro.checked_add(whole).ok_or_else(fail)?;
        self.worker_days_micro = next;
        self.worker_days_fraction = micro - ExactRatio::from(whole);
        Ok(())
    }

    /// Add the day's effective staffed millionth-days to the year-to-date basis.
    ///
    /// # Errors
    /// Returns an error if the accumulated staffed time overflows.
    pub fn add_day_micro(&mut self, days: u64) -> Result<(), DataError> {
        self.worker_days_micro = self
            .worker_days_micro
            .checked_add(days)
            .ok_or_else(|| missing_data("upkeep.year".into(), "staffed time overflow"))?;
        Ok(())
    }

    /// Add a month's exact pooled staffing share, rounded down to a millionth.
    ///
    /// # Errors
    /// Returns an error for negative or overflowing staffed time.
    pub fn add_month(&mut self, days: &ExactRatio) -> Result<(), DataError> {
        if days < &ExactRatio::ZERO {
            return Err(missing_data("upkeep.year".into(), "negative staffed time"));
        }
        let micro = u64::try_from((days * ExactRatio::from(1_000_000)).to_integer())
            .map_err(|_| missing_data("upkeep.year".into(), "staffed time overflow"))?;
        self.add_day_micro(micro)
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
        self.schedule_weighted(u128::from(annual_milli) * 1000, workers, year_days)
    }

    pub(super) fn schedule_weighted(
        &mut self,
        annual_milli_thousandths: u128,
        workers: u64,
        year_days: u64,
    ) -> Result<u64, DataError> {
        if self.worker_days_fraction < ExactRatio::ZERO
            || self.worker_days_fraction >= ExactRatio::ONE
        {
            return Err(missing_data(
                "upkeep.year".into(),
                "invalid staffed fraction",
            ));
        }
        let denominator = u128::from(workers)
            .checked_mul(u128::from(year_days))
            .and_then(|n| n.checked_mul(1_000_000_000))
            .filter(|n| *n > 0)
            .ok_or_else(|| missing_data("upkeep.year".into(), "invalid annual basis"))?;
        let scheduled = if self.worker_days_fraction == ExactRatio::ZERO {
            let numerator = annual_milli_thousandths
                .checked_mul(u128::from(self.worker_days_micro))
                .ok_or_else(|| missing_data("upkeep.year".into(), "need overflow"))?;
            u64::try_from(numerator.div_ceil(denominator))
                .map_err(|_| missing_data("upkeep.year".into(), "need overflow"))?
        } else {
            let exact = (ExactRatio::from(self.worker_days_micro) + &self.worker_days_fraction)
                * BigInt::from(annual_milli_thousandths)
                / BigInt::from(denominator);
            u64::try_from(exact.ceil().to_integer())
                .map_err(|_| missing_data("upkeep.year".into(), "need overflow"))?
        };
        let need = scheduled
            .checked_sub(self.scheduled_milli)
            .ok_or_else(|| missing_data("upkeep.year".into(), "scheduled total decreased"))?;
        self.scheduled_milli = scheduled;
        Ok(need)
    }
}
