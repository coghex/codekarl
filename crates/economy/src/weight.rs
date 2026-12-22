//! Saved population weight and starvation pressure.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader};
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

/// Minimum body weight in whole grams: the authored minimum body mass index at a height in millimetres, rounded up
/// (CK-538 rule 6).
#[must_use]
pub fn minimum_g(minimum_bmi: u16, height_mm: i64) -> Option<i64> {
    if minimum_bmi == 0 || height_mm <= 0 {
        return None;
    }
    let numerator = i128::from(minimum_bmi)
        .checked_mul(i128::from(height_mm))?
        .checked_mul(i128::from(height_mm))?;
    i64::try_from(numerator.checked_add(999)? / 1000).ok()
}

/// Annual starvation rate in per-mille, with stage and sex multipliers, from a weight in whole millionths of the
/// baseline (a pop's share of its normal weight, CK-538 rule 5).
#[must_use]
pub fn starvation_pm(
    rules: &WeightRules,
    sex: Sex,
    stage: Stage,
    share_millionths: i64,
) -> Option<ExactRatio> {
    if !rules.valid() {
        return None;
    }
    // The curve is in per-mille of baseline: millionths against points x 1,000.
    let (numerator, denominator) = curve(&rules.starvation, i128::from(share_millionths), 1000)?;
    let base = ExactRatio::from_signed(numerator, denominator);
    let index = match stage {
        Stage::Infant => 0,
        Stage::Child => 1,
        Stage::Adult => 2,
        Stage::Disabled => 3,
        Stage::Elder => 4,
    };
    let age = ExactRatio::from_signed(i128::from(rules.starvation_stage_pm[index]), 1000);
    let sex_factor = if sex == Sex::Man {
        ExactRatio::from_signed(i128::from(rules.starvation_men_pm), 1000)
    } else {
        ExactRatio::ONE
    };
    Some(base * age * sex_factor)
}

/// Units of a stored strength in one thousandth of a strength point: a point a year is then exactly 1,000 units a day.
pub const STRENGTH_UNITS: i64 = 365;

/// `numerator / denominator` to the nearest whole number, halves away from zero. The denominator is positive.
#[must_use]
pub fn round_div(numerator: i128, denominator: i128) -> Option<i128> {
    rounded(numerator, denominator)
}

/// A pop's one body (CK-538 rule 4): an adult man's weight in whole grams and his strength (held in 365ths of a
/// thousandth of a point, so a drift of a point a year is whole units), the kcal carried that were too few to move a
/// gram (rule 15, which may be below nothing), and the childhood record (CK-459 section 1.1). The women's and every
/// other group's weight, and every height, are worked from these by the authored offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellWeights {
    /// The man's weight in grams.
    pub grams: i64,
    /// The man's strength in 365ths of a thousandth of a point.
    pub strength_units: i64,
    /// The kcal carried, whole, and below nothing after a shortfall.
    pub carry_kcal: i64,
    /// What the pop's children have eaten, which sets the height of the whole pop.
    pub childhood: crate::body::ChildhoodRecord,
}

impl Default for CellWeights {
    /// The man at his normal weight under default genetics (the 30 kg and 100 cm floors) and the default record, whose
    /// offset of +2 cm makes him 1,020 mm and his normal weight 31,212 g; at the floor strength of 1, with nothing carried.
    fn default() -> Self {
        Self {
            grams: 31_212,
            strength_units: 1000 * STRENGTH_UNITS,
            carry_kcal: 0,
            childhood: crate::body::ChildhoodRecord::default(),
        }
    }
}

impl CellWeights {
    /// A pop's body at the start: the man at his normal weight and his inherited strength, nothing carried
    /// (rule 22).
    #[must_use]
    pub fn at_genetics(rules: &crate::Rules, genetics: &crate::PopGenetics) -> Option<Self> {
        let mut body = Self {
            grams: 0,
            strength_units: crate::body::genetic_strength_milli(rules, genetics, false)
                .checked_mul(STRENGTH_UNITS)?,
            carry_kcal: 0,
            childhood: crate::body::ChildhoodRecord::default(),
        };
        body.grams = crate::body::normal_g(rules, genetics, &body, 4)?;
        Some(body)
    }

    /// The man's strength in whole thousandths of a point, rounded down.
    #[must_use]
    pub const fn strength_milli(&self) -> i64 {
        self.strength_units.div_euclid(STRENGTH_UNITS)
    }
}

impl Canonical for CellWeights {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.grams.encode(out)?;
        self.strength_units.encode(out)?;
        self.carry_kcal.encode(out)?;
        self.childhood.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            grams: i64::decode(input)?,
            strength_units: i64::decode(input)?,
            carry_kcal: i64::decode(input)?,
            childhood: crate::body::ChildhoodRecord::decode(input)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pop's body, its floor and its starvation curve, kept in one test to stay under the harness table cap.
    #[test]
    fn the_pops_body_and_floor_hold() {
        let q = |n: i64| ExactRatio::from(n);
        // The least weight at index 12: 34.68 kg at 170 cm and 35.5008 kg at 172 cm, rounded up, in grams.
        assert_eq!(minimum_g(12, 1700), Some(34_680));
        assert_eq!(minimum_g(12, 1720), Some(35_501));
        assert_eq!(minimum_g(0, 1700), None);
        assert_eq!(minimum_g(12, 0), None);
        assert_eq!(minimum_grams(12, 170_000), Some(34_680));
        // Starvation is read from the pop's share of its normal weight, in millionths.
        let rules = WeightRules::default();
        assert_eq!(
            starvation_pm(&rules, Sex::Woman, Stage::Adult, 725_000),
            Some(q(260))
        );
        assert_eq!(
            starvation_pm(&rules, Sex::Man, Stage::Infant, 725_000),
            Some(q(624))
        );
        assert_eq!(
            starvation_pm(&rules, Sex::Woman, Stage::Elder, -1),
            Some(q(12_000))
        );
        assert_eq!(
            starvation_pm(&rules, Sex::Man, Stage::Adult, 1_000_000),
            Some(q(0))
        );
        // The body saves four whole numbers and a record, and loads as saved.
        let mut body = CellWeights::default();
        assert_eq!((body.grams, body.carry_kcal), (31_212, 0));
        body.grams = 61_234;
        body.carry_kcal = -317;
        body.strength_units = 12_345 * STRENGTH_UNITS + 7;
        let mut bytes = Vec::new();
        body.encode(&mut bytes).unwrap();
        assert_eq!(CellWeights::decode(&mut Reader::new(&bytes)).unwrap(), body);
        assert_eq!(body.strength_milli(), 12_345);
        // A new game opens the man at his normal weight and his inherited strength, with nothing carried.
        let rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 1);
        let genetics = &mut place.pops[0].genetics;
        genetics.mean[0] = 170_000;
        genetics.mean[1] = 68_000;
        genetics.mean[2] = 10_000;
        assert_eq!(rules.weight, WeightRules::default());
        let opened = CellWeights::at_genetics(&rules, &place.pops[0].genetics).unwrap();
        assert_eq!(opened.carry_kcal, 0);
        assert_eq!(opened.strength_milli(), 10_000);
        assert_eq!(
            Some(opened.grams),
            crate::body::normal_g(&rules, &place.pops[0].genetics, &opened, 4)
        );
        // Whole numbers round halves away from zero, and refuse a denominator that is not positive.
        assert_eq!((round_div(3, 2), round_div(-3, 2)), (Some(2), Some(-2)));
        assert_eq!(round_div(1, 0), None);
    }
}
