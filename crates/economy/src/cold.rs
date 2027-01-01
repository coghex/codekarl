//! Hourly cold exposure and the saved noon-to-noon disease pressure.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::BigInt;
use serde::Deserialize;

use crate::population::Stage;

/// Authored cold rates, temperature exposure and hearth capacity.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ColdRules {
    /// Annual per-mille rate, infant, child, adult, disabled, elder.
    pub rate_pm_year: [u32; 5],
    /// Temperature in tenths of a degree and exposure in per-mille, coldest first.
    pub exposure: Vec<[i64; 2]>,
    /// Heat capacity in thousandths per person per day.
    pub hearth_capacity_milli_day: u64,
}

impl Default for ColdRules {
    fn default() -> Self {
        Self {
            rate_pm_year: [250, 50, 20, 200, 200],
            exposure: vec![
                [-1000, 3_000_000],
                [-600, 300_000],
                [-400, 80_000],
                [-200, 20_000],
                [-100, 8_000],
                [0, 2_500],
                [50, 1_000],
                [100, 400],
                [140, 0],
            ],
            hearth_capacity_milli_day: 555,
        }
    }
}

impl ColdRules {
    /// Whether the exposure curve is ordered and nonnegative.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.exposure.len() >= 2
            && self
                .exposure
                .windows(2)
                .all(|pair| pair[0][0] < pair[1][0] && pair[0][1] >= pair[1][1])
            && self.exposure.iter().all(|point| point[1] >= 0)
            && self.exposure.last().is_some_and(|point| point[1] == 0)
    }

    /// Exact exposure as a multiplier, extending the coldest segment below its endpoint.
    #[must_use]
    pub fn exposure_at(&self, temperature_tenths: i64) -> Option<ExactRatio> {
        if !self.valid() {
            return None;
        }
        if temperature_tenths >= self.exposure.last()?[0] {
            return Some(ExactRatio::ZERO);
        }
        let pair = self
            .exposure
            .windows(2)
            .find(|pair| temperature_tenths <= pair[1][0])
            .unwrap_or(&self.exposure[..2]);
        if let Some(value) = small_exposure(pair[0], pair[1], temperature_tenths) {
            return Some(value);
        }
        let low_x = BigInt::from(pair[0][0]);
        let width = BigInt::from(pair[1][0]) - &low_x;
        let change = BigInt::from(pair[1][1]) - BigInt::from(pair[0][1]);
        let numerator =
            BigInt::from(pair[0][1]) * &width + (BigInt::from(temperature_tenths) - low_x) * change;
        Some(ExactRatio::new(numerator, width * 1000))
    }
}

// Interpolation is exact in native integers when its products fit; otherwise use BigInt.
fn small_exposure(low: [i64; 2], high: [i64; 2], temperature: i64) -> Option<ExactRatio> {
    let width = i128::from(high[0]) - i128::from(low[0]);
    let change = i128::from(high[1]) - i128::from(low[1]);
    let numerator = i128::from(low[1])
        .checked_mul(width)?
        .checked_add((i128::from(temperature) - i128::from(low[0])).checked_mul(change)?)?;
    let denominator = width.checked_mul(1000)?;
    let numerator = u128::try_from(numerator).ok()?;
    let denominator = u128::try_from(denominator)
        .ok()
        .filter(|&value| value != 0)?;
    Some(ExactRatio::from_unsigned(numerator, denominator))
}

fn protected_pressure(exposure: &ExactRatio, cover_pm: u16) -> Option<ExactRatio> {
    if cover_pm > 1000 {
        return None;
    }
    let protected = 1_000_000_u64 - 980 * u64::from(cover_pm);
    Some(exposure * ExactRatio::from_unsigned(u128::from(protected), 1_000_000))
}

/// Calculate noon's protected share, in per-mille, from survival heat and capacity.
#[must_use]
pub fn coverage_pm(need: u64, burned: u64, people: u64, capacity: u64) -> Option<u16> {
    if burned > need {
        return None;
    }
    if need == 0 {
        return Some(1000);
    }
    let need = u128::from(need);
    let heat = (u128::from(burned) * 1000 / need).min(1000);
    let total_capacity = u128::from(capacity) * u128::from(people);
    let capacity_share = if total_capacity >= need {
        1000
    } else {
        total_capacity * 1000 / need
    };
    u16::try_from(heat * capacity_share / 1000).ok()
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

    // A place has one temperature per hour, so its already-validated exposure can be reused.
    pub(crate) fn hour_with_exposure(
        &mut self,
        exposure: &ExactRatio,
        clothing_pm: u16,
    ) -> Option<ExactRatio> {
        if clothing_pm > 1000 || self.cover_pm > 1000 {
            return None;
        }
        if exposure.is_zero() {
            if !self.icon_running[0].is_zero() {
                self.icon_running[0] = crate::food_energy::saved_millionths(&self.icon_running[0])?;
            }
            if !self.icon_running[1].is_zero() {
                self.icon_running[1] = crate::food_energy::saved_millionths(&self.icon_running[1])?;
            }
            self.icon_hours = self.icon_hours.saturating_add(1).min(24);
            return Some(ExactRatio::ZERO);
        }
        let pressure = protected_pressure(exposure, self.cover_pm)?;
        if pressure.is_zero() {
            if !self.icon_running[0].is_zero() {
                self.icon_running[0] = crate::food_energy::saved_millionths(&self.icon_running[0])?;
            }
            self.icon_running[1] =
                crate::food_energy::saved_millionths(&(&self.icon_running[1] + exposure))?;
            self.icon_hours = self.icon_hours.saturating_add(1).min(24);
            return Some(pressure);
        }
        let clothing =
            ExactRatio::from_signed(i128::from(1000 + 2 * u64::from(1000 - clothing_pm)), 1000);
        self.icon_running[0] =
            crate::food_energy::saved_millionths(&(&self.icon_running[0] + &pressure * clothing))?;
        self.icon_running[1] =
            crate::food_energy::saved_millionths(&(&self.icon_running[1] + exposure))?;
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

/// Expected deaths in one cell from an already-accrued hourly pressure.
#[must_use]
pub fn expected_deaths(
    rules: &ColdRules,
    people: u64,
    stage: Stage,
    pressure: &ExactRatio,
    clothing_pm: u16,
) -> Option<ExactRatio> {
    expected_deaths_scaled(rules, people, stage, pressure, clothing_pm, 1)
}

// The population ledger uses millionths; applying the scale before reduction avoids a second gcd.
#[cfg(test)]
pub(crate) fn expected_deaths_millionths(
    rules: &ColdRules,
    people: u64,
    stage: Stage,
    pressure: &ExactRatio,
    clothing_pm: u16,
) -> Option<ExactRatio> {
    expected_deaths_scaled(rules, people, stage, pressure, clothing_pm, 1_000_000)
}

// Caller has already verified `rules.valid()` (for example via `exposure_at`).
pub(crate) fn expected_deaths_millionths_validated(
    rules: &ColdRules,
    people: u64,
    stage: Stage,
    pressure: &ExactRatio,
    clothing_pm: u16,
) -> Option<ExactRatio> {
    expected_deaths_scaled_inner(rules, people, stage, pressure, clothing_pm, 1_000_000)
}

fn expected_deaths_scaled(
    rules: &ColdRules,
    people: u64,
    stage: Stage,
    pressure: &ExactRatio,
    clothing_pm: u16,
    scale: u64,
) -> Option<ExactRatio> {
    if !rules.valid() {
        return None;
    }
    expected_deaths_scaled_inner(rules, people, stage, pressure, clothing_pm, scale)
}

fn expected_deaths_scaled_inner(
    rules: &ColdRules,
    people: u64,
    stage: Stage,
    pressure: &ExactRatio,
    clothing_pm: u16,
    scale: u64,
) -> Option<ExactRatio> {
    if clothing_pm > 1000 || pressure < &ExactRatio::ZERO {
        return None;
    }
    let index = match stage {
        Stage::Infant => 0,
        Stage::Child => 1,
        Stage::Adult => 2,
        Stage::Disabled => 3,
        Stage::Elder => 4,
    };
    if people == 0 || rules.rate_pm_year[index] == 0 || pressure.is_zero() {
        return Some(ExactRatio::ZERO);
    }
    let clothing = 1000 + 2 * u64::from(1000 - clothing_pm);
    if let Some(value) =
        small_expected_deaths(pressure, people, rules.rate_pm_year[index], clothing, scale)
    {
        return Some(value);
    }
    // Reduce once after multiplying the exact factors; BigInt preserves the full input range.
    let mut numerator =
        pressure.numer() * BigInt::from(people) * rules.rate_pm_year[index] * clothing;
    if scale != 1 {
        numerator *= scale;
    }
    Some(ExactRatio::new(
        numerator,
        pressure.denom() * BigInt::from(1000_u64 * 8760 * 1000),
    ))
}

// The common case fits native integers; checked multiplication falls back to BigInt otherwise.
fn small_expected_deaths(
    pressure: &ExactRatio,
    people: u64,
    rate: u32,
    clothing: u64,
    scale: u64,
) -> Option<ExactRatio> {
    let (n, d) = pressure.unsigned_parts()?;
    let numerator = n
        .checked_mul(u128::from(people))?
        .checked_mul(u128::from(rate))?
        .checked_mul(u128::from(clothing))?
        .checked_mul(u128::from(scale))?;
    let denominator = d.checked_mul(1000_u128 * 8760 * 1000)?;
    Some(ExactRatio::from_unsigned(numerator, denominator))
}

impl Canonical for ColdState {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.cover_pm.encode(out)?;
        crate::trade_data::expedition::encode_ratio(&self.cold_day, out)?;
        for value in &self.icon_running {
            crate::food_energy::encode_saved_millionths(value, out)?;
        }
        self.icon_completed.is_some().encode(out)?;
        if let Some(values) = &self.icon_completed {
            for value in values {
                crate::food_energy::encode_saved_millionths(value, out)?;
            }
        }
        self.icon_hours.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let cover_pm = u16::decode(input)?;
        let cold_day = crate::trade_data::expedition::decode_ratio(input)?;
        let icon_running = [
            crate::food_energy::decode_saved_millionths(input)?,
            crate::food_energy::decode_saved_millionths(input)?,
        ];
        let icon_completed = if bool::decode(input)? {
            Some([
                crate::food_energy::decode_saved_millionths(input)?,
                crate::food_energy::decode_saved_millionths(input)?,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_expected_deaths(
        rules: &ColdRules,
        people: u64,
        stage: Stage,
        pressure: &ExactRatio,
        clothing_pm: u16,
    ) -> Option<ExactRatio> {
        if clothing_pm > 1000 || pressure < &ExactRatio::ZERO || !rules.valid() {
            return None;
        }
        let index = match stage {
            Stage::Infant => 0,
            Stage::Child => 1,
            Stage::Adult => 2,
            Stage::Disabled => 3,
            Stage::Elder => 4,
        };
        let clothing =
            ExactRatio::from_signed(i128::from(1000 + 2 * u64::from(1000 - clothing_pm)), 1000);
        Some(
            pressure
                * ExactRatio::new(
                    BigInt::from(people) * rules.rate_pm_year[index],
                    (1000 * 8760).into(),
                )
                * clothing,
        )
    }

    fn reference_exposure(rules: &ColdRules, temperature: i64) -> Option<ExactRatio> {
        if !rules.valid() {
            return None;
        }
        if temperature >= rules.exposure.last()?[0] {
            return Some(ExactRatio::ZERO);
        }
        let pair = rules
            .exposure
            .windows(2)
            .find(|pair| temperature <= pair[1][0])
            .unwrap_or(&rules.exposure[..2]);
        let low_x = BigInt::from(pair[0][0]);
        let width = BigInt::from(pair[1][0]) - &low_x;
        let change = BigInt::from(pair[1][1]) - BigInt::from(pair[0][1]);
        let numerator =
            BigInt::from(pair[0][1]) * &width + (BigInt::from(temperature) - low_x) * change;
        Some(ExactRatio::new(numerator, width * 1000))
    }

    fn assert_canonical_ratio_eq(actual: Option<ExactRatio>, reference: Option<ExactRatio>) {
        assert_eq!(actual, reference);
        if let (Some(actual), Some(reference)) = (actual, reference) {
            assert_eq!(
                (actual.numer(), actual.denom()),
                (reference.numer(), reference.denom())
            );
        }
    }

    #[test]
    fn cold_exposure_matches_the_original_exact_interpolation() {
        let extreme = ColdRules {
            exposure: vec![[i64::MIN, i64::MAX], [0, 1], [i64::MAX, 0]],
            ..ColdRules::default()
        };
        let mut invalid = ColdRules::default();
        invalid.exposure.clear();
        for rules in [ColdRules::default(), extreme, invalid] {
            for temperature in [
                i64::MIN,
                -1001,
                -1000,
                -601,
                -600,
                -1,
                0,
                1,
                139,
                140,
                i64::MAX,
            ] {
                assert_canonical_ratio_eq(
                    rules.exposure_at(temperature),
                    reference_exposure(&rules, temperature),
                );
            }
        }
    }

    #[test]
    fn expected_cold_deaths_match_the_original_exact_calculation() {
        let rules = ColdRules::default();
        let stages = [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ];
        let pressures = [
            ExactRatio::ZERO,
            rules.exposure_at(140).unwrap(),
            rules.exposure_at(-1000).unwrap(),
            rules.exposure_at(-1001).unwrap(),
            ExactRatio::from_signed(17, 31),
            ExactRatio::from_signed(2, 4),
            ExactRatio::from_signed(0, 7),
            ExactRatio::from(-1),
        ];
        for people in [0, 1, 50, 1000, u64::MAX] {
            for stage in stages {
                for pressure in &pressures {
                    for clothing in [0, 1, 500, 999, 1000, 1001] {
                        assert_canonical_ratio_eq(
                            expected_deaths(&rules, people, stage, pressure, clothing),
                            reference_expected_deaths(&rules, people, stage, pressure, clothing),
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn cold_death_native_path_falls_back_on_arbitrary_precision_inputs() {
        let rules = ColdRules::default();
        let ordinary = ExactRatio::from_signed(17, 31);
        assert!(small_expected_deaths(&ordinary, 50, 20, 2000, 1_000_000).is_some());
        let huge = ExactRatio::new(BigInt::from(1_u8) << 200, 3.into());
        let tiny = ExactRatio::new(1.into(), BigInt::from(1_u8) << 200);
        for pressure in [huge, tiny] {
            assert!(
                small_expected_deaths(&pressure, u64::MAX, u32::MAX, 3000, 1_000_000).is_none()
            );
            for scale in [1_u64, 1_000_000] {
                let reference =
                    reference_expected_deaths(&rules, u64::MAX, Stage::Adult, &pressure, 0)
                        .map(|value| value * BigInt::from(scale));
                let actual =
                    expected_deaths_scaled(&rules, u64::MAX, Stage::Adult, &pressure, 0, scale);
                assert_canonical_ratio_eq(actual, reference);
            }
        }
    }

    #[test]
    fn millionth_cold_deaths_match_the_original_scaled_calculation() {
        let rules = ColdRules::default();
        for people in [0, 1, 50, 1000, u64::MAX] {
            for stage in [
                Stage::Infant,
                Stage::Child,
                Stage::Adult,
                Stage::Disabled,
                Stage::Elder,
            ] {
                for pressure in [
                    ExactRatio::ZERO,
                    rules.exposure_at(-1000).unwrap(),
                    ExactRatio::from_signed(17, 31),
                ] {
                    for clothing in [0, 500, 1000, 1001] {
                        let reference =
                            reference_expected_deaths(&rules, people, stage, &pressure, clothing)
                                .map(|value| value * BigInt::from(1_000_000));
                        assert_canonical_ratio_eq(
                            expected_deaths_millionths(&rules, people, stage, &pressure, clothing),
                            reference,
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn expected_deaths_keeps_extreme_rates_and_invalid_rules() {
        let pressure = ExactRatio::from_signed(2, 4);
        for rate in [0, 1, u32::MAX] {
            let rules = ColdRules {
                rate_pm_year: [rate; 5],
                ..ColdRules::default()
            };
            for people in [0, 1, u64::MAX] {
                for clothing in [0, 1000, 1001] {
                    assert_eq!(
                        expected_deaths(&rules, people, Stage::Adult, &pressure, clothing),
                        reference_expected_deaths(
                            &rules,
                            people,
                            Stage::Adult,
                            &pressure,
                            clothing
                        ),
                    );
                }
            }
        }
    }

    fn reference_cold_hour(
        state: &mut ColdState,
        rules: &ColdRules,
        temperature: i64,
    ) -> Option<ExactRatio> {
        if state.cover_pm > 1000 {
            return None;
        }
        let exposure = rules.exposure_at(temperature)?;
        let protected = ExactRatio::from_signed(
            i128::from(1_000_000_u64 - 980 * u64::from(state.cover_pm)),
            1_000_000,
        );
        let pressure = exposure * protected;
        state.cold_day += &pressure / BigInt::from(24);
        Some(pressure)
    }

    #[test]
    fn hourly_cold_matches_the_original_exact_calculation() {
        let rules = ColdRules::default();
        for cover in [0, 1, 500, 999, 1000, 1001] {
            let mut actual = ColdState {
                cover_pm: cover,
                cold_day: ExactRatio::from_signed(7, 13),
                ..ColdState::default()
            };
            let mut reference = actual.clone();
            for temperature in [-1001, -1000, -600, -1, 0, 50, 139, 140, 141] {
                assert_eq!(
                    actual.hour(&rules, temperature, 1000),
                    reference_cold_hour(&mut reference, &rules, temperature)
                );
                assert_eq!(
                    actual.cold_day, reference.cold_day,
                    "cover={cover} temperature={temperature}"
                );
            }
        }
    }

    #[test]
    fn named_pressure_matches_the_original_hour_without_mutating_state() {
        let mut invalid = ColdRules::default();
        invalid.exposure.clear();
        for rules in [ColdRules::default(), invalid] {
            for cover_pm in [0, 1, 500, 1000, 1001] {
                for temperature in [-1001, -1000, -100, 0, 139, 140, 141] {
                    let state = ColdState {
                        cover_pm,
                        cold_day: ExactRatio::from_signed(2, 4),
                        ..ColdState::default()
                    };
                    let mut reference = state.clone();
                    let original = reference_cold_hour(&mut reference, &rules, temperature);
                    let before = state.cold_day.clone();
                    assert_canonical_ratio_eq(state.pressure(&rules, temperature), original);
                    assert_eq!(
                        (state.cold_day.numer(), state.cold_day.denom()),
                        (before.numer(), before.denom())
                    );
                }
            }
        }
    }

    #[test]
    fn zero_shortcuts_preserve_validation_and_existing_state() {
        let mut invalid = ColdRules::default();
        invalid.exposure.clear();
        let zero = ExactRatio::ZERO;
        assert_eq!(expected_deaths(&invalid, 0, Stage::Adult, &zero, 0), None);
        let rules = ColdRules::default();
        for cold_day in [
            ExactRatio::from_signed(2, 4),
            ExactRatio::from_signed(0, 7),
            ExactRatio::ZERO,
        ] {
            let mut actual = ColdState {
                cover_pm: 0,
                cold_day,
                ..ColdState::default()
            };
            let mut reference = actual.clone();
            assert_eq!(
                actual.hour(&rules, 140, 1000),
                reference_cold_hour(&mut reference, &rules, 140)
            );
            assert_eq!(actual.cold_day.numer(), reference.cold_day.numer());
            assert_eq!(actual.cold_day.denom(), reference.cold_day.denom());
        }
    }

    #[test]
    fn noon_coverage_respects_both_fuel_and_capacity() {
        assert_eq!(coverage_pm(0, 0, 0, 555), Some(1000));
        assert_eq!(coverage_pm(1000, 1000, 1, 555), Some(555));
        assert_eq!(coverage_pm(1000, 500, 1, 555), Some(277));
        assert_eq!(coverage_pm(1000, 1001, 1, 555), None);
        assert_eq!(
            coverage_pm(u64::MAX, u64::MAX, u64::MAX, u64::MAX),
            Some(1000)
        );
    }

    #[test]
    fn reused_exposure_matches_hourly_pressure_and_icon_across_reload() {
        let rules = ColdRules::default();
        let mut regular = ColdState::default();
        let mut reused = ColdState::default();
        for hour in 0..24 {
            let temperature = if hour < 12 { 50 } else { 200 };
            let clothing = if hour < 12 { 800 } else { 1000 };
            regular.cover_pm = 700;
            reused.cover_pm = 700;
            let exposure = rules.exposure_at(temperature).unwrap();
            assert_eq!(
                regular.hour(&rules, temperature, clothing),
                reused.hour_with_exposure(&exposure, clothing)
            );
            if hour == 11 {
                let mut bytes = Vec::new();
                reused.encode(&mut bytes).unwrap();
                reused = ColdState::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(regular.take_day(), reused.take_day());
        assert_eq!(regular, reused);
    }

    #[test]
    fn completed_icon_window_saves_hourly_cover_and_clothing() {
        let rules = ColdRules::default();
        let mut cold = ColdState::default();
        assert!(cold.icon_completed.is_none());
        for hour in 0..24 {
            cold.cover_pm = if hour < 12 { 0 } else { 1000 };
            cold.hour(&rules, 50, if hour < 12 { 1000 } else { 500 })
                .unwrap();
            if hour == 11 {
                let mut bytes = Vec::new();
                cold.encode(&mut bytes).unwrap();
                cold = ColdState::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        cold.take_day();
        let pair = cold.icon_completed.as_ref().unwrap();
        assert_eq!(&pair[0] / &pair[1], ExactRatio::from_signed(13, 25));
        let mut bytes = Vec::new();
        cold.encode(&mut bytes).unwrap();
        assert_eq!(ColdState::decode(&mut Reader::new(&bytes)).unwrap(), cold);
        assert_eq!(cold.icon_hours, 0);
    }

    #[test]
    fn hourly_cold_and_saved_disease_pressure_use_the_same_coverage() {
        let rules = ColdRules::default();
        let mut cold = ColdState {
            cover_pm: 1000,
            ..ColdState::default()
        };
        let pressure = cold.hour(&rules, 50, 1000).unwrap();
        assert_eq!(
            expected_deaths(&rules, 1000, Stage::Adult, &pressure, 1000),
            Some(ExactRatio::from_signed(1, 21_900))
        );
        assert_eq!(cold.cold_day, ExactRatio::from_signed(1, 1200));
        let mut bytes = Vec::new();
        cold.encode(&mut bytes).unwrap();
        let mut restored = ColdState::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(restored, cold);
        assert_eq!(restored.take_day(), ExactRatio::from_signed(1, 1200));
        assert_eq!(restored.cold_day, ExactRatio::ZERO);
        let before = cold.clone();
        assert!(expected_deaths(&rules, 1, Stage::Adult, &pressure, 1001).is_none());
        assert_eq!(cold, before);
    }

    #[test]
    fn the_infirm_die_of_cold_at_the_elders_rate() {
        let rules = ColdRules::default();
        let mut cold = ColdState {
            cover_pm: 1000,
            ..ColdState::default()
        };
        let pressure = cold.hour(&rules, 50, 1000).unwrap();
        for (stage, hours) in [
            (Stage::Disabled, 2_190),
            (Stage::Elder, 2_190),
            (Stage::Adult, 21_900),
        ] {
            assert_eq!(
                expected_deaths(&rules, 1000, stage, &pressure, 1000),
                Some(ExactRatio::from_signed(1, hours))
            );
        }
    }

    #[test]
    fn ck457_clothing_shortfall_multiplies_cold_deaths() {
        let rules = ColdRules::default();
        let pressure = ExactRatio::ONE;
        let covered = expected_deaths(&rules, 1000, Stage::Adult, &pressure, 1000).unwrap();
        let half = expected_deaths(&rules, 1000, Stage::Adult, &pressure, 500).unwrap();
        let none = expected_deaths(&rules, 1000, Stage::Adult, &pressure, 0).unwrap();
        assert_eq!(half, &covered * BigInt::from(2));
        assert_eq!(none, &covered * BigInt::from(3));
    }

    #[test]
    fn curve_interpolates_and_extends_below_minus_one_hundred() {
        let rules = ColdRules::default();
        assert_eq!(rules.exposure_at(140), Some(ExactRatio::ZERO));
        assert_eq!(rules.exposure_at(50), Some(ExactRatio::ONE));
        assert_eq!(rules.exposure_at(-1000), Some(ExactRatio::from(3000)));
        assert_eq!(rules.exposure_at(-1400), Some(ExactRatio::from(5700)));
    }

    #[test]
    fn shipped_economy_authors_cold_rates_and_rejects_invalid_curve() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
        let mut rules = crate::Rules::load(path).unwrap();
        assert_eq!(rules.cold, ColdRules::default());
        assert_eq!(rules.cold.rate_pm_year, [250, 50, 20, 200, 200]);
        rules.cold.exposure[1][0] = rules.cold.exposure[0][0];
        assert!(rules.validate("test").is_err());
    }

    #[test]
    fn validated_millionths_matches_checked_millionths_across_stages_and_pressures() {
        let rules = ColdRules::default();
        assert!(rules.valid());
        let pressures = [
            ExactRatio::ZERO,
            ExactRatio::from_signed(1, 24),
            ExactRatio::from_signed(17, 31),
            ExactRatio::from(3000),
            ExactRatio::from(-1),
        ];
        for people in [0, 1, 50, 1000] {
            for stage in [
                Stage::Infant,
                Stage::Child,
                Stage::Adult,
                Stage::Disabled,
                Stage::Elder,
            ] {
                for pressure in &pressures {
                    for clothing in [0, 500, 1000, 1001] {
                        assert_canonical_ratio_eq(
                            expected_deaths_millionths_validated(
                                &rules, people, stage, pressure, clothing,
                            ),
                            expected_deaths_millionths(&rules, people, stage, pressure, clothing),
                        );
                    }
                }
            }
        }
    }
}
