//! Hourly cold exposure and the saved noon-to-noon disease pressure.

use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::BigInt;
use num_rational::BigRational;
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
            rate_pm_year: [250, 50, 20, 50, 200],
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
    pub fn exposure_at(&self, temperature_tenths: i64) -> Option<BigRational> {
        if !self.valid() {
            return None;
        }
        if temperature_tenths >= self.exposure.last()?[0] {
            return Some(BigRational::from_integer(0.into()));
        }
        let pair = self
            .exposure
            .windows(2)
            .find(|pair| temperature_tenths <= pair[1][0])
            .unwrap_or(&self.exposure[..2]);
        let low_x = BigInt::from(pair[0][0]);
        let width = BigInt::from(pair[1][0]) - &low_x;
        let change = BigInt::from(pair[1][1]) - BigInt::from(pair[0][1]);
        let numerator =
            BigInt::from(pair[0][1]) * &width + (BigInt::from(temperature_tenths) - low_x) * change;
        Some(BigRational::new(numerator, width * 1000))
    }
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
    pub cold_day: BigRational,
}

impl Default for ColdState {
    fn default() -> Self {
        Self {
            cover_pm: 0,
            cold_day: BigRational::from_integer(0.into()),
        }
    }
}

impl ColdState {
    /// Accrue one hour's protected exposure once for the pop.
    pub fn hour(&mut self, rules: &ColdRules, temperature_tenths: i64) -> Option<BigRational> {
        if self.cover_pm > 1000 {
            return None;
        }
        let exposure = rules.exposure_at(temperature_tenths)?;
        let protected = BigRational::new(
            (1_000_000_u64 - 980 * u64::from(self.cover_pm)).into(),
            1_000_000.into(),
        );
        let pressure = exposure * protected;
        self.cold_day += &pressure / BigInt::from(24);
        Some(pressure)
    }

    /// Read and reset the accumulated disease pressure at the daily step.
    pub fn take_day(&mut self) -> BigRational {
        std::mem::replace(&mut self.cold_day, BigRational::from_integer(0.into()))
    }
}

/// Expected deaths in one cell from an already-accrued hourly pressure.
#[must_use]
pub fn expected_deaths(
    rules: &ColdRules,
    people: u64,
    stage: Stage,
    pressure: &BigRational,
    clothing_pm: u16,
) -> Option<BigRational> {
    if clothing_pm > 1000 || pressure < &BigRational::from_integer(0.into()) || !rules.valid() {
        return None;
    }
    let index = match stage {
        Stage::Infant => 0,
        Stage::Child => 1,
        Stage::Adult => 2,
        Stage::Disabled => 3,
        Stage::Elder => 4,
    };
    let clothing = BigRational::new(
        (1000 + 2 * u64::from(1000 - clothing_pm)).into(),
        1000.into(),
    );
    Some(
        pressure
            * BigRational::new(
                BigInt::from(people) * rules.rate_pm_year[index],
                (1000 * 8760).into(),
            )
            * clothing,
    )
}

impl Canonical for ColdState {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.cover_pm.encode(out)?;
        crate::expedition::encode_ratio(&self.cold_day, out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let cover_pm = u16::decode(input)?;
        let cold_day = crate::expedition::decode_ratio(input)?;
        if cover_pm > 1000 {
            return Err(CanonicalError::BadTag {
                ty: "cold coverage",
                tag: 0,
            });
        }
        Ok(Self { cover_pm, cold_day })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn hourly_cold_and_saved_disease_pressure_use_the_same_coverage() {
        let rules = ColdRules::default();
        let mut cold = ColdState {
            cover_pm: 1000,
            ..ColdState::default()
        };
        let pressure = cold.hour(&rules, 50).unwrap();
        assert_eq!(
            expected_deaths(&rules, 1000, Stage::Adult, &pressure, 1000),
            Some(BigRational::new(1.into(), 21_900.into()))
        );
        assert_eq!(cold.cold_day, BigRational::new(1.into(), 1200.into()));
        let mut bytes = Vec::new();
        cold.encode(&mut bytes).unwrap();
        let mut restored = ColdState::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(restored, cold);
        assert_eq!(restored.take_day(), BigRational::new(1.into(), 1200.into()));
        assert_eq!(restored.cold_day, BigRational::from_integer(0.into()));
        let before = cold.clone();
        assert!(expected_deaths(&rules, 1, Stage::Adult, &pressure, 1001).is_none());
        assert_eq!(cold, before);
    }

    #[test]
    fn ck457_clothing_shortfall_multiplies_cold_deaths() {
        let rules = ColdRules::default();
        let pressure = BigRational::from_integer(1.into());
        let covered = expected_deaths(&rules, 1000, Stage::Adult, &pressure, 1000).unwrap();
        let half = expected_deaths(&rules, 1000, Stage::Adult, &pressure, 500).unwrap();
        let none = expected_deaths(&rules, 1000, Stage::Adult, &pressure, 0).unwrap();
        assert_eq!(half, &covered * BigInt::from(2));
        assert_eq!(none, &covered * BigInt::from(3));
    }

    #[test]
    fn curve_interpolates_and_extends_below_minus_one_hundred() {
        let rules = ColdRules::default();
        assert_eq!(
            rules.exposure_at(140),
            Some(BigRational::from_integer(0.into()))
        );
        assert_eq!(
            rules.exposure_at(50),
            Some(BigRational::from_integer(1.into()))
        );
        assert_eq!(
            rules.exposure_at(-1000),
            Some(BigRational::from_integer(3000.into()))
        );
        assert_eq!(
            rules.exposure_at(-1400),
            Some(BigRational::from_integer(5700.into()))
        );
    }

    #[test]
    fn shipped_economy_authors_cold_rates_and_rejects_invalid_curve() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
        let mut rules = crate::Rules::load(path).unwrap();
        assert_eq!(rules.cold, ColdRules::default());
        rules.cold.exposure[1][0] = rules.cold.exposure[0][0];
        assert!(rules.validate("test").is_err());
    }
}
