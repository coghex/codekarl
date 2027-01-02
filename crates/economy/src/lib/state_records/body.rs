//! What is saved of the bodies, the clothes and the warmth of a pop.

use crate::cold::ColdRules;
use crate::food_energy::FoodEnergyRules;
use crate::food_rules::ClothingGood;
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::BigInt;

/// Bound a nonnegative saved food quantity to millionths of its unit.
pub(crate) fn saved_millionths(value: &ExactRatio) -> Option<ExactRatio> {
    let (units, _) = (value * ExactRatio::from(1_000_000))
        .round()
        .unsigned_parts()?;
    Some(ExactRatio::from_unsigned(units, 1_000_000))
}

pub(crate) fn encode_saved_millionths(
    value: &ExactRatio,
    out: &mut Vec<u8>,
) -> Result<(), CanonicalError> {
    let scaled = value * BigInt::from(1_000_000);
    let units = u128::try_from(scaled.to_integer()).map_err(|_| CanonicalError::BadTag {
        ty: "saved food quantity",
        tag: 0,
    })?;
    if !scaled.is_integer() {
        return Err(CanonicalError::BadTag {
            ty: "saved food quantity",
            tag: 0,
        });
    }
    units.encode(out)
}

pub(crate) fn decode_saved_millionths(
    input: &mut Reader<'_>,
) -> Result<ExactRatio, CanonicalError> {
    Ok(ExactRatio::new(
        u128::decode(input)?.into(),
        1_000_000.into(),
    ))
}

/// Six nutrient stores of a pop, each saved as a whole millionth of full status (CK-538 rule 16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NutrientStatus {
    /// Vitamin C, vitamin A, iron, iodine, vitamin D/calcium combined, and calcium alone (CK-459
    /// section 1.7, read only by bladder stones), in millionths of full.
    pub units: [u32; 6],
}

impl Default for NutrientStatus {
    fn default() -> Self {
        Self {
            units: [FULL_STORE; 6],
        }
    }
}

/// A full store, in millionths.
pub const FULL_STORE: u32 = 1_000_000;

impl NutrientStatus {
    /// A store in whole millionths of full.
    #[inline]
    #[must_use]
    pub fn millionths(&self, index: usize) -> i64 {
        i64::from(self.units[index])
    }

    /// Move each store toward its rounded target, without crossing it. `ratios` is how well each need was met, in
    /// whole millionths (more than full is held at full).
    pub fn day(&mut self, ratios: &[i64; 6], store_days: [u32; 6]) -> bool {
        let mut next = *self;
        for index in 0..6 {
            if ratios[index] < 0 || store_days[index] == 0 {
                return false;
            }
            let current = i64::from(self.units[index]);
            let target = ratios[index].min(i64::from(FULL_STORE));
            let gap = target - current;
            let days = i64::from(store_days[index]);
            let movement = match gap.cmp(&0) {
                std::cmp::Ordering::Greater => (gap + days - 1) / days,
                std::cmp::Ordering::Less => -((-gap + days - 1) / days),
                std::cmp::Ordering::Equal => 0,
            };
            let Ok(value) = u32::try_from(current + movement) else {
                return false;
            };
            next.units[index] = value;
        }
        *self = next;
        true
    }

    /// Average a joining group into this pop's people at home by head count, each store rounded to the nearest
    /// millionth, halves away from zero (CK-538 rule 11).
    pub fn mix(&mut self, existing: u64, incoming: &Self, count: u64) -> bool {
        let Some(total) = existing.checked_add(count).filter(|&n| n > 0) else {
            return false;
        };
        let mut next = *self;
        for index in 0..6 {
            let numerator = i128::from(self.units[index]) * i128::from(existing)
                + i128::from(incoming.units[index]) * i128::from(count);
            let Ok(value) = u32::try_from(crate::genetics::round_div(numerator, i128::from(total)))
            else {
                return false;
            };
            next.units[index] = value;
        }
        *self = next;
        true
    }
}

impl Canonical for NutrientStatus {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        for units in self.units {
            if units > FULL_STORE {
                return Err(CanonicalError::BadTag {
                    ty: "nutrient status",
                    tag: 0,
                });
            }
            units.encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let mut result = Self::default();
        for units in &mut result.units {
            *units = u32::decode(input)?;
            if *units > FULL_STORE {
                return Err(CanonicalError::BadTag {
                    ty: "nutrient status",
                    tag: 0,
                });
            }
        }
        Ok(result)
    }
}

/// Monthly scurvy onset rate as a fraction, interpolated through the r6 points, from a store in whole millionths
/// (CK-538 rule 25: the rate is worked as it is today, on the whole value).
#[must_use]
pub fn scurvy_onset(rules: &FoodEnergyRules, status_millionths: i64) -> Option<ExactRatio> {
    if !rules.valid() || !(0..=1_000_000).contains(&status_millionths) {
        return None;
    }
    let status_pm = ExactRatio::from_signed(i128::from(status_millionths), 1000);
    let integer = |value: i64| ExactRatio::from(value);
    for index in 0..2 {
        let low = i64::from(rules.scurvy_status_pm[index]);
        let high = i64::from(rules.scurvy_status_pm[index + 1]);
        if status_pm <= integer(high) {
            let a = i64::from(rules.scurvy_onset_pm_month[index]);
            let b = i64::from(rules.scurvy_onset_pm_month[index + 1]);
            return Some(
                (integer(a)
                    + (status_pm - integer(low))
                        * ExactRatio::from_signed(i128::from(b - a), i128::from(high - low)))
                    / integer(1000),
            );
        }
    }
    Some(integer(i64::from(rules.scurvy_onset_pm_month[2])) / integer(1000))
}

/// A non-negative exact fraction `numerator / denominator` of whole numbers, with a positive denominator.
pub(crate) type Fraction = (i128, i128);

pub(crate) fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs().max(1)
}

/// The product of two exact fractions, cancelled crosswise before the checked products.
#[must_use]
pub(crate) fn frac_mul(a: Fraction, b: Fraction) -> Option<Fraction> {
    let (g1, g2) = (gcd(a.0, b.1), gcd(b.0, a.1));
    Some((
        (a.0 / g1).checked_mul(b.0 / g2)?,
        (a.1 / g2).checked_mul(b.1 / g1)?,
    ))
}

/// A fraction rounded once to whole millionths, halves away from zero.
#[must_use]
pub(crate) fn frac_millionths(value: Fraction) -> Option<i64> {
    let scaled = frac_mul(value, (1_000_000, 1))?;
    i64::try_from(nearest(scaled.0, scaled.1)?).ok()
}

/// How short a store is of its threshold, exactly: zero at or above it, one at nothing.
#[must_use]
pub fn shortage_fraction(status_millionths: i64, threshold_pm: u16) -> Option<Fraction> {
    if threshold_pm == 0 || !(0..=1_000_000).contains(&status_millionths) {
        return None;
    }
    let threshold = i128::from(threshold_pm) * 1000;
    Some((
        (threshold - i128::from(status_millionths)).max(0),
        threshold,
    ))
}

/// `1 + shortage x (maximum - 1000) / 1000` as an exact fraction.
#[must_use]
pub(crate) fn shortage_factor(short: Fraction, maximum_pm: u16) -> Option<Fraction> {
    let extra = i128::from(maximum_pm) - 1000;
    Some((
        short
            .1
            .checked_mul(1000)?
            .checked_add(short.0.checked_mul(extra)?)?,
        short.1.checked_mul(1000)?,
    ))
}

/// The exact multiplier of a death's chance from low A, C and D stores, or none for a cause with no authored
/// multiplier (which is one).
#[must_use]
pub(crate) fn vulnerability_fraction(
    rules: &FoodEnergyRules,
    cause: &str,
    status: &NutrientStatus,
) -> Option<Fraction> {
    let Some(maximum) = rules.vulnerabilities.get(cause) else {
        return Some((1, 1));
    };
    let mut result = (1, 1);
    for (position, index) in [1_usize, 0, 4].into_iter().enumerate() {
        let short = shortage_fraction(
            status.millionths(index),
            rules.vulnerability_threshold_pm[position],
        )?;
        result = frac_mul(result, shortage_factor(short, maximum[position])?)?;
    }
    Some(result)
}

/// The multiplier of a death's chance from low A, C and D stores, in whole millionths, one million when the cause has
/// no authored multiplier (CK-538 rule 17): the product of `1 + shortage x (maximum - 1)` for the three, kept exact
/// and rounded once.
#[must_use]
pub fn vulnerability(rules: &FoodEnergyRules, cause: &str, status: &NutrientStatus) -> Option<i64> {
    if !rules.valid() {
        return None;
    }
    vulnerability_validated(rules, cause, status)
}

/// Same as [`vulnerability`], for callers that have already verified `rules.valid()`.
#[must_use]
pub fn vulnerability_validated(
    rules: &FoodEnergyRules,
    cause: &str,
    status: &NutrientStatus,
) -> Option<i64> {
    frac_millionths(vulnerability_fraction(rules, cause, status)?)
}

/// A job's activity: the whole sum of its methods' METs over its whole count of places (CK-538 rule 12). The
/// places-weighted mean MET is `sum / places`; nothing is divided until the burn formula uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activity {
    /// The sum over the places of their methods' METs.
    pub sum: u64,
    /// The places, at least one.
    pub places: u64,
}

/// `numerator / denominator` to the nearest whole number, halves away from zero, or none for a denominator that is not
/// positive (CK-538 rule 2: one rounding, never wrapped).
#[inline]
#[must_use]
pub fn nearest(numerator: i128, denominator: i128) -> Option<i128> {
    (denominator > 0).then(|| crate::genetics::round_div(numerator, denominator))
}

/// Staffed adults at one activity level, in men/women order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaffedActivity {
    /// The job's places-weighted MET, as a whole sum over a whole count of places.
    pub activity: Activity,
    /// People in each adult cell who worked this job.
    pub people: [u64; 2],
}

/// Average an employment pool's MET across active method places, kept as a whole sum over a whole count (CK-538
/// rule 12).
#[must_use]
pub fn pooled_activity(
    building: &crate::BuildingType,
    state: &crate::BuildingState,
    job: &str,
) -> Option<Activity> {
    let levels = crate::working_method_levels(state).ok()?;
    if !building.methods.is_empty() && levels.len() != building.methods.len() {
        return None;
    }
    let entries: Vec<(&[crate::ProductionJob], u64)> = if building.methods.is_empty() {
        vec![(
            &building.jobs,
            levels
                .iter()
                .try_fold(0_u64, |sum, &n| sum.checked_add(u64::from(n)))?,
        )]
    } else {
        building
            .methods
            .iter()
            .zip(&levels)
            .map(|(method, &n)| (method.jobs.as_slice(), u64::from(n)))
            .collect()
    };
    let mut places = 0_u64;
    let mut sum = 0_u64;
    for (method, (jobs, levels)) in entries.into_iter().enumerate() {
        for row in jobs.iter().filter(|row| row.id == job) {
            let count = u64::from(row.places)
                .checked_mul(levels)?
                .checked_sub(crate::idle_places(state, method, row.places))?;
            places = places.checked_add(count)?;
            sum = sum.checked_add(count.checked_mul(u64::from(row.activity))?)?;
        }
    }
    (places > 0).then_some(Activity { sum, places })
}

/// Saved clothing balance in tenths of person-days and its exact condition carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClothingState {
    /// Opened person-days, in tenths.
    pub balance_tenths: u64,
    /// Clothing condition in per-mille.
    pub condition_pm: u16,
    carry: ExactRatio,
}

impl Default for ClothingState {
    fn default() -> Self {
        Self {
            balance_tenths: 0,
            condition_pm: 1000,
            carry: ExactRatio::ZERO,
        }
    }
}

impl ClothingState {
    /// Consume a day's need, opening the cheapest whole units first.
    /// Returns the met share and units opened, or none without mutation on overflow or invalid data.
    pub fn day(&mut self, need_tenths: u64, goods: &mut [ClothingGood]) -> Option<(u16, Vec<u64>)> {
        if self.condition_pm > 1000 || goods.iter().any(|good| good.person_days == 0) {
            return None;
        }
        let mut next = self.clone();
        let mut stocks = goods.to_vec();
        let mut opened = vec![0_u64; stocks.len()];
        let mut order = (0..stocks.len()).collect::<Vec<_>>();
        order.sort_by(|&a, &b| {
            (u128::from(stocks[a].price_milli) * u128::from(stocks[b].person_days))
                .cmp(&(u128::from(stocks[b].price_milli) * u128::from(stocks[a].person_days)))
                .then_with(|| a.cmp(&b))
        });
        for index in order {
            if next.balance_tenths >= need_tenths {
                break;
            }
            let supply = stocks[index].person_days.checked_mul(10)?;
            let units = (need_tenths - next.balance_tenths)
                .div_ceil(supply)
                .min(stocks[index].units);
            stocks[index].units -= units;
            opened[index] = units;
            next.balance_tenths = next
                .balance_tenths
                .checked_add(units.checked_mul(supply)?)?;
        }
        let taken = next.balance_tenths.min(need_tenths);
        next.balance_tenths -= taken;
        let met = if need_tenths == 0 {
            1000
        } else {
            u16::try_from(u128::from(taken) * 1000 / u128::from(need_tenths)).ok()?
        };
        let delta = if met == 1000 {
            ExactRatio::from_signed(i128::from(1000 - next.condition_pm), 30)
        } else {
            -ExactRatio::from_signed(i128::from(1000 - met), 180)
        };
        next.carry += delta;
        let whole = next.carry.to_integer();
        let change = i64::try_from(whole.clone()).ok()?;
        let condition = i64::from(next.condition_pm)
            .checked_add(change)?
            .clamp(0, 1000);
        next.carry -= ExactRatio::from_integer(whole);
        let zero = ExactRatio::ZERO;
        if (condition == 0 && next.carry < zero) || (condition == 1000 && next.carry > zero) {
            next.carry = zero;
        }
        next.condition_pm = u16::try_from(condition).ok()?;
        *self = next;
        goods.clone_from_slice(&stocks);
        Some((met, opened))
    }
}

impl Canonical for ClothingState {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.balance_tenths.encode(out)?;
        self.condition_pm.encode(out)?;
        crate::population::encode_signed(&self.carry, out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let balance_tenths = u64::decode(input)?;
        let condition_pm = u16::decode(input)?;
        let carry = crate::population::decode_signed(input)?;
        if condition_pm > 1000 || carry <= ExactRatio::from(-1) || carry >= ExactRatio::ONE {
            return Err(CanonicalError::BadTag {
                ty: "clothing condition",
                tag: 0,
            });
        }
        Ok(Self {
            balance_tenths,
            condition_pm,
            carry,
        })
    }
}

pub(crate) fn protected_pressure(exposure: &ExactRatio, cover_pm: u16) -> Option<ExactRatio> {
    if cover_pm > 1000 {
        return None;
    }
    let protected = 1_000_000_u64 - 980 * u64::from(cover_pm);
    Some(exposure * ExactRatio::from_unsigned(u128::from(protected), 1_000_000))
}

/// Saved noon coverage and accumulated disease cold pressure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColdState {
    /// Noon coverage in per-mille, fixed until the next noon.
    pub cover_pm: u16,
    /// The sum of hourly protected exposures divided by 24.
    pub cold_day: ExactRatio,
    /// Running clothing-adjusted and unheated exposure sums.
    pub icon_running: [ExactRatio; 2],
    /// Last complete noon-to-noon pair, absent until a full day completes.
    pub icon_completed: Option<[ExactRatio; 2]>,
    /// Hours accumulated in the current noon-to-noon window.
    pub icon_hours: u8,
}

impl Default for ColdState {
    fn default() -> Self {
        Self {
            cover_pm: 0,
            cold_day: ExactRatio::ZERO,
            icon_running: std::array::from_fn(|_| ExactRatio::ZERO),
            icon_completed: None,
            icon_hours: 0,
        }
    }
}

impl ColdState {
    /// Accrue one hour's protected exposure once for the pop.
    pub fn hour(
        &mut self,
        rules: &ColdRules,
        temperature_tenths: i64,
        clothing_pm: u16,
    ) -> Option<ExactRatio> {
        if self.cover_pm > 1000 || clothing_pm > 1000 {
            return None;
        }
        let exposure = rules.exposure_at(temperature_tenths)?;
        self.hour_with_exposure(&exposure, clothing_pm)
    }

    /// Calculate the hour's protected pressure without changing the stored daily accumulator.
    #[must_use]
    pub fn pressure(&self, rules: &ColdRules, temperature_tenths: i64) -> Option<ExactRatio> {
        if self.cover_pm > 1000 {
            return None;
        }
        protected_pressure(&rules.exposure_at(temperature_tenths)?, self.cover_pm)
    }

    /// Take one hour of cold into the day, and return its pressure under the cover of the home. Returns `None` for an invalid share.
    // A place has one temperature per hour, so its already-validated exposure can be reused.
    pub fn hour_with_exposure(
        &mut self,
        exposure: &ExactRatio,
        clothing_pm: u16,
    ) -> Option<ExactRatio> {
        if clothing_pm > 1000 || self.cover_pm > 1000 {
            return None;
        }
        if exposure.is_zero() {
            if !self.icon_running[0].is_zero() {
                self.icon_running[0] = saved_millionths(&self.icon_running[0])?;
            }
            if !self.icon_running[1].is_zero() {
                self.icon_running[1] = saved_millionths(&self.icon_running[1])?;
            }
            self.icon_hours = self.icon_hours.saturating_add(1).min(24);
            return Some(ExactRatio::ZERO);
        }
        let pressure = protected_pressure(exposure, self.cover_pm)?;
        if pressure.is_zero() {
            if !self.icon_running[0].is_zero() {
                self.icon_running[0] = saved_millionths(&self.icon_running[0])?;
            }
            self.icon_running[1] = saved_millionths(&(&self.icon_running[1] + exposure))?;
            self.icon_hours = self.icon_hours.saturating_add(1).min(24);
            return Some(pressure);
        }
        let clothing =
            ExactRatio::from_signed(i128::from(1000 + 2 * u64::from(1000 - clothing_pm)), 1000);
        self.icon_running[0] = saved_millionths(&(&self.icon_running[0] + &pressure * clothing))?;
        self.icon_running[1] = saved_millionths(&(&self.icon_running[1] + exposure))?;
        self.icon_hours = self.icon_hours.saturating_add(1).min(24);
        self.cold_day += &pressure / ExactRatio::from(24);
        Some(pressure)
    }

    /// Read and reset the accumulated disease pressure at the daily step.
    pub fn take_day(&mut self) -> ExactRatio {
        self.icon_completed = (self.icon_hours == 24).then(|| self.icon_running.clone());
        self.icon_running = std::array::from_fn(|_| ExactRatio::ZERO);
        self.icon_hours = 0;
        std::mem::replace(&mut self.cold_day, ExactRatio::ZERO)
    }
}

impl Canonical for ColdState {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.cover_pm.encode(out)?;
        crate::trade_data::expedition::encode_ratio(&self.cold_day, out)?;
        for value in &self.icon_running {
            encode_saved_millionths(value, out)?;
        }
        self.icon_completed.is_some().encode(out)?;
        if let Some(values) = &self.icon_completed {
            for value in values {
                encode_saved_millionths(value, out)?;
            }
        }
        self.icon_hours.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let cover_pm = u16::decode(input)?;
        let cold_day = crate::trade_data::expedition::decode_ratio(input)?;
        let icon_running = [
            decode_saved_millionths(input)?,
            decode_saved_millionths(input)?,
        ];
        let icon_completed = if bool::decode(input)? {
            Some([
                decode_saved_millionths(input)?,
                decode_saved_millionths(input)?,
            ])
        } else {
            None
        };
        let icon_hours = u8::decode(input)?;
        if cover_pm > 1000 || icon_hours > 24 {
            return Err(CanonicalError::BadTag {
                ty: "cold coverage",
                tag: 0,
            });
        }
        Ok(Self {
            cover_pm,
            cold_day,
            icon_running,
            icon_completed,
            icon_hours,
        })
    }
}

/// Selected mother's mortality multiplier, stillbirth multiplier and independent iodine disability probability, each
/// in whole millionths and each rounded once from its own exact value (CK-538 rule 17).
#[must_use]
pub fn delivery_effects(
    rules: &FoodEnergyRules,
    status: &NutrientStatus,
    marked: bool,
    obesity_pm: u16,
) -> Option<(i64, i64, i64)> {
    let iron = shortage_fraction(status.millionths(2), rules.anaemia_threshold_pm)?;
    let iodine = shortage_fraction(status.millionths(3), rules.iodine_threshold_pm)?;
    let mut maternal = frac_mul(
        vulnerability_fraction(rules, "childbirth", status)?,
        shortage_factor(iron, rules.anaemia_maternal_pm)?,
    )?;
    let mut stillbirth = shortage_factor(iodine, rules.iodine_stillbirth_pm)?;
    if marked {
        maternal = frac_mul(maternal, (i128::from(rules.pelvis_delivery_pm[0]), 1000))?;
        stillbirth = frac_mul(stillbirth, (i128::from(rules.pelvis_delivery_pm[1]), 1000))?;
    }
    maternal = frac_mul(maternal, (i128::from(obesity_pm), 1000))?;
    let disability = frac_mul(iodine, (i128::from(rules.iodine_disability_pm), 1000))?;
    Some((
        frac_millionths(maternal)?,
        frac_millionths(stillbirth)?,
        frac_millionths(disability)?,
    ))
}
