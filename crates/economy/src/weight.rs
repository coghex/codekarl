//! Saved population weight and starvation pressure.

use ck_sim::{Canonical, CanonicalError, Reader};
use num_rational::BigRational;
use serde::Deserialize;

use crate::population::{Sex, Stage};

/// Authored daily weight and starvation values.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct WeightRules {
    /// Monthly weight loss in per-mille at each necessities shortfall.
    pub loss: [[i64; 2]; 4],
    /// Annual starvation per-mille at each baseline-relative weight.
    pub starvation: [[i64; 2]; 5],
    /// Monthly recovery in per-mille while below baseline.
    pub recovery_pm_month: u16,
    /// Maximum target increase in per-mille at full luxuries.
    pub luxury_target_pm: u16,
    /// Days in the above-baseline relaxation divisor.
    pub relaxation_days: u16,
    /// Starvation multipliers in per-mille, infant through elder.
    pub starvation_stage_pm: [u16; 5],
    /// Male starvation multiplier in per-mille.
    pub starvation_men_pm: u16,
}

impl Default for WeightRules {
    fn default() -> Self {
        Self {
            loss: [[0, 0], [500, 40], [700, 70], [1000, 250]],
            starvation: [[600, 6000], [700, 500], [750, 20], [800, 5], [850, 0]],
            recovery_pm_month: 40,
            luxury_target_pm: 100,
            relaxation_days: 365,
            starvation_stage_pm: [2000, 1500, 1000, 1500, 2000],
            starvation_men_pm: 1200,
        }
    }
}

impl WeightRules {
    /// Whether both curves and all divisors are safe and ordered.
    #[must_use]
    pub fn valid(&self) -> bool {
        let curve = |points: &[[i64; 2]]| {
            points.windows(2).all(|pair| pair[0][0] < pair[1][0])
                && points.iter().all(|point| {
                    (0..=100_000).contains(&point[0]) && (0..=100_000).contains(&point[1])
                })
        };
        curve(&self.loss)
            && self.loss[0][0] == 0
            && self.loss[3][0] == 1000
            && curve(&self.starvation)
            && self.relaxation_days > 0
    }
}

// Return an exact curve value as a numerator and positive denominator.
fn curve(points: &[[i64; 2]], value: i128, scale: i128) -> Option<(i128, i128)> {
    let first = *points.first()?;
    let last = *points.last()?;
    if value <= i128::from(first[0]) * scale {
        return Some((first[1].into(), 1));
    }
    if value >= i128::from(last[0]) * scale {
        return Some((last[1].into(), 1));
    }
    for pair in points.windows(2) {
        let low = i128::from(pair[0][0]) * scale;
        let high = i128::from(pair[1][0]) * scale;
        if value <= high {
            let width = high - low;
            return Some((
                i128::from(pair[0][1]) * width
                    + (value - low) * i128::from(pair[1][1] - pair[0][1]),
                width,
            ));
        }
    }
    None
}

fn rounded(numerator: i128, denominator: i128) -> Option<i128> {
    if denominator <= 0 {
        return None;
    }
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    if remainder.unsigned_abs() >= u128::try_from((denominator + 1) / 2).ok()? {
        quotient.checked_add(if numerator < 0 { -1 } else { 1 })
    } else {
        Some(quotient)
    }
}

/// Minimum body weight in saved grams, rounded upward from BMI and height in thousandths of a centimetre.
#[must_use]
pub fn minimum_grams(minimum_bmi: u16, height_milli_cm: i64) -> Option<i64> {
    if minimum_bmi == 0 || height_milli_cm <= 0 {
        return None;
    }
    let height = i128::from(height_milli_cm);
    let numerator = i128::from(minimum_bmi)
        .checked_mul(height)?
        .checked_mul(height)?;
    i64::try_from(numerator.checked_add(9_999_999)? / 10_000_000).ok()
}

/// Minimum weight as whole billionths of baseline, rounded upward.
#[must_use]
pub fn minimum_ratio(
    minimum_bmi: u16,
    height_milli_cm: i64,
    baseline_kg_milli: i64,
) -> Option<i64> {
    if minimum_bmi == 0 || height_milli_cm <= 0 || baseline_kg_milli <= 0 {
        return None;
    }
    let height = i128::from(height_milli_cm);
    let numerator = i128::from(minimum_bmi)
        .checked_mul(height)?
        .checked_mul(height)?
        .checked_mul(100)?;
    let denominator = i128::from(baseline_kg_milli);
    i64::try_from(numerator.checked_add(denominator - 1)? / denominator).ok()
}

/// Weight in whole billionths of the genetic baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Weight(i64);

impl Default for Weight {
    fn default() -> Self {
        Self(1_000_000_000)
    }
}

impl Weight {
    /// Construct from millionths of baseline; no floor is imposed.
    #[must_use]
    pub fn new(value: i64) -> Self {
        Self(value.saturating_mul(1000))
    }

    /// Construct from baseline-relative millionths, rounded to the nearest billionth.
    #[must_use]
    pub fn from_exact(value: BigRational) -> Option<Self> {
        let units = (value * BigRational::from_integer(1000.into()))
            .round()
            .to_integer();
        Some(Self(i64::try_from(units).ok()?))
    }

    /// Baseline-relative millionths, rounded down for legacy readers.
    #[must_use]
    pub const fn value(&self) -> i64 {
        self.0.div_euclid(1000)
    }

    /// Baseline-relative millionths with the saved billionth precision.
    #[must_use]
    pub fn exact_value(&self) -> BigRational {
        BigRational::new(self.0.into(), 1000.into())
    }

    /// Stored billionths of the baseline.
    #[must_use]
    pub const fn billionths(&self) -> i64 {
        self.0
    }

    /// Apply one day's nutrition. Returns false without change for invalid inputs or overflow.
    pub fn day(&mut self, rules: &WeightRules, necessities_pm: u16, luxuries_pm: u16) -> bool {
        if necessities_pm > 1000 || luxuries_pm > 1000 || !rules.valid() {
            return false;
        }
        let short = i128::from(1000 - necessities_pm);
        let target = 1_000_000_i128 + i128::from(luxuries_pm) * i128::from(rules.luxury_target_pm);
        let weight = i128::from(self.value());
        let next = if short > 0 {
            let Some((loss_numerator, loss_denominator)) = curve(&rules.loss, short, 1) else {
                return false;
            };
            let Some(loss) = rounded(loss_numerator * 1000, loss_denominator * 30) else {
                return false;
            };
            weight - loss
        } else if weight < 1_000_000 {
            let Some(gain) = rounded(i128::from(rules.recovery_pm_month) * 1000, 30) else {
                return false;
            };
            (weight + gain).min(target)
        } else {
            let Some(change) = rounded(target - weight, i128::from(rules.relaxation_days)) else {
                return false;
            };
            weight + change
        };
        let Ok(next) = i64::try_from(next) else {
            return false;
        };
        self.0 = match next.checked_mul(1000) {
            Some(value) => value,
            None => return false,
        };
        true
    }

    /// Apply an exact energy balance to this person's baseline-relative weight.
    /// The saved fractional carry makes repeated small changes independent of rounding.
    pub fn energy_day(
        &mut self,
        rules: &crate::food_energy::FoodEnergyRules,
        intake: &BigRational,
        burn: &BigRational,
        baseline_kg: &BigRational,
    ) -> bool {
        self.energy_day_with_floor(rules, intake, burn, baseline_kg, i64::MIN)
    }

    /// Apply a balance while a floor stops losses without raising a lighter weight.
    pub fn energy_day_with_floor(
        &mut self,
        rules: &crate::food_energy::FoodEnergyRules,
        intake: &BigRational,
        burn: &BigRational,
        baseline_kg: &BigRational,
        floor: i64,
    ) -> bool {
        if baseline_kg <= &BigRational::from_integer(0.into())
            || intake < &BigRational::from_integer(0.into())
            || burn < &BigRational::from_integer(0.into())
        {
            return false;
        }
        let Some(change) = crate::food_energy::weight_change(rules, intake, burn) else {
            return false;
        };
        let delta = (change * BigRational::from_integer(1_000_000_000.into()) / baseline_kg)
            .round()
            .to_integer();
        let Ok(delta) = i64::try_from(delta) else {
            return false;
        };
        let Some(next) = self.0.checked_add(delta) else {
            return false;
        };
        self.0 = if delta < 0 {
            next.max(floor.min(self.0))
        } else {
            next
        };
        true
    }

    /// Annual starvation rate in per-mille, with stage and sex multipliers.
    #[must_use]
    pub fn starvation_pm(
        &self,
        rules: &WeightRules,
        sex: Sex,
        stage: Stage,
    ) -> Option<BigRational> {
        if !rules.valid() {
            return None;
        }
        let (numerator, denominator) = curve(&rules.starvation, i128::from(self.0), 1_000_000)?;
        let base = BigRational::new(numerator.into(), denominator.into());
        let index = match stage {
            Stage::Infant => 0,
            Stage::Child => 1,
            Stage::Adult => 2,
            Stage::Disabled => 3,
            Stage::Elder => 4,
        };
        let age = BigRational::new(rules.starvation_stage_pm[index].into(), 1000.into());
        let sex_factor = if sex == Sex::Man {
            BigRational::new(rules.starvation_men_pm.into(), 1000.into())
        } else {
            BigRational::from_integer(1.into())
        };
        Some(base * age * sex_factor)
    }

    /// Blend one person's weight into this cell with halves away from zero.
    pub fn add_person(&mut self, existing: u64, person: &Self) -> bool {
        self.mix(existing, person, 1)
    }

    /// Blend a moving group into this cell with a people-weighted mean.
    pub fn mix(&mut self, existing: u64, incoming: &Self, count: u64) -> bool {
        let Some(total) = existing.checked_add(count).filter(|&total| total > 0) else {
            return false;
        };
        let Some(numerator) = i128::from(self.0)
            .checked_mul(i128::from(existing))
            .and_then(|a| {
                i128::from(incoming.0)
                    .checked_mul(i128::from(count))
                    .and_then(|b| a.checked_add(b))
            })
        else {
            return false;
        };
        let Some(mean) = rounded(numerator, i128::from(total)) else {
            return false;
        };
        let Ok(mean) = i64::try_from(mean) else {
            return false;
        };
        self.0 = mean;
        true
    }
}

impl Canonical for Weight {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.0.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self(i64::decode(input)?))
    }
}

/// Saved weight for all ten life-stage and sex cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellWeights {
    /// In stage order, men before women.
    pub cells: [Weight; 10],
}

impl Default for CellWeights {
    fn default() -> Self {
        Self {
            cells: std::array::from_fn(|_| Weight::default()),
        }
    }
}

impl CellWeights {
    /// Apply the day's pop-wide nutrition to every cell atomically.
    pub fn day(&mut self, rules: &WeightRules, necessities_pm: u16, luxuries_pm: u16) -> bool {
        let mut next = self.clone();
        if next
            .cells
            .iter_mut()
            .any(|cell| !cell.day(rules, necessities_pm, luxuries_pm))
        {
            return false;
        }
        *self = next;
        true
    }
}

impl Canonical for CellWeights {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        for cell in &self.cells {
            cell.encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let mut cells = std::array::from_fn(|_| Weight::default());
        for cell in &mut cells {
            *cell = Weight::decode(input)?;
        }
        Ok(Self { cells })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r8_quarter_kcal_changes_each_day_and_roundtrips() {
        use ck_sim::Canonical;
        let rules = crate::food_energy::FoodEnergyRules::default();
        let burn = BigRational::from_integer(2000.into());
        let surplus = BigRational::new(8001.into(), 4.into());
        let deficit = BigRational::new(7999.into(), 4.into());
        let kg = BigRational::from_integer(68.into());
        let mut gain = Weight::default();
        let mut loss = Weight::default();
        for day in 0..10 {
            let before = gain.billionths();
            assert!(gain.energy_day(&rules, &surplus, &burn, &kg));
            assert_eq!(gain.billionths() - before, 354);
            let before = loss.billionths();
            assert!(loss.energy_day(&rules, &deficit, &burn, &kg));
            assert_eq!(loss.billionths() - before, -477);
            if day == 4 {
                let mut bytes = Vec::new();
                gain.encode(&mut bytes).unwrap();
                gain = Weight::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(gain.billionths(), 1_000_003_540);
    }

    #[test]
    fn daily_weight_follows_piecewise_shortfall_and_recovery() {
        let mut value = Weight::default();
        for _ in 0..30 {
            assert!(value.day(&WeightRules::default(), 500, 0));
        }
        assert_eq!(value.value(), 960_010);
        for _ in 0..30 {
            assert!(value.day(&WeightRules::default(), 1000, 0));
        }
        assert_eq!(value.value(), 1_000_000);
        assert!(value.day(&WeightRules::default(), 1000, 1000));
        assert_eq!(value.value(), 1_000_274);
        let before = value.clone();
        assert!(!value.day(&WeightRules::default(), 1001, 0));
        assert_eq!(value, before);
        let mut authored = WeightRules::default();
        authored.loss[1][1] = 80;
        let mut other = Weight::default();
        assert!(other.day(&authored, 500, 0));
        assert_eq!(other.value(), 997_333);
        authored.relaxation_days = 0;
        let before = other.clone();
        assert!(!other.day(&authored, 1000, 0));
        assert_eq!(other, before);
    }

    #[test]
    fn starvation_interpolates_and_applies_sex_and_stage() {
        let value = Weight::new(725_000);
        assert_eq!(
            value
                .starvation_pm(&WeightRules::default(), Sex::Woman, Stage::Adult)
                .unwrap(),
            BigRational::from_integer(260.into())
        );
        assert_eq!(
            value
                .starvation_pm(&WeightRules::default(), Sex::Man, Stage::Infant)
                .unwrap(),
            BigRational::from_integer(624.into())
        );
        let very_low = Weight::new(-1);
        assert_eq!(
            very_low
                .starvation_pm(&WeightRules::default(), Sex::Woman, Stage::Elder)
                .unwrap(),
            BigRational::from_integer(12_000.into())
        );
    }

    #[test]
    fn r11_floor_stops_losses_without_lifting_and_survives_reload() {
        let rules = crate::food_energy::FoodEnergyRules::default();
        let q = |n: i64| BigRational::from_integer(n.into());
        let floor = minimum_ratio(rules.minimum_bmi, 170_000, 68_000).unwrap();
        assert_eq!(floor, 510_000_000);
        assert_eq!(minimum_grams(rules.minimum_bmi, 170_000), Some(34_680));
        let mut weight = Weight::default();
        for day in 0..150 {
            assert!(weight.energy_day_with_floor(&rules, &q(0), &q(4000), &q(68), floor));
            if day == 100 {
                let mut bytes = Vec::new();
                weight.encode(&mut bytes).unwrap();
                weight = Weight::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(weight.billionths(), floor);
        assert_eq!(
            weight.starvation_pm(&WeightRules::default(), Sex::Woman, Stage::Adult),
            Some(q(6000))
        );
        let raised_floor = minimum_ratio(rules.minimum_bmi, 180_000, 68_000).unwrap();
        assert!(weight.energy_day_with_floor(&rules, &q(0), &q(4000), &q(68), raised_floor));
        assert_eq!(weight.billionths(), floor);
        assert!(weight.energy_day_with_floor(&rules, &q(4001), &q(4000), &q(68), raised_floor));
        assert!(weight.billionths() > floor);
        assert_eq!(minimum_ratio(12, 158_000, 68_000), Some(440_541_177));
        assert_eq!(minimum_grams(12, 175_000), Some(36_750));
    }

    #[test]
    fn energy_balance_carries_exactly_through_save_and_mixing() {
        let rules = crate::food_energy::FoodEnergyRules::default();
        let number = |n: i64| BigRational::from_integer(n.into());
        let mut uninterrupted = Weight::default();
        let mut reloaded = Weight::default();
        for day in 0..84 {
            assert!(uninterrupted.energy_day(&rules, &number(3440), &number(2400), &number(70)));
            assert!(reloaded.energy_day(&rules, &number(3440), &number(2400), &number(70)));
            if day == 41 {
                let mut bytes = Vec::new();
                reloaded.encode(&mut bytes).unwrap();
                reloaded = Weight::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(uninterrupted, reloaded);
        assert_eq!(uninterrupted.billionths(), 1_119_999_964);
        let mut empty = Weight::default();
        assert!(empty.mix(0, &uninterrupted, 10));
        assert_eq!(empty, uninterrupted);
    }

    #[test]
    fn shipped_economy_authors_the_weight_rules() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
        let rules = crate::Rules::load(path).unwrap();
        assert_eq!(rules.weight, WeightRules::default());
    }

    #[test]
    fn newborn_weight_is_a_people_weighted_average_and_roundtrips() {
        let mut cell = Weight::new(800_000);
        assert!(cell.add_person(3, &Weight::new(1_000_000)));
        assert_eq!(cell.value(), 850_000);
        let mut bytes = Vec::new();
        cell.encode(&mut bytes).unwrap();
        assert_eq!(Weight::decode(&mut Reader::new(&bytes)).unwrap(), cell);
        let before = cell.clone();
        assert!(!cell.add_person(u64::MAX, &Weight::default()));
        assert_eq!(cell, before);
        assert!(cell.mix(0, &Weight::new(765_432), 8));
        assert_eq!(cell.value(), 765_432);
        assert!(cell.mix(2, &Weight::new(900_000), 1));
        assert_eq!(cell.value(), 810_288);
        assert_eq!(rounded(-3, 2), Some(-2));
        assert_eq!(rounded(3, 2), Some(2));
    }
}
