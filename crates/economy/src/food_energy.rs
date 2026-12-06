//! Energy and nutrient arithmetic for the food ledger (CK-458).
//!
//! Values remain rational until the caller commits them with its saved carry.
use ck_sim::Canonical;
use num_bigint::BigInt;
use num_rational::BigRational;
use serde::Deserialize;
use std::collections::BTreeMap;

use crate::population::{Sex, Stage};

/// Bound a nonnegative saved food quantity to millionths of its unit.
pub(crate) fn saved_millionths(value: &BigRational) -> Option<BigRational> {
    let units = u128::try_from((value * BigInt::from(1_000_000)).round().to_integer()).ok()?;
    Some(BigRational::new(units.into(), 1_000_000.into()))
}

pub(crate) fn encode_saved_millionths(
    value: &BigRational,
    out: &mut Vec<u8>,
) -> Result<(), ck_sim::CanonicalError> {
    let scaled = value * BigInt::from(1_000_000);
    let units =
        u128::try_from(scaled.to_integer()).map_err(|_| ck_sim::CanonicalError::BadTag {
            ty: "saved food quantity",
            tag: 0,
        })?;
    if !scaled.is_integer() {
        return Err(ck_sim::CanonicalError::BadTag {
            ty: "saved food quantity",
            tag: 0,
        });
    }
    units.encode(out)
}

pub(crate) fn decode_saved_millionths(
    input: &mut ck_sim::Reader<'_>,
) -> Result<BigRational, ck_sim::CanonicalError> {
    Ok(BigRational::new(
        u128::decode(input)?.into(),
        1_000_000.into(),
    ))
}

/// Authored coefficients for food energy calculations.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct FoodEnergyRules {
    /// Minimum body mass index used to stop weight losses.
    pub minimum_bmi: u16,
    /// Schofield slope in tenths and intercept, child/adult/elder, men then women.
    pub basal: [[[i64; 2]; 2]; 3],
    /// Basal multiplier in per-mille.
    pub basal_pm: u16,
    /// Daily nursing infant need in kcal.
    pub nursing_kcal: u16,
    /// Daily need of a weaned infant.
    pub weaned_kcal: u16,
    /// One infant in this many is nursing.
    pub nursing_fraction_denominator: u16,
    /// Infant and child baselines in kilograms.
    pub infant_baseline_kg: u16,
    /// Child baseline weight in kilograms.
    pub child_baseline_kg: u16,
    /// Child, unemployed adult and elder/disabled activity, in half-METs.
    pub nonjob_activity_half_met: [u16; 3],
    /// Hours at those activities and at a staffed job.
    pub activity_hours: [u16; 4],
    /// Expedition walking MET and hours.
    pub expedition_met: u16,
    /// Daily walking hours on an expedition.
    pub expedition_hours: u16,
    /// Weight thresholds between which milk production rises linearly.
    pub milk_weight_pm: [u16; 2],
    /// Energy per kilogram of weight lost and gained respectively.
    pub weight_kcal_per_kg: [u32; 2],
    /// Daily reference nutrient needs at 2400 kcal: C, A, iron, iodine, D and calcium.
    pub nutrient_reference: [u16; 6],
    /// Adult women's iron need and nursing women's iodine need.
    pub iron_women: u16,
    /// Iodine need of a nursing woman.
    pub iodine_nursing: u16,
    /// Reference daily burn in kcal.
    pub nutrient_reference_kcal: u16,
    /// Store days for C, A, iron, iodine and D/calcium.
    pub nutrient_store_days: [u16; 5],
    /// Latitude boundaries in ten-thousandths of a degree.
    pub sun_latitude_e4: [u32; 3],
    /// Sun contribution in half-needs by latitude band and northern month.
    pub sun_half_needs: [[u8; 12]; 4],
    /// Thresholds for A, C and D vulnerability.
    pub vulnerability_threshold_pm: [u16; 3],
    /// Maximum A, C and D death multipliers by cause, in per-mille.
    pub vulnerabilities: BTreeMap<String, [u16; 3]>,
    /// Scurvy status breakpoints and onset rates, both in per-mille.
    pub scurvy_status_pm: [u16; 3],
    /// Monthly onset at each breakpoint, in per-mille.
    pub scurvy_onset_pm_month: [u16; 3],
    /// Status above which recovery starts, and monthly recovery/death rates.
    pub scurvy_recovery_threshold_pm: u16,
    /// Monthly recovery rate in per-mille.
    pub scurvy_recovery_pm_month: u16,
    /// Monthly death rate in per-mille.
    pub scurvy_death_pm_month: u16,
    /// Work reduction among scurvy cases in per-mille.
    pub scurvy_work_penalty_pm: u16,
    /// Anaemia and iodine effect thresholds, in per-mille.
    pub anaemia_threshold_pm: u16,
    /// Maximum anaemia work penalty and maternal death multiplier.
    pub anaemia_work_pm: u16,
    /// Maximum maternal death multiplier for anaemia.
    pub anaemia_maternal_pm: u16,
    /// Iodine effect threshold.
    pub iodine_threshold_pm: u16,
    /// Maximum stillbirth multiplier from iodine deficiency.
    pub iodine_stillbirth_pm: u16,
    /// Maximum disability probability from iodine deficiency, per-mille.
    pub iodine_disability_pm: u16,
    /// Rickets onset threshold and monthly onset rate in per-mille.
    pub rickets_threshold_pm: u16,
    /// Monthly rickets onset rate in per-mille.
    pub rickets_onset_pm_month: u16,
    /// Pelvis-mark multipliers for maternal death and stillbirth, in per-mille.
    pub pelvis_delivery_pm: [u16; 2],
    /// Necessities weights for food, fuel, clothing and shelter in per-mille.
    pub necessities_weights_pm: [u16; 4],
    /// Rationing, severe rationing, gorging, epidemic, cold, severe cold, thin, ragged and makeshift thresholds.
    pub status_thresholds_pm: [u16; 9],
    /// Minimum target in days of burn.
    pub target_min_days: u16,
    /// Forecast length in days.
    pub forecast_days: u16,
}

impl Default for FoodEnergyRules {
    fn default() -> Self {
        Self {
            minimum_bmi: 12,
            basal: [
                [[175, 651], [122, 746]],
                [[116, 879], [87, 829]],
                [[135, 487], [105, 596]],
            ],
            basal_pm: 1100,
            nursing_kcal: 600,
            weaned_kcal: 1100,
            nursing_fraction_denominator: 3,
            infant_baseline_kg: 12,
            child_baseline_kg: 30,
            nonjob_activity_half_met: [5, 4, 3],
            activity_hours: [6, 6, 4, 12],
            expedition_met: 5,
            expedition_hours: 8,
            milk_weight_pm: [600, 800],
            weight_kcal_per_kg: [7700, 10400],
            nutrient_reference: [40, 600, 10, 150, 10, 800],
            iron_women: 20,
            iodine_nursing: 250,
            nutrient_reference_kcal: 2400,
            nutrient_store_days: [45, 450, 180, 75, 90],
            sun_latitude_e4: [350_000, 450_000, 500_000],
            sun_half_needs: [
                [2; 12],
                [1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1],
                [0, 0, 1, 1, 2, 2, 2, 2, 1, 1, 0, 0],
                [0, 0, 0, 1, 2, 2, 2, 2, 1, 0, 0, 0],
            ],
            vulnerability_threshold_pm: [400, 300, 400],
            vulnerabilities: BTreeMap::from([
                ("measles".into(), [2000, 1000, 1300]),
                ("pneumonia".into(), [1300, 1500, 1300]),
                ("influenza".into(), [1200, 1200, 1300]),
                ("tuberculosis".into(), [1200, 1000, 1500]),
                ("dysentery".into(), [1300, 1000, 1000]),
                ("smallpox".into(), [1200, 1000, 1000]),
                ("work".into(), [1000, 1300, 1000]),
                ("homicide".into(), [1000, 1300, 1000]),
                ("childbirth".into(), [1000, 1300, 1000]),
            ]),
            scurvy_status_pm: [0, 150, 300],
            scurvy_onset_pm_month: [1000, 200, 0],
            scurvy_recovery_threshold_pm: 500,
            scurvy_recovery_pm_month: 250,
            scurvy_death_pm_month: 100,
            scurvy_work_penalty_pm: 500,
            anaemia_threshold_pm: 500,
            anaemia_work_pm: 300,
            anaemia_maternal_pm: 2000,
            iodine_threshold_pm: 500,
            iodine_stillbirth_pm: 1500,
            iodine_disability_pm: 100,
            rickets_threshold_pm: 400,
            rickets_onset_pm_month: 50,
            pelvis_delivery_pm: [3000, 2000],
            necessities_weights_pm: [500, 100, 150, 250],
            status_thresholds_pm: [900, 600, 1100, 20, 100, 500, 850, 500, 250],
            target_min_days: 60,
            forecast_days: 365,
        }
    }
}

impl FoodEnergyRules {
    /// Whether authored divisors and thresholds are usable.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.minimum_bmi > 0
            && self
                .basal
                .iter()
                .flatten()
                .all(|pair| pair[0] >= 0 && pair[1] >= 0)
            && self.basal_pm > 0
            && self.nursing_kcal > 0
            && self.weaned_kcal > 0
            && self.nursing_fraction_denominator > 0
            && self.infant_baseline_kg > 0
            && self.child_baseline_kg > 0
            && self.nonjob_activity_half_met.iter().all(|&v| v >= 2)
            && self.activity_hours.iter().all(|&v| v > 0)
            && self.expedition_met >= 1
            && self.expedition_hours > 0
            && self.milk_weight_pm[0] < self.milk_weight_pm[1]
            && self.weight_kcal_per_kg.iter().all(|&v| v > 0)
            && self.nutrient_reference.iter().all(|&n| n > 0)
            && self.iron_women > 0
            && self.iodine_nursing >= self.nutrient_reference[3]
            && self.nutrient_reference_kcal > 0
            && self.nutrient_store_days.iter().all(|&n| n > 0)
            && self.sun_latitude_e4[0] < self.sun_latitude_e4[1]
            && self.sun_latitude_e4[1] < self.sun_latitude_e4[2]
            && self.sun_latitude_e4[2] <= 900_000
            && self.sun_half_needs.iter().flatten().all(|&n| n <= 2)
            && self
                .vulnerability_threshold_pm
                .iter()
                .all(|&n| n > 0 && n <= 1000)
            && self.vulnerabilities.values().flatten().all(|&n| n >= 1000)
            && self.scurvy_status_pm[0] == 0
            && self.scurvy_status_pm[0] < self.scurvy_status_pm[1]
            && self.scurvy_status_pm[1] < self.scurvy_status_pm[2]
            && self.scurvy_status_pm[2] <= 1000
            && self.scurvy_onset_pm_month.iter().all(|&n| n <= 1000)
            && self.scurvy_recovery_threshold_pm <= 1000
            && self.scurvy_recovery_pm_month <= 1000
            && self.scurvy_death_pm_month <= 1000
            && self.scurvy_work_penalty_pm <= 1000
            && (1..=1000).contains(&self.anaemia_threshold_pm)
            && self.anaemia_work_pm <= 1000
            && self.anaemia_maternal_pm >= 1000
            && (1..=1000).contains(&self.iodine_threshold_pm)
            && self.iodine_stillbirth_pm >= 1000
            && self.iodine_disability_pm <= 1000
            && self.rickets_threshold_pm <= 1000
            && self.rickets_onset_pm_month <= 1000
            && self.pelvis_delivery_pm.iter().all(|&n| n >= 1000)
            && self
                .necessities_weights_pm
                .iter()
                .map(|&n| u32::from(n))
                .sum::<u32>()
                == 1000
            && self.status_thresholds_pm[1] < self.status_thresholds_pm[0]
            && self.status_thresholds_pm[2] > 1000
            && self.status_thresholds_pm[4] < self.status_thresholds_pm[5]
            && self.status_thresholds_pm.iter().all(|&value| value <= 2000)
            && self.target_min_days > 0
            && self.target_min_days <= self.forecast_days
    }
}

/// Food received from production in the current month and eleven preceding months.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoodHistory {
    months: [u64; 12],
    current: u8,
    prior_current: u64,
}

impl FoodHistory {
    /// Seed a year of expected production, distributed exactly over the months.
    #[must_use]
    pub fn seeded(annual_kcal: u64) -> Self {
        let mut months = [annual_kcal / 12; 12];
        for month in months.iter_mut().take((annual_kcal % 12) as usize) {
            *month += 1;
        }
        Self {
            prior_current: months[0],
            months,
            current: 0,
        }
    }

    /// Advance one calendar month, clearing only the expired month.
    pub fn advance_month(&mut self) {
        self.current = (self.current + 1) % 12;
        self.prior_current = self.months[usize::from(self.current)];
        self.months[usize::from(self.current)] = 0;
    }

    /// Add a received production quantity, refusing overflow without mutation.
    pub fn receive(&mut self, kcal: u64) -> bool {
        let slot = &mut self.months[usize::from(self.current)];
        if let Some(total) = slot.checked_add(kcal) {
            *slot = total;
            true
        } else {
            false
        }
    }

    /// The same calendar months of the preceding year, starting with this month.
    #[must_use]
    pub fn forecast_months(&self) -> [u64; 12] {
        std::array::from_fn(|offset| {
            if offset == 0 {
                self.prior_current
            } else {
                self.months[(usize::from(self.current) + offset) % 12]
            }
        })
    }

    /// Total of the trailing twelve monthly buckets, in kcal.
    #[must_use]
    pub fn expected_kcal(&self) -> u128 {
        self.months.iter().map(|&v| u128::from(v)).sum()
    }

    /// Signed trailing-year receipts less payouts, both in whole kcal.
    #[must_use]
    pub fn net_expected_kcal(&self, out: &Self) -> i128 {
        let received: i128 = self.months.iter().map(|&v| i128::from(v)).sum();
        let paid: i128 = out.months.iter().map(|&v| i128::from(v)).sum();
        received - paid
    }
}

impl Default for FoodHistory {
    fn default() -> Self {
        Self::seeded(0)
    }
}

impl Canonical for FoodHistory {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        for month in self.months {
            month.encode(out)?;
        }
        self.current.encode(out)?;
        self.prior_current.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let mut months = [0; 12];
        for month in &mut months {
            *month = u64::decode(input)?;
        }
        let current = u8::decode(input)?;
        if current >= 12 {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "food history month",
                tag: current,
            });
        }
        let prior_current = u64::decode(input)?;
        Ok(Self {
            months,
            current,
            prior_current,
        })
    }
}

/// Five nutrient statuses, each saved as a whole millionth of full status.
/// Values are exposed in per-mille with at most three fractional digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NutrientStatus {
    /// Vitamin C, vitamin A, iron, iodine, vitamin D/calcium, in per-mille.
    pub values: [BigRational; 5],
}

impl Default for NutrientStatus {
    fn default() -> Self {
        Self {
            values: std::array::from_fn(|_| integer(1000)),
        }
    }
}

impl NutrientStatus {
    fn units(&self, index: usize) -> Option<u32> {
        let value = &self.values[index];
        let scaled = value.numer() * 1000;
        if &scaled % value.denom() != BigInt::from(0) {
            return None;
        }
        let units = u32::try_from(scaled / value.denom()).ok()?;
        (units <= 1_000_000).then_some(units)
    }
    fn from_units(value: u32) -> BigRational {
        BigRational::new(value.into(), 1000.into())
    }

    /// Move each store toward its rounded target, without crossing it.
    pub fn day(&mut self, ratios: &[BigRational; 5], store_days: [u32; 5]) -> bool {
        let mut next = self.clone();
        for index in 0..5 {
            if ratios[index] < integer(0) || store_days[index] == 0 {
                return false;
            }
            let Some(current) = self.units(index) else {
                return false;
            };
            let target = if ratios[index] >= integer(1) {
                1_000_000
            } else {
                let scaled = ratios[index].numer() * 1_000_000;
                let Ok(target) = u32::try_from(scaled / ratios[index].denom()) else {
                    return false;
                };
                target
            };
            let gap = i64::from(target) - i64::from(current);
            let days = i64::from(store_days[index]);
            let movement = match gap.cmp(&0) {
                std::cmp::Ordering::Greater => (gap + days - 1) / days,
                std::cmp::Ordering::Less => -((-gap + days - 1) / days),
                std::cmp::Ordering::Equal => 0,
            };
            let Ok(value) = u32::try_from(i64::from(current) + movement) else {
                return false;
            };
            next.values[index] = Self::from_units(value);
        }
        *self = next;
        true
    }

    /// Average a moving group into this cell, with exact halves rounded down.
    pub fn mix(&mut self, existing: u64, incoming: &Self, count: u64) -> bool {
        let Some(total) = existing.checked_add(count).filter(|&n| n > 0) else {
            return false;
        };
        let mut next = self.clone();
        for index in 0..5 {
            let (Some(own), Some(other)) = (self.units(index), incoming.units(index)) else {
                return false;
            };
            let numerator =
                u128::from(own) * u128::from(existing) + u128::from(other) * u128::from(count);
            let divisor = u128::from(total);
            let quotient = numerator / divisor;
            let remainder = numerator % divisor;
            let value = quotient + u128::from(remainder > divisor / 2 && remainder * 2 > divisor);
            let Ok(value) = u32::try_from(value) else {
                return false;
            };
            next.values[index] = Self::from_units(value);
        }
        *self = next;
        true
    }
}

impl Canonical for NutrientStatus {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        for index in 0..5 {
            self.units(index)
                .ok_or(ck_sim::CanonicalError::BadTag {
                    ty: "nutrient status",
                    tag: 0,
                })?
                .encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let mut result = Self::default();
        for index in 0..5 {
            let units = u32::decode(input)?;
            if units > 1_000_000 {
                return Err(ck_sim::CanonicalError::BadTag {
                    ty: "nutrient status",
                    tag: 0,
                });
            }
            result.values[index] = Self::from_units(units);
        }
        Ok(result)
    }
}

fn integer(value: i64) -> BigRational {
    BigRational::from_integer(value.into())
}

fn ratio(numerator: i64, denominator: i64) -> BigRational {
    BigRational::new(numerator.into(), denominator.into())
}

/// Basal plus activity kcal for a non-infant, given weight in kg, MET and hours.
#[must_use]
pub fn daily_burn(
    rules: &FoodEnergyRules,
    stage: Stage,
    sex: Sex,
    kg: &BigRational,
    met: &BigRational,
    hours: u32,
) -> Option<BigRational> {
    if !rules.valid() || kg < &integer(0) || met < &integer(1) {
        return None;
    }
    let age = match stage {
        Stage::Infant => return None,
        Stage::Child => 0,
        Stage::Adult | Stage::Disabled => 1,
        Stage::Elder => 2,
    };
    let sex_index = usize::from(sex == Sex::Woman);
    let [slope, intercept] = rules.basal[age][sex_index];
    Some(
        (ratio(slope, 10) * kg + integer(intercept)) * ratio(i64::from(rules.basal_pm), 1000)
            + (met - integer(1)) * kg * BigInt::from(hours),
    )
}

/// Requested intake from held and expected kcal, before the drawable-food cap.
/// `None` denotes a zero-burn household, for which sustainability is undefined.
#[must_use]
pub fn requested_intake(
    rules: &FoodEnergyRules,
    burn: &BigRational,
    held_and_expected: &BigRational,
) -> Option<BigRational> {
    if !rules.valid() || burn <= &integer(0) || held_and_expected < &integer(0) {
        return None;
    }
    let sustainability = held_and_expected / (burn * BigInt::from(rules.forecast_days));
    let share = if sustainability >= integer(1) {
        (integer(1) + (sustainability - integer(1)) / integer(2)).min(integer(2))
    } else {
        sustainability.max(ratio(1, 2))
    };
    Some(share * burn)
}

/// Milk kcal given per nursing infant at yesterday's mean women's weight.
#[must_use]
pub fn nursing_milk(
    rules: &FoodEnergyRules,
    women_weight_pm: Option<&BigRational>,
) -> Option<BigRational> {
    if !rules.valid() {
        return None;
    }
    let [low, high] = rules.milk_weight_pm.map(i64::from);
    let weight = women_weight_pm
        .cloned()
        .unwrap_or_else(|| integer(low))
        .clamp(integer(low), integer(high));
    Some(integer(i64::from(rules.nursing_kcal)) * (weight - integer(low)) / integer(high - low))
}

/// Weight change in kg for one person, keeping the fractional result exact.
#[must_use]
pub fn weight_change(
    rules: &FoodEnergyRules,
    intake: &BigRational,
    burn: &BigRational,
) -> Option<BigRational> {
    if !rules.valid() {
        return None;
    }
    let difference = intake - burn;
    let divisor = rules.weight_kcal_per_kg[usize::from(difference >= integer(0))];
    Some(difference / integer(i64::from(divisor)))
}

/// Move a nutrient status toward the capped daily intake-to-need ratio.
#[must_use]
pub fn nutrient_step(
    status: &BigRational,
    intake_ratio: &BigRational,
    store_days: u32,
) -> Option<BigRational> {
    if store_days == 0
        || status < &integer(0)
        || status > &integer(1000)
        || intake_ratio < &integer(0)
    {
        return None;
    }
    let target = (intake_ratio * integer(1000)).min(integer(1000));
    Some(status + (target - status) / BigInt::from(store_days))
}

/// Staffed adults at one activity level, in men/women order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaffedActivity {
    /// Places-weighted MET.
    pub met: BigRational,
    /// People in each adult cell who worked this job.
    pub people: [u64; 2],
}

/// Calculate food burn for a cohort in death-plan cell order.
/// `counts` includes build hands and excludes expedition members. `weights` are
/// baseline-relative millionths; `adult_kg_milli` includes the female offset.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "The cell loop accounts for nursing and pooled job activity together."
)]
pub fn cohort_burn(
    rules: &FoodEnergyRules,
    counts: [u64; 10],
    weights: &[BigRational; 10],
    adult_kg_milli: [i64; 2],
    jobs: &[StaffedActivity],
) -> Option<(Vec<FeedingCell>, BigRational)> {
    if !rules.valid()
        || adult_kg_milli.iter().any(|&kg| kg <= 0)
        || weights.iter().any(|w| w < &integer(0))
    {
        return None;
    }
    let woman_adult = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
    let women_weight_pm = (counts[woman_adult] > 0).then(|| &weights[woman_adult] / integer(1000));
    let milk = nursing_milk(rules, women_weight_pm.as_ref())?;
    let mut result = Vec::with_capacity(10);
    let mut nursing_total = integer(0);
    for stage in [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ] {
        for sex in [Sex::Man, Sex::Woman] {
            let index = crate::deaths::DeathPlans::index(sex, stage);
            let people = counts[index];
            if people == 0 && stage != Stage::Adult {
                result.push(FeedingCell {
                    people,
                    food_burn: integer(0),
                    nursing: integer(0),
                });
                continue;
            }
            let nursing = if stage == Stage::Infant {
                BigRational::new(people.into(), rules.nursing_fraction_denominator.into())
            } else {
                integer(0)
            };
            nursing_total += &nursing;
            let food_burn = if stage == Stage::Infant {
                &nursing * (integer(i64::from(rules.nursing_kcal)) - &milk)
                    + BigRational::new(
                        (u128::from(people)
                            * u128::from(rules.nursing_fraction_denominator - 1)
                            * u128::from(rules.weaned_kcal))
                        .into(),
                        rules.nursing_fraction_denominator.into(),
                    )
            } else {
                let baseline = if stage == Stage::Child {
                    integer(i64::from(rules.child_baseline_kg))
                } else {
                    ratio(adult_kg_milli[usize::from(sex == Sex::Woman)], 1000)
                };
                let kg = baseline * &weights[index] / integer(1_000_000);
                let (met, hours) = match stage {
                    Stage::Child => (
                        ratio(i64::from(rules.nonjob_activity_half_met[0]), 2),
                        u32::from(rules.activity_hours[0]),
                    ),
                    Stage::Adult => (
                        ratio(i64::from(rules.nonjob_activity_half_met[1]), 2),
                        u32::from(rules.activity_hours[1]),
                    ),
                    Stage::Disabled | Stage::Elder => (
                        ratio(i64::from(rules.nonjob_activity_half_met[2]), 2),
                        u32::from(rules.activity_hours[2]),
                    ),
                    Stage::Infant => unreachable!(),
                };
                let unstaffed = daily_burn(rules, stage, sex, &kg, &met, hours)?;
                let mut burn = &unstaffed * BigInt::from(people);
                if stage == Stage::Adult {
                    let mut staffed = 0_u64;
                    for job in jobs {
                        let count = job.people[usize::from(sex == Sex::Woman)];
                        staffed = staffed.checked_add(count)?;
                        if job.met < integer(1) || staffed > people {
                            return None;
                        }
                        if count == 0 {
                            continue;
                        }
                        let employed = daily_burn(
                            rules,
                            stage,
                            sex,
                            &kg,
                            &job.met,
                            u32::from(rules.activity_hours[3]),
                        )?;
                        burn += (employed - &unstaffed) * BigInt::from(count);
                    }
                }
                burn
            };
            result.push(FeedingCell {
                people,
                food_burn,
                nursing,
            });
        }
    }
    result[woman_adult].food_burn += &nursing_total * &milk;
    Some((result, milk))
}

/// Average an employment pool's MET across active method places.
#[must_use]
pub fn pooled_activity(
    building: &crate::BuildingType,
    levels: &[u32],
    job: &str,
) -> Option<BigRational> {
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
            .zip(levels)
            .map(|(method, &n)| (method.jobs.as_slice(), u64::from(n)))
            .collect()
    };
    let mut places = 0_u64;
    let mut weighted = BigInt::from(0);
    for (jobs, levels) in entries {
        for row in jobs.iter().filter(|row| row.id == job) {
            let count = u64::from(row.places).checked_mul(levels)?;
            places = places.checked_add(count)?;
            weighted += BigInt::from(count) * row.activity;
        }
    }
    (places > 0).then(|| BigRational::new(weighted, places.into()))
}

/// Derive the household feeding cohort from the saved pop and away records.
/// Build hands remain in the household; expedition members do not.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "The cohort calculation keeps home, away and staffed activity accounting together."
)]
pub fn household_burn(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
) -> Option<(Vec<FeedingCell>, BigRational)> {
    use std::collections::BTreeMap;
    let pop = place.pops.get(pop_index)?;
    let mut counts = [0_u64; 10];
    for stage in [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ] {
        for sex in [Sex::Man, Sex::Woman] {
            counts[crate::deaths::DeathPlans::index(sex, stage)] = pop.cells.cell_count(sex, stage);
        }
    }
    let mut away_jobs = BTreeMap::<(u32, String, usize), u64>::new();
    for group in place
        .trade
        .expeditions
        .iter()
        .flat_map(|trip| &trip.groups)
        .filter(|group| group.pop as usize == pop_index)
    {
        let mut total = 0_u64;
        for row in &group.rows {
            if row.flagged > row.count {
                return None;
            }
            let sex = usize::from(row.sex == Sex::Woman);
            let cell = crate::deaths::DeathPlans::index(row.sex, Stage::Adult);
            counts[cell] = counts[cell].checked_sub(row.count)?;
            total = total.checked_add(row.count)?;
            if let (Some(building), Some(job)) = (row.building, &row.job) {
                let entry = away_jobs.entry((building, job.clone(), sex)).or_default();
                *entry = entry.checked_add(row.count - row.flagged)?;
            }
        }
        if total != group.count {
            return None;
        }
    }
    let mut job_counts = BTreeMap::<(u32, String), [u64; 2]>::new();
    for (building_index, building) in place.buildings.iter().enumerate() {
        let employment = building.employment.get(pop_index)?;
        for (id, sex_counts) in &employment.sex_jobs {
            let key = (u32::try_from(building_index).ok()?, id.clone());
            let mut counts = [sex_counts.men, sex_counts.women];
            for (sex, count) in counts.iter_mut().enumerate() {
                *count = count
                    .checked_sub(away_jobs.remove(&(key.0, key.1.clone(), sex)).unwrap_or(0))?;
            }
            job_counts.insert(key, counts);
        }
    }
    if away_jobs.values().any(|&n| n > 0) {
        return None;
    }
    for hands in place
        .trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .filter(|hands| hands.pop as usize == pop_index)
    {
        for row in &hands.rows {
            if row.flagged > row.count {
                return None;
            }
            if row.flagged > 0
                && let (Some(building), Some(job)) = (row.building, &row.job)
            {
                let entry = job_counts.entry((building, job.clone())).or_default();
                let sex = usize::from(row.sex == Sex::Woman);
                entry[sex] = entry[sex].checked_add(row.flagged)?;
            }
        }
    }
    let mut jobs = Vec::new();
    for ((building, id), people) in job_counts {
        if people == [0, 0] {
            continue;
        }
        let state = place.buildings.get(building as usize)?;
        let definition = rules.buildings.iter().find(|item| item.id == state.kind)?;
        let levels = crate::working_method_levels(state).ok()?;
        let Some(activity) = pooled_activity(definition, &levels, &id) else {
            if definition
                .jobs
                .iter()
                .chain(definition.methods.iter().flat_map(|m| &m.jobs))
                .any(|job| job.id == id)
            {
                continue;
            }
            return None;
        };
        jobs.push(StaffedActivity {
            met: activity,
            people,
        });
    }
    let weight = pop.genetics.mean[1];
    let women = weight.checked_add(rules.genetics.female_offset(1))?;
    let adult_kg_milli = [
        crate::genetics::clamp_attribute(1, weight),
        crate::genetics::clamp_attribute(1, women),
    ];
    let weights = std::array::from_fn(|i| pop.cell_weights.cells[i].exact_value());
    cohort_burn(&rules.food_energy, counts, &weights, adult_kg_milli, &jobs)
}

/// Burn to reserve for a household whose expedition members return.
#[must_use]
pub fn all_home_burn(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop: usize,
) -> Option<BigRational> {
    let mut at_home = place.clone();
    at_home.trade.expeditions.clear();
    let (cells, _) = household_burn(rules, &at_home, pop)?;
    Some(
        cells
            .into_iter()
            .fold(integer(0), |sum, cell| sum + cell.food_burn),
    )
}

/// One feeding cohort cell's aggregate external food burn and nursing infants.
/// Adult women's burn already includes the milk they give.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedingCell {
    /// People in this cell who are fed at home, including build hands.
    pub people: u64,
    /// Aggregate kcal charged to food, including pap but excluding infant milk.
    pub food_burn: BigRational,
    /// Number of nursing infants in this cell (may be fractional).
    pub nursing: BigRational,
}

/// The food and milk received by one cell and its physiological burn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellMeal {
    /// Kcal allocated from the food actually eaten.
    pub food: BigRational,
    /// Kcal transferred from nursing women, credited once to infants.
    pub milk: BigRational,
    /// Food burn plus nursing milk; women already carry the milk in food burn.
    pub burn: BigRational,
}

/// Split the realised meal by external food burn, and credit nursing milk once.
/// Milk is an internal transfer, never part of the food allocation denominator.
#[must_use]
pub fn allocate_meal(
    cells: &[FeedingCell],
    realised: &BigRational,
    milk_per_infant: &BigRational,
) -> Option<Vec<CellMeal>> {
    if realised < &integer(0) || milk_per_infant < &integer(0) {
        return None;
    }
    let mut total = integer(0);
    for cell in cells {
        if cell.food_burn < integer(0)
            || cell.nursing < integer(0)
            || cell.nursing > BigRational::from_integer(cell.people.into())
            || (cell.people == 0 && cell.food_burn != integer(0))
        {
            return None;
        }
        total += &cell.food_burn;
    }
    if total == integer(0) && realised != &integer(0) {
        return None;
    }
    Some(
        cells
            .iter()
            .map(|cell| {
                let food = if total == integer(0) {
                    integer(0)
                } else {
                    realised * &cell.food_burn / &total
                };
                let milk = &cell.nursing * milk_per_infant;
                CellMeal {
                    food,
                    burn: &cell.food_burn + &milk,
                    milk,
                }
            })
            .collect(),
    )
}

/// Apply one household meal to the feeding cells' weights, including milk transfer.
/// No cell or carry changes if any input is inconsistent.
pub fn apply_meal_weight(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    cells: &[FeedingCell],
    realised: &BigRational,
    milk_per_infant: &BigRational,
) -> Option<Vec<CellMeal>> {
    if cells.len() != 10 {
        return None;
    }
    let meals = allocate_meal(cells, realised, milk_per_infant)?;
    let mut next = pop.cell_weights.clone();
    for (index, (cell, meal)) in cells.iter().zip(&meals).enumerate() {
        if cell.people == 0 {
            continue;
        }
        let baseline_milli = match index / 2 {
            0 => i64::from(rules.food_energy.infant_baseline_kg) * 1000,
            1 => i64::from(rules.food_energy.child_baseline_kg) * 1000,
            _ => {
                let offset = if index % 2 == 1 {
                    rules.genetics.female_offset(1)
                } else {
                    0
                };
                crate::genetics::clamp_attribute(1, pop.genetics.mean[1].checked_add(offset)?)
            }
        };
        let people = BigInt::from(cell.people);
        let intake = (&meal.food + &meal.milk) / &people;
        let burn = &meal.burn / people;
        let height_offset = if index % 2 == 1 {
            rules.genetics.female_offset(0)
        } else {
            0
        };
        let height =
            crate::genetics::clamp_attribute(0, pop.genetics.mean[0].checked_add(height_offset)?);
        let adult_offset = if index % 2 == 1 {
            rules.genetics.female_offset(1)
        } else {
            0
        };
        let adult_baseline =
            crate::genetics::clamp_attribute(1, pop.genetics.mean[1].checked_add(adult_offset)?);
        let floor =
            crate::weight::minimum_ratio(rules.food_energy.minimum_bmi, height, adult_baseline)?;
        if !next.cells[index].energy_day_with_floor(
            &rules.food_energy,
            &intake,
            &burn,
            &ratio(baseline_milli, 1000),
            floor,
        ) {
            return None;
        }
    }
    pop.cell_weights = next;
    Some(meals)
}

/// Per-person physical intake and burn for a fed cell at this noon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellEnergy {
    /// Food and milk consumed per person.
    pub intake: BigRational,
    /// Physiological burn per person.
    pub burn: BigRational,
}

/// Exact result of one household noon meal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoonMeal {
    /// Whole kilocalories eaten from each good, including its open pantry.
    pub eaten_by_good: Vec<u128>,
    /// External food burn in kcal.
    pub burn: BigRational,
    /// Sustainability is absent when nobody at home needs food.
    pub sustainability: Option<BigRational>,
    /// Kcal requested and actually eaten.
    pub requested: BigRational,
    /// Realised food intake, excluding milk.
    pub realised: BigRational,
    /// Sea salt actually used, in thousandths of a pound.
    pub salt_used_milli: u64,
    /// Per-person cell energy, absent for cells without feeding people.
    pub cells: Vec<Option<CellEnergy>>,
}

/// Draw up to 1/40 pound per person from the household's held salt.
/// The returned amount is in thousandths of a pound.
fn use_household_salt(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    people: u64,
    ledger: &mut crate::DailyConsumptionLedger,
) -> Option<u64> {
    let Some(index) = rules.goods.iter().position(|good| good.id == "sea_salt") else {
        return Some(0);
    };
    let stock = pop.stock.get_mut(index)?;
    let need = people.checked_mul(25)?;
    let pantry = &mut pop.consumption.salt_pantry_milli;
    let shortage = need.saturating_sub(*pantry);
    let opened = shortage.div_ceil(1000).min(*stock);
    *stock -= opened;
    *pantry = pantry.checked_add(opened.checked_mul(1000)?)?;
    let used = need.min(*pantry);
    *pantry -= used;
    let recorded = ledger.opened.get_mut(index)?;
    *recorded = recorded.checked_add(opened)?;
    Some(used)
}

/// Feed one household atomically after ownership has been resolved.
/// Inbound kcal is food cargo still in transit, never an edible holding.
#[expect(
    clippy::too_many_arguments,
    reason = "The atomic meal updates the same pop, allowances and ledger together."
)]
pub fn feed_noon(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    inbound: &BigRational,
    latitude_e4: i32,
    month: u8,
    ledger: &mut crate::DailyConsumptionLedger,
) -> Option<NoonMeal> {
    let prices = place.prices_milli.clone();
    feed_noon_at_prices(
        rules,
        place,
        pop,
        owners,
        allowances,
        inbound,
        latitude_e4,
        month,
        ledger,
        &prices,
        None,
        &crate::contracts::PlaceEstateLocks::default(),
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The meal shares the opening prices, holdings and ledger atomically."
)]
pub(crate) fn feed_noon_at_prices(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    inbound: &BigRational,
    latitude_e4: i32,
    month: u8,
    ledger: &mut crate::DailyConsumptionLedger,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Option<NoonMeal> {
    if inbound < &integer(0) {
        return None;
    }
    let mut next = place.clone();
    let mut next_allowances = allowances.to_vec();
    let mut next_ledger = ledger.clone();
    let (cells, milk) = household_burn(rules, &next, pop)?;
    let burn = cells
        .iter()
        .fold(integer(0), |sum, cell| sum + &cell.food_burn);
    if burn == integer(0) {
        let consumption = &mut next.pops.get_mut(pop)?.consumption;
        consumption.last_food_burn = integer(0);
        consumption.last_food_eaten = integer(0);
        consumption.sustainability = None;
        consumption.food_part_pm = 1000;
        *place = next;
        return Some(NoonMeal {
            eaten_by_good: vec![0; rules.goods.len()],
            burn,
            sustainability: None,
            requested: integer(0),
            realised: integer(0),
            salt_used_milli: 0,
            cells: vec![None; 10],
        });
    }
    let supply = if locks.is_empty() {
        None
    } else {
        Some(locks.supply_view(&next)?)
    };
    let held = held_kcal_at_prices(rules, supply.as_ref().unwrap_or(&next), pop, owners, prices)?;
    let consumption = &next.pops[pop].consumption;
    let expected = BigRational::from_integer(
        consumption
            .food_history
            .net_expected_kcal(&consumption.food_out_history)
            .into(),
    ) + inbound;
    let available = (held + expected).max(integer(0));
    let sustainability = &available / (&burn * BigInt::from(rules.food_energy.forecast_days));
    let requested = requested_intake(&rules.food_energy, &burn, &available)?;
    let target = u128::try_from(
        (&burn * BigInt::from(rules.food_energy.target_min_days))
            .ceil()
            .to_integer(),
    )
    .ok()?;
    draw_kcal_in_place(
        rules,
        &mut next,
        pop,
        owners,
        &mut next_allowances,
        target,
        prices,
        locks,
    )?;
    let floor = u128::try_from((&burn / integer(2)).ceil().to_integer()).ok()?;
    let supply = if locks.is_empty() {
        None
    } else {
        Some(locks.supply_view(&next)?)
    };
    if drawable_kcal(rules, &supply.as_ref().unwrap_or(&next).pops[pop])? < floor {
        crate::butcher_emergency_with_locks(rules, &mut next, pop, floor, &mut next_ledger, locks)
            .ok()?;
    }
    let before = next.pops[pop].stock.clone();
    let diet = meal_diet(
        rules,
        supply.as_ref().unwrap_or(&next),
        pop,
        prices,
        culture,
    )?;
    let eaten = if locks.is_empty() {
        eat_kcal_with_diet(rules, &mut next.pops[pop], &requested, Some(&diet))?
    } else {
        let mut available = next.pops[pop].clone();
        let mut reserved = Vec::with_capacity(available.stock.len());
        for (good, stock) in available.stock.iter_mut().enumerate() {
            let free = locks.personal_available(pop, good, *stock)?;
            reserved.push(*stock - free);
            *stock = free;
        }
        let eaten = eat_kcal_with_diet(rules, &mut available, &requested, Some(&diet))?;
        for (stock, held) in available.stock.iter_mut().zip(reserved) {
            *stock = stock.checked_add(held)?;
        }
        next.pops[pop] = available;
        eaten
    };
    let after = next.pops[pop].stock.clone();
    for (index, (&old, &new)) in before.iter().zip(&after).enumerate() {
        let opened = old.checked_sub(new)?;
        let entry = next_ledger.opened.get_mut(index)?;
        *entry = entry.checked_add(opened)?;
        let good = &rules.goods[index];
        for (tier, value) in [(1, good.niceties_centi), (2, good.luxuries_centi)] {
            let added = opened.checked_mul(u64::from(value))?;
            let balance = if tier == 1 {
                &mut next.pops[pop].consumption.food_niceties_centi
            } else {
                &mut next.pops[pop].consumption.luxuries_centi
            };
            *balance = balance.checked_add(added)?;
            next_ledger.opened_benefits_centi[tier] =
                next_ledger.opened_benefits_centi[tier].checked_add(u128::from(added))?;
        }
    }
    let realised = BigRational::from_integer(
        eaten
            .iter()
            .try_fold(0_u128, |sum, &amount| sum.checked_add(amount))?
            .into(),
    );
    next_ledger.kcal_eaten = next_ledger
        .kcal_eaten
        .checked_add(u128::try_from(realised.to_integer()).ok()?)?;
    let nutrient_items = rules
        .goods
        .iter()
        .zip(&eaten)
        .map(|(good, &amount)| (good, BigRational::from_integer(amount.into())))
        .collect::<Vec<_>>();
    let mut nutrients = meal_nutrients(&nutrient_items)?;
    let people = cells
        .iter()
        .try_fold(0_u64, |sum, cell| sum.checked_add(cell.people))?;
    let salt = use_household_salt(rules, &mut next.pops[pop], people, &mut next_ledger)?;
    if salt > 0 {
        let iodine = rules
            .goods
            .iter()
            .find(|good| good.id == "sea_salt")?
            .iodine_ug;
        nutrients.amounts[3] +=
            BigRational::new(BigInt::from(salt) * BigInt::from(iodine), 1000.into());
    }
    let meals = apply_meal_weight(rules, &mut next.pops[pop], &cells, &realised, &milk)?;
    apply_meal_nutrients(
        &rules.food_energy,
        &mut next.pops[pop],
        &cells,
        &meals,
        &nutrients,
        latitude_e4,
        month,
    )?;
    let cell_energy = cells
        .iter()
        .zip(&meals)
        .map(|(cell, meal)| {
            if cell.people == 0 {
                None
            } else {
                let people = BigInt::from(cell.people);
                Some(CellEnergy {
                    intake: (&meal.food + &meal.milk) / &people,
                    burn: &meal.burn / people,
                })
            }
        })
        .collect();
    let food_pm = (&realised * integer(1000) / &burn).min(integer(1000));
    let consumption = &mut next.pops[pop].consumption;
    consumption.food_part_pm = u16::try_from(food_pm.to_integer()).ok()?;
    consumption.last_food_burn = saved_millionths(&burn)?;
    consumption.last_food_eaten = saved_millionths(&realised)?;
    consumption.sustainability = Some(saved_millionths(&sustainability)?);
    *place = next;
    allowances.clone_from_slice(&next_allowances);
    *ledger = next_ledger;
    Some(NoonMeal {
        eaten_by_good: eaten,
        burn,
        sustainability: Some(sustainability),
        requested,
        realised,
        salt_used_milli: salt,
        cells: cell_energy,
    })
}

/// Nutrients in a realised meal; units follow the authored goods fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MealNutrients {
    /// Protein in grams.
    pub protein_g: BigRational,
    /// Vitamin C mg, A µg, iron mg, iodine µg, vitamin D µg, calcium mg.
    pub amounts: [BigRational; 6],
}

/// Sum nutrients from each food's eaten kcal, including partially opened units.
#[must_use]
pub fn meal_nutrients(items: &[(&crate::Good, BigRational)]) -> Option<MealNutrients> {
    let mut result = MealNutrients::default();
    for (good, eaten) in items {
        if eaten < &integer(0) || (good.kcal == 0 && eaten != &integer(0)) {
            return None;
        }
        if *eaten == integer(0) {
            continue;
        }
        let units = eaten / BigInt::from(good.kcal);
        result.protein_g += &units * BigInt::from(good.protein_g);
        let values = [
            good.vitamin_c_mg,
            good.vitamin_a_ug,
            good.iron_mg,
            good.iodine_ug,
            good.vitamin_d_ug,
            good.calcium_mg,
        ];
        for (total, amount) in result.amounts.iter_mut().zip(values) {
            *total += &units * BigInt::from(amount);
        }
    }
    Some(result)
}

/// Six nutrient needs for a cell's aggregate physiological burn.
/// Nursing-women share is between zero and one for an adult-women cell.
#[must_use]
pub fn nutrient_needs(
    rules: &FoodEnergyRules,
    burn: &BigRational,
    stage: Stage,
    sex: Sex,
    nursing_women_share: &BigRational,
) -> Option<[BigRational; 6]> {
    if !rules.valid()
        || burn < &integer(0)
        || nursing_women_share < &integer(0)
        || nursing_women_share > &integer(1)
    {
        return None;
    }
    let scale = burn / integer(i64::from(rules.nutrient_reference_kcal));
    let mut result =
        std::array::from_fn(|i| &scale * integer(i64::from(rules.nutrient_reference[i])));
    if stage == Stage::Adult && sex == Sex::Woman {
        result[2] = &scale * integer(i64::from(rules.iron_women));
        result[3] += &scale
            * nursing_women_share
            * integer(i64::from(
                rules.iodine_nursing - rules.nutrient_reference[3],
            ));
    } else if nursing_women_share != &integer(0) {
        return None;
    }
    Some(result)
}

/// Update the feeding cohort's nutrient stores from the realised food and milk.
/// Dietary nutrients are allocated in proportion to each external nutrient need.
pub fn apply_meal_nutrients(
    rules: &FoodEnergyRules,
    pop: &mut crate::PopState,
    cells: &[FeedingCell],
    meals: &[CellMeal],
    nutrients: &MealNutrients,
    latitude_e4: i32,
    month: u8,
) -> Option<()> {
    if !rules.valid() || cells.len() != 10 || meals.len() != 10 {
        return None;
    }
    let women = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
    let nursing = cells.iter().fold(integer(0), |sum, c| sum + &c.nursing);
    let mother_share = if cells[women].people == 0 {
        integer(0)
    } else {
        (nursing / BigInt::from(cells[women].people)).min(integer(1))
    };
    let mut needs = Vec::with_capacity(10);
    let mut external_share = Vec::with_capacity(10);
    let mut total_external: [BigRational; 6] = std::array::from_fn(|_| integer(0));
    for index in 0..10 {
        let stage = [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ][index / 2];
        let sex = if index % 2 == 0 { Sex::Man } else { Sex::Woman };
        let mother = if index == women {
            &mother_share
        } else {
            &integer(0)
        };
        let need = nutrient_needs(rules, &meals[index].burn, stage, sex, mother)?;
        let share = if meals[index].burn == integer(0) {
            integer(0)
        } else {
            &cells[index].food_burn / &meals[index].burn
        };
        if share < integer(0) || share > integer(1) {
            return None;
        }
        let outside: [BigRational; 6] = std::array::from_fn(|i| &need[i] * &share);
        for i in 0..6 {
            total_external[i] += &outside[i];
        }
        needs.push(need);
        external_share.push(share);
    }
    let food_ratio: [BigRational; 6] = std::array::from_fn(|i| {
        if total_external[i] == integer(0) {
            integer(0)
        } else {
            &nutrients.amounts[i] / &total_external[i]
        }
    });
    if nutrients.amounts.iter().any(|n| n < &integer(0)) || nutrients.protein_g < integer(0) {
        return None;
    }
    let sun = sun_fraction(rules, latitude_e4, month)?;
    let old = pop.consumption.nutrients.clone();
    let mut next = old.clone();
    for index in 0..10 {
        if cells[index].people == 0 || meals[index].burn == integer(0) {
            continue;
        }
        let mut ratios: [BigRational; 6] = std::array::from_fn(|_| integer(0));
        for nutrient in 0..6 {
            if needs[index][nutrient] == integer(0) {
                continue;
            }
            // outside = need × share above, so this quotient is exactly share.
            let outside_share = &external_share[index];
            ratios[nutrient] = if *outside_share == integer(1) {
                food_ratio[nutrient].clone()
            } else {
                let status_index = nutrient.min(4);
                let milk_status = &old[women].values[status_index] / integer(1000);
                &food_ratio[nutrient] * outside_share + milk_status * (integer(1) - outside_share)
            };
        }
        let d_calcium = (&ratios[4] + &sun).max(ratios[5].clone());
        let values = [
            ratios[0].clone(),
            ratios[1].clone(),
            ratios[2].clone(),
            ratios[3].clone(),
            d_calcium,
        ];
        if !next[index].day(&values, rules.nutrient_store_days.map(u32::from)) {
            return None;
        }
    }
    let total_food = meals.iter().fold(integer(0), |sum, meal| sum + &meal.food);
    let protein = if total_food == integer(0) {
        0
    } else {
        let value = (&nutrients.protein_g * integer(4000) / total_food).min(integer(1000));
        u16::try_from(value.to_integer()).ok()?
    };
    pop.consumption.nutrients = next;
    pop.consumption.protein_pm = protein;
    Some(())
}

/// Fraction of vitamin D need supplied by sun at a latitude and calendar month.
/// Latitude is in ten-thousandths of a degree; months are one-based.
#[must_use]
pub fn sun_fraction(rules: &FoodEnergyRules, latitude_e4: i32, month: u8) -> Option<BigRational> {
    if !rules.valid() || !(-900_000..=900_000).contains(&latitude_e4) || !(1..=12).contains(&month)
    {
        return None;
    }
    let month = if latitude_e4 < 0 {
        (month + 5) % 12 + 1
    } else {
        month
    };
    let latitude = latitude_e4.unsigned_abs();
    let [a, b, c] = rules.sun_latitude_e4;
    let band = if latitude < a {
        0
    } else if latitude < b {
        1
    } else if latitude <= c {
        2
    } else {
        3
    };
    Some(ratio(
        i64::from(rules.sun_half_needs[band][usize::from(month - 1)]),
        2,
    ))
}

/// Weighted fulfilment of the four necessities, in per-mille.
#[must_use]
pub fn necessities(rules: &FoodEnergyRules, parts: [u16; 4]) -> Option<BigRational> {
    if !rules.valid() || parts.iter().any(|&p| p > 1000) {
        return None;
    }
    let sum = parts
        .iter()
        .zip(rules.necessities_weights_pm)
        .map(|(&part, weight)| u64::from(part) * u64::from(weight))
        .sum::<u64>();
    Some(BigRational::new(sum.into(), 1000.into()))
}

/// Niceties food half from eating above burn: full at 1.5 times burn.
#[must_use]
pub fn surplus_niceties(intake_ratio: &BigRational) -> Option<BigRational> {
    if intake_ratio < &integer(0) {
        return None;
    }
    Some(((intake_ratio - integer(1)) * integer(2)).clamp(integer(0), integer(1)))
}

/// Monthly scurvy onset rate as a fraction, interpolated through the r6 points.
#[must_use]
pub fn scurvy_onset(rules: &FoodEnergyRules, status_pm: &BigRational) -> Option<BigRational> {
    if !rules.valid() || status_pm < &integer(0) || status_pm > &integer(1000) {
        return None;
    }
    for index in 0..2 {
        let low = i64::from(rules.scurvy_status_pm[index]);
        let high = i64::from(rules.scurvy_status_pm[index + 1]);
        if status_pm <= &integer(high) {
            let a = i64::from(rules.scurvy_onset_pm_month[index]);
            let b = i64::from(rules.scurvy_onset_pm_month[index + 1]);
            return Some(
                (integer(a) + (status_pm - integer(low)) * ratio(b - a, high - low))
                    / integer(1000),
            );
        }
    }
    Some(integer(i64::from(rules.scurvy_onset_pm_month[2])) / integer(1000))
}

/// Linear shortage severity, zero at the threshold and one at zero status.
#[must_use]
pub fn shortage(status_pm: &BigRational, threshold_pm: u16) -> Option<BigRational> {
    if threshold_pm == 0 || status_pm < &integer(0) || status_pm > &integer(1000) {
        return None;
    }
    Some(
        ((integer(i64::from(threshold_pm)) - status_pm) / integer(i64::from(threshold_pm)))
            .max(integer(0)),
    )
}

/// Multiplicative death vulnerability from low A, C and D status.
#[must_use]
pub fn vulnerability(
    rules: &FoodEnergyRules,
    cause: &str,
    status: &NutrientStatus,
) -> Option<BigRational> {
    if !rules.valid() {
        return None;
    }
    let Some(maximum) = rules.vulnerabilities.get(cause) else {
        return Some(integer(1));
    };
    let mut result = integer(1);
    for (position, index) in [1, 0, 4].into_iter().enumerate() {
        let short = shortage(
            &status.values[index],
            rules.vulnerability_threshold_pm[position],
        )?;
        result *= integer(1) + short * ratio(i64::from(maximum[position] - 1000), 1000);
    }
    Some(result)
}

/// Selected mother's mortality multiplier, stillbirth multiplier and independent iodine disability probability.
#[must_use]
pub fn delivery_effects(
    rules: &FoodEnergyRules,
    status: &NutrientStatus,
    marked: bool,
) -> Option<(BigRational, BigRational, BigRational)> {
    let iron = shortage(&status.values[2], rules.anaemia_threshold_pm)?;
    let iodine = shortage(&status.values[3], rules.iodine_threshold_pm)?;
    let mut maternal = vulnerability(rules, "childbirth", status)?
        * (integer(1)
            + iron
                * ratio(
                    i64::from(rules.anaemia_maternal_pm.checked_sub(1000)?),
                    1000,
                ));
    let mut stillbirth = integer(1)
        + &iodine
            * ratio(
                i64::from(rules.iodine_stillbirth_pm.checked_sub(1000)?),
                1000,
            );
    if marked {
        maternal *= ratio(i64::from(rules.pelvis_delivery_pm[0]), 1000);
        stillbirth *= ratio(i64::from(rules.pelvis_delivery_pm[1]), 1000);
    }
    Some((
        maternal,
        stillbirth,
        iodine * ratio(i64::from(rules.iodine_disability_pm), 1000),
    ))
}

/// Vitamin D and calcium satisfy one shared need; sunlight adds only to D.
#[must_use]
pub fn d_calcium_ratio(
    diet_d: &BigRational,
    sun: &BigRational,
    calcium: &BigRational,
) -> Option<BigRational> {
    if diet_d < &integer(0) || sun < &integer(0) || calcium < &integer(0) {
        return None;
    }
    Some((diet_d + sun).max(calcium.clone()))
}

/// Draw up to the kcal target into a pop in account, owner-stock, then
/// communal-allowance order. The complete transaction is atomic.
pub fn draw_kcal(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    target: u128,
) -> Option<()> {
    let mut next = place.clone();
    let mut remaining_allowances = allowances.to_vec();
    let prices = next.prices_milli.clone();
    draw_kcal_in_place(
        rules,
        &mut next,
        pop,
        owners,
        &mut remaining_allowances,
        target,
        &prices,
        &crate::contracts::PlaceEstateLocks::default(),
    )?;
    *place = next;
    allowances.clone_from_slice(&remaining_allowances);
    Some(())
}

// Caller owns a private snapshot and discards it on failure.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The atomic food draw shares owner, allowance, price and estate snapshots."
)]
fn draw_kcal_in_place(
    rules: &crate::Rules,
    next: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    remaining_allowances: &mut [Vec<u64>],
    target: u128,
    prices: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
) -> Option<()> {
    if owners.len() != next.buildings.len()
        || remaining_allowances.len() != next.pops.len()
        || pop >= next.pops.len()
    {
        return None;
    }
    let local = &next.pops[pop];
    if local.stock.len() != rules.goods.len()
        || (!local.consumption.pantry_kcal.is_empty()
            && local.consumption.pantry_kcal.len() != rules.goods.len())
    {
        return None;
    }
    let mut held = rules
        .goods
        .iter()
        .enumerate()
        .try_fold(0_u128, |sum, (i, good)| {
            sum.checked_add(
                u128::from(locks.personal_available(pop, i, local.stock[i])?)
                    * u128::from(good.kcal),
            )?
            .checked_add(u128::from(
                local.consumption.pantry_kcal.get(i).copied().unwrap_or(0),
            ))
        })?;
    if held >= target {
        return Some(());
    }
    let supply = if locks.is_empty() {
        None
    } else {
        Some(locks.supply_view(next)?)
    };
    let (_, protected) =
        crate::building_supply_protection(rules, supply.as_ref().unwrap_or(next), prices).ok()?;
    let storehouse = next
        .buildings
        .iter()
        .position(|b| b.storehouse_accounts.is_some());
    let mut draw = |place: &mut crate::PlaceState, good: usize, available: u64| -> Option<u64> {
        let kcal = u128::from(rules.goods[good].kcal);
        if kcal == 0 || held >= target {
            return Some(0);
        }
        let units = u64::try_from((target - held).div_ceil(kcal))
            .unwrap_or(u64::MAX)
            .min(available);
        let left = crate::receive_pop(rules, &mut place.pops[pop], good, units).ok()?;
        let moved = units.checked_sub(left)?;
        held = held.checked_add(u128::from(moved) * kcal)?;
        Some(moved)
    };
    if let Some(index) = storehouse {
        for good in 0..rules.goods.len() {
            let physical = *next.buildings[index]
                .storehouse_accounts
                .as_ref()?
                .pops
                .get(pop)?
                .get(good)?;
            let available = locks.account_available(index, pop, good, physical)?;
            let moved = draw(next, good, available)?;
            crate::debit_storehouse(&mut next.buildings[index], Some(pop), good, moved).ok()?;
        }
    }
    for index in crate::needs_draw_order(&next.buildings) {
        if next.buildings[index].storehouse_accounts.is_some() || *owners.get(index)?.get(pop)? == 0
        {
            continue;
        }
        for good in 0..rules.goods.len() {
            let physical = *next.buildings[index].stock.get(good)?;
            let available = locks
                .building_available(
                    index,
                    crate::contracts::Resource::Good(u32::try_from(good).ok()?),
                    physical,
                )?
                .saturating_sub(*protected.get(index)?.get(good)?);
            let moved = draw(next, good, available)?;
            next.buildings[index].stock[good] = physical.checked_sub(moved)?;
        }
    }
    if let Some(index) = storehouse
        && *owners.get(index)?.get(pop)? > 0
    {
        for good in 0..rules.goods.len() {
            let physical = *next.buildings[index]
                .storehouse_accounts
                .as_ref()?
                .communal
                .get(good)?;
            let available = locks
                .building_available(
                    index,
                    crate::contracts::Resource::Good(u32::try_from(good).ok()?),
                    physical,
                )?
                .saturating_sub(*protected.get(index)?.get(good)?)
                .min(*remaining_allowances.get(pop)?.get(good)?);
            let moved = draw(next, good, available)?;
            crate::debit_storehouse(&mut next.buildings[index], None, good, moved).ok()?;
            remaining_allowances[pop][good] = remaining_allowances[pop][good].checked_sub(moved)?;
        }
    }
    Some(())
}

/// Whole kcal currently drawable from the pop's own store and pantry.
#[must_use]
pub fn drawable_kcal(rules: &crate::Rules, pop: &crate::PopState) -> Option<u128> {
    if pop.stock.len() != rules.goods.len()
        || (!pop.consumption.pantry_kcal.is_empty()
            && pop.consumption.pantry_kcal.len() != rules.goods.len())
    {
        return None;
    }
    rules
        .goods
        .iter()
        .enumerate()
        .try_fold(0_u128, |sum, (i, good)| {
            let pantry = pop.consumption.pantry_kcal.get(i).copied().unwrap_or(0);
            if good.kcal == 0 && pantry != 0 {
                return None;
            }
            sum.checked_add(u128::from(pop.stock[i]).checked_mul(u128::from(good.kcal))?)?
                .checked_add(u128::from(pantry))
        })
}

/// Draw the realised meal from the pop's own stock and opened pantries.
/// Returns per-good kcal eaten. It changes nothing on invalid inputs or overflow.
pub fn eat_kcal(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    requested: &BigRational,
) -> Option<Vec<u128>> {
    let mut next = pop.clone();
    let eaten = eat_kcal_in_place(rules, &mut next, requested)?;
    *pop = next;
    Some(eaten)
}

struct MealDiet {
    prepared: crate::diet_classes::PreparedDiet,
    knowledge: Vec<crate::diet_classes::Knowledge>,
    trial_pm: u16,
    wealth_pm: u16,
}

fn meal_diet(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
) -> Option<MealDiet> {
    let pop = place.pops.get(pop_index)?;
    let profile = rules.diet_profiles.get(&pop.kind)?;
    if culture.is_some_and(|items| items.len() != rules.goods.len()) {
        return None;
    }
    let knowledge = (0..rules.goods.len())
        .map(|index| {
            let item = culture.and_then(|items| items.get(index));
            crate::diet_classes::Knowledge {
                known: item.is_none_or(|good| good.known),
                factor_pm: item.map_or(1000, |good| good.factor_pm),
                present: u32::try_from(index)
                    .ok()
                    .and_then(|key| place.market.0.get(&key))
                    .is_some_and(|entry| entry.present_today),
            }
        })
        .collect::<Vec<_>>();
    let wealth_pm = 500_u16.checked_add(pop.consumption.luxuries_pm / 2)?;
    let trial_pm = rules.goods_foundation.trial_pm;
    let (target, _) = crate::food_target_components(rules, place, pop_index).ok()?;
    let prepared = crate::diet_classes::prepare_diet(
        rules, profile, &knowledge, prices, &target, trial_pm, wealth_pm,
    )?;
    Some(MealDiet {
        prepared,
        knowledge,
        trial_pm,
        wealth_pm,
    })
}

// Caller owns a private snapshot and discards it on failure.
fn eat_kcal_in_place(
    rules: &crate::Rules,
    next: &mut crate::PopState,
    requested: &BigRational,
) -> Option<Vec<u128>> {
    eat_kcal_with_diet(rules, next, requested, None)
}

fn eat_kcal_with_diet(
    rules: &crate::Rules,
    next: &mut crate::PopState,
    requested: &BigRational,
    diet: Option<&MealDiet>,
) -> Option<Vec<u128>> {
    if requested < &integer(0) || next.stock.len() != rules.goods.len() {
        return None;
    }
    if next.consumption.pantry_kcal.is_empty() {
        next.consumption.pantry_kcal = vec![0; rules.goods.len()];
    }
    if next.consumption.pantry_kcal.len() != rules.goods.len()
        || next.consumption.meal_carry >= 1_000_000
    {
        return None;
    }
    let mut held = Vec::with_capacity(rules.goods.len());
    for (i, good) in rules.goods.iter().enumerate() {
        let pantry = next.consumption.pantry_kcal[i];
        if good.kcal == 0 && pantry != 0 {
            return None;
        }
        held.push(
            u128::from(next.stock[i])
                .checked_mul(u128::from(good.kcal))?
                .checked_add(u128::from(pantry))?,
        );
    }
    let available = held.iter().try_fold(0_u128, |sum, &n| sum.checked_add(n))?;
    let requested_with_carry = requested + ratio(i64::from(next.consumption.meal_carry), 1_000_000);
    let whole = u128::try_from(requested_with_carry.to_integer()).ok()?;
    next.consumption.meal_carry = u32::try_from(
        ((requested_with_carry - BigRational::from_integer(whole.into())) * integer(1_000_000))
            .to_integer(),
    )
    .ok()?;
    let intake = whole.min(available);
    let eaten = if let Some(diet) = diet {
        let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
        let units = next
            .stock
            .iter()
            .map(|&amount| u128::from(amount))
            .collect::<Vec<_>>();
        let pantry = next
            .consumption
            .pantry_kcal
            .iter()
            .map(|&value| BigRational::from_integer(value.into()))
            .collect::<Vec<_>>();
        let limits = vec![u128::MAX; rules.goods.len()];
        let assignment = crate::diet_classes::assign_held_with_other(
            &kcal,
            &units,
            &pantry,
            &limits,
            &diet.prepared.entries,
        )?;
        let rows =
            crate::diet_classes::meal_rows(&assignment, &kcal, &next.consumption.pantry_kcal)?;
        let mut unassigned = held.clone();
        for row in &rows {
            for (remaining, amount) in unassigned.iter_mut().zip(row) {
                *remaining = remaining.checked_sub(*amount)?;
            }
        }
        let targets = crate::diet_classes::group_targets(
            &BigRational::from_integer(intake.into()),
            &diet.prepared.weights,
            &diet.knowledge,
            diet.trial_pm,
            diet.wealth_pm,
        )?;
        let members = diet
            .prepared
            .entries
            .iter()
            .map(|entry| entry.members.clone())
            .collect::<Vec<_>>();
        crate::diet_classes::meal_distribution(
            intake,
            &targets.entries,
            &rows,
            &members,
            &unassigned,
        )?
    } else {
        crate::apportion_food(intake, &held).ok()?
    };
    for (i, (&amount, good)) in eaten.iter().zip(&rules.goods).enumerate() {
        if amount == 0 {
            continue;
        }
        let pantry = u128::from(next.consumption.pantry_kcal[i]);
        let missing = amount.saturating_sub(pantry);
        let units = missing.div_ceil(u128::from(good.kcal));
        let units = u64::try_from(units).ok()?;
        next.stock[i] = next.stock[i].checked_sub(units)?;
        let remaining = pantry
            .checked_add(u128::from(units).checked_mul(u128::from(good.kcal))?)?
            .checked_sub(amount)?;
        next.consumption.pantry_kcal[i] = u64::try_from(remaining).ok()?;
    }
    Some(eaten)
}

/// Food in a pop's returning trade cargo, excluding supplies and outbound wants.
#[must_use]
pub fn inbound_kcal(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop: usize,
) -> Option<BigRational> {
    let mut total = BigInt::from(0);
    for trip in &place.trade.expeditions {
        if trip.trader as usize != pop || (!trip.traded && trip.phase != crate::Phase::Homeward) {
            continue;
        }
        if trip.cargo.len() != rules.goods.len() {
            return None;
        }
        for (good, &units) in rules.goods.iter().zip(&trip.cargo) {
            total += BigInt::from(units) * good.kcal;
        }
    }
    Some(BigRational::from_integer(total))
}

/// Project food-for-the-year at the start of each coming month.
/// Uses the previous year's monthly receipts, today's intake and known cargo arrivals.
#[must_use]
pub fn year_projection(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
    today: ck_sim::Date,
) -> Option<Vec<(u16, u8, BigRational)>> {
    let pop = place.pops.get(pop_index)?;
    let burn = &pop.consumption.last_food_burn;
    if burn <= &integer(0) {
        return None;
    }
    let mut buildings = place.buildings.clone();
    let mut owners = Vec::with_capacity(buildings.len());
    for index in 0..buildings.len() {
        owners.push(crate::resolve_owner_shares_for(&place.pops, &mut buildings, index).ok()?);
    }
    let mut held = held_kcal(rules, place, pop_index, &owners)?;
    let mut cargo = std::array::from_fn::<_, 12, _>(|_| integer(0));
    let now = ck_sim::GameTime::from_date(today).ok()?.hours();
    for trip in &place.trade.expeditions {
        if trip.trader as usize != pop_index
            || (!trip.traded && trip.phase != crate::Phase::Homeward)
        {
            continue;
        }
        if trip.cargo.len() != rules.goods.len() {
            return None;
        }
        let amount = trip
            .cargo
            .iter()
            .zip(&rules.goods)
            .fold(integer(0), |sum, (&units, good)| {
                sum + BigRational::from_integer(BigInt::from(units) * good.kcal)
            });
        let arrival = trip
            .remaining_hours(rules)
            .and_then(|hours| u64::try_from(hours.ceil().to_integer()).ok())
            .and_then(|hours| now.checked_add(hours))
            .and_then(|hours| ck_sim::GameTime::from_hours(hours).date().ok());
        let offset = arrival.map_or(0, |date| {
            (i32::from(date.year) - i32::from(today.year)) * 12 + i32::from(date.month)
                - i32::from(today.month)
        });
        if let Ok(offset) = usize::try_from(offset)
            && offset < cargo.len()
        {
            cargo[offset] += amount;
        }
    }
    let mut cargo_remaining = inbound_kcal(rules, place, pop_index)?;
    let annual_receipts = BigRational::from_integer(
        pop.consumption
            .food_history
            .net_expected_kcal(&pop.consumption.food_out_history)
            .into(),
    );
    let receipt_months = pop.consumption.food_history.forecast_months();
    let paid_months = pop.consumption.food_out_history.forecast_months();
    let mut year = today.year;
    let mut month = today.month;
    let mut out = Vec::with_capacity(12);
    for offset in 0..12 {
        let month_days = ck_sim::days_in_month(year, month).ok()?;
        let days = if offset == 0 {
            month_days.checked_sub(today.day)?.checked_add(1)?
        } else {
            month_days
        };
        let receipt = BigRational::new(
            (BigInt::from(receipt_months[offset]) - BigInt::from(paid_months[offset]))
                * BigInt::from(days),
            BigInt::from(month_days),
        );
        held = (held + receipt + &cargo[offset]
            - &pop.consumption.last_food_eaten * BigInt::from(days))
        .max(integer(0));
        cargo_remaining = (cargo_remaining - &cargo[offset]).max(integer(0));
        if month == 12 {
            year = year.checked_add(1)?;
            month = 1;
        } else {
            month += 1;
        }
        let score = (&held + &annual_receipts + &cargo_remaining).max(integer(0))
            / (burn * BigInt::from(rules.food_energy.forecast_days));
        out.push((year, month, score));
    }
    Some(out)
}

/// Food held by a pop: its stock and pantry, its storehouse claim, and its
/// share of non-storehouse producing stock. A physical storehouse is not counted twice.
#[must_use]
pub fn held_kcal(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
) -> Option<BigRational> {
    held_kcal_at_prices(rules, place, pop, owners, &place.prices_milli)
}

fn held_kcal_at_prices(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    prices: &[u64],
) -> Option<BigRational> {
    let person = place.pops.get(pop)?;
    if person.stock.len() != rules.goods.len()
        || (!person.consumption.pantry_kcal.is_empty()
            && person.consumption.pantry_kcal.len() != rules.goods.len())
        || owners.len() != place.buildings.len()
    {
        return None;
    }
    let mut held = integer(0);
    for (index, good) in rules.goods.iter().enumerate() {
        held += BigRational::from_integer(
            (u128::from(person.stock[index]) * u128::from(good.kcal)).into(),
        );
        held += BigRational::from_integer(
            person
                .consumption
                .pantry_kcal
                .get(index)
                .copied()
                .unwrap_or(0)
                .into(),
        );
    }
    let (_, protected) = crate::building_supply_protection(rules, place, prices).ok()?;
    for (building_index, (building, shares)) in place.buildings.iter().zip(owners).enumerate() {
        if shares.len() != place.pops.len() || building.stock.len() != rules.goods.len() {
            return None;
        }
        if let Some(accounts) = &building.storehouse_accounts {
            let account = accounts.pops.get(pop)?;
            if account.len() != rules.goods.len() {
                return None;
            }
            for (units, good) in account.iter().zip(&rules.goods) {
                held +=
                    BigRational::from_integer((u128::from(*units) * u128::from(good.kcal)).into());
            }
        }
        if shares[pop] > 1000 {
            return None;
        }
        let shared = building
            .storehouse_accounts
            .as_ref()
            .map_or(&building.stock, |accounts| &accounts.communal);
        if shared.len() != rules.goods.len() {
            return None;
        }
        for (good_index, (units, good)) in shared.iter().zip(&rules.goods).enumerate() {
            let household = units.saturating_sub(*protected.get(building_index)?.get(good_index)?);
            held += BigRational::new(
                BigInt::from(household) * BigInt::from(good.kcal) * BigInt::from(shares[pop]),
                1000.into(),
            );
        }
    }
    Some(held)
}

/// The target is the annual gap, bounded by 60 and 365 days' burn.
#[must_use]
pub fn food_target(
    rules: &FoodEnergyRules,
    burn: &BigRational,
    expected: &BigRational,
) -> Option<BigRational> {
    if !rules.valid() || burn < &integer(0) {
        return None;
    }
    let annual = burn * BigInt::from(rules.forecast_days);
    let minimum = burn * BigInt::from(rules.target_min_days);
    Some((annual.clone() - expected).clamp(minimum, annual))
}

/// Food target when everyone is away uses 60 days of their at-home burn.
#[must_use]
pub fn household_target(
    rules: &FoodEnergyRules,
    burn: &BigRational,
    all_home: &BigRational,
    expected: &BigRational,
) -> Option<BigRational> {
    if !rules.valid() || burn < &integer(0) || all_home < &integer(0) {
        return None;
    }
    if burn == &integer(0) {
        Some(all_home * BigInt::from(rules.target_min_days))
    } else {
        food_target(rules, burn, expected)
    }
}

/// Cheapest reference person-month of food, in the opening price's units.
#[must_use]
pub fn minimum_food_month(goods: &[crate::Good], prices: &[u64]) -> Option<BigRational> {
    if goods.len() != prices.len() {
        return None;
    }
    goods
        .iter()
        .zip(prices)
        .filter(|(good, _)| good.kcal > 0)
        .map(|(good, &price)| BigRational::new(price.into(), good.kcal.into()))
        .min()
        .map(|unit| unit * integer(30 * 2400))
}

/// Convert a kcal-share food target to whole units of a food good.
#[must_use]
pub fn target_units(target: &BigRational, kcal_share_pm: u16, kcal_per_unit: u64) -> Option<u64> {
    if target < &integer(0) || kcal_share_pm > 1000 || kcal_per_unit == 0 {
        return None;
    }
    let units = target * BigInt::from(kcal_share_pm)
        / (BigInt::from(1000_u64) * BigInt::from(kcal_per_unit));
    u64::try_from(units.ceil().to_integer()).ok()
}

/// Nutrient ratio of a nursing infant: milk at the women's status plus pap
/// already allocated from the realised meal.
#[must_use]
pub fn nursing_nutrient_ratio(
    rules: &FoodEnergyRules,
    milk_kcal: &BigRational,
    women_status_pm: u16,
    pap_ratio: &BigRational,
) -> Option<BigRational> {
    if !rules.valid()
        || milk_kcal < &integer(0)
        || milk_kcal > &integer(i64::from(rules.nursing_kcal))
        || women_status_pm > 1000
        || pap_ratio < &integer(0)
    {
        return None;
    }
    Some(
        milk_kcal / integer(i64::from(rules.nursing_kcal))
            * ratio(i64::from(women_status_pm), 1000)
            + pap_ratio,
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn profiled_meal_uses_unassigned_food_in_proportion() {
        use std::collections::BTreeMap;
        let mut rules = crate::fixtures::rules();
        let seaweed = crate::fixtures::good(&rules, "seaweed");
        let apples = crate::fixtures::good(&rules, "apples");
        rules.goods[seaweed].kcal = 100;
        rules.goods[apples].kcal = 100;
        let mut place = crate::fixtures::place(&rules, 1);
        place.buildings.clear();
        place.pops[0].employment.clear();
        place.pops[0].stock.fill(0);
        place.pops[0].consumption.pantry_kcal.fill(0);
        place.pops[0].stock[seaweed] = 1;
        place.pops[0].stock[apples] = 1;
        rules.diet_profiles.insert(
            place.pops[0].kind.clone(),
            BTreeMap::from([("fish".into(), 1000)]),
        );
        let diet = meal_diet(&rules, &place, 0, &place.prices_milli, None).unwrap();
        let eaten =
            eat_kcal_with_diet(&rules, &mut place.pops[0], &integer(100), Some(&diet)).unwrap();
        assert_eq!((eaten[seaweed], eaten[apples]), (50, 50));
    }

    #[test]
    fn ck462_food_use_counts_opened_and_pantry_kcal_in_thousandths() {
        use ck_sim::Canonical;
        let mut rules = crate::fixtures::rules();
        let food = crate::fixtures::good(&rules, "oats");
        rules.goods[food].kcal = 300;
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].stock.fill(0);
        place.pops[0].stock[food] = 1;
        let mut history = crate::culture_goods::CultureGood {
            known: false,
            factor_pm: 1000,
            used_year: 0,
            wanted_year: 0,
        };
        for _ in 0..2 {
            let eaten = eat_kcal(&rules, &mut place.pops[0], &integer(100)).unwrap();
            assert_eq!(eaten[food], 100);
            history.used_year += eaten[food] * 1000 / u128::from(rules.goods[food].kcal);
            history = crate::culture_goods::CultureGood::from_bytes(&history.to_bytes().unwrap())
                .unwrap();
        }
        assert_eq!(history.used_year, 666);
        assert_eq!(place.pops[0].stock[food], 0);
        assert_eq!(place.pops[0].consumption.pantry_kcal[food], 100);
    }
    use super::*;

    #[test]
    fn held_salt_opens_once_and_supplies_one_fortieth_pound_daily() {
        let rules = crate::fixtures::shipped();
        let salt = crate::fixtures::good(&rules, "sea_salt");
        let mut place = crate::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        pop.stock[salt] = 1;
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            ..Default::default()
        };
        for _ in 0..40 {
            let used = use_household_salt(&rules, pop, 1, &mut ledger).unwrap();
            assert_eq!(used, 25);
            assert_eq!(
                BigRational::new(
                    BigInt::from(used) * BigInt::from(rules.goods[salt].iodine_ug),
                    1000.into()
                ),
                ratio(45, 4)
            );
        }
        assert_eq!(
            (
                pop.stock[salt],
                pop.consumption.salt_pantry_milli,
                ledger.opened[salt]
            ),
            (0, 0, 1)
        );
        assert_eq!(use_household_salt(&rules, pop, 1, &mut ledger), Some(0));
    }

    #[test]
    fn noon_credits_iodine_from_held_salt() {
        let mut rules = crate::fixtures::shipped();
        let food = crate::fixtures::good(&rules, "oats");
        let salt = crate::fixtures::good(&rules, "sea_salt");
        for (index, good) in rules.goods.iter_mut().enumerate() {
            if index != salt {
                good.iodine_ug = 0;
            }
        }
        let mut base = crate::fixtures::place(&rules, 1);
        base.pops[0].cells = crate::population::Population::default();
        base.pops[0].cells.men.adults = 1;
        base.pops[0].workers = 1;
        base.pops[0].dependents = 0;
        base.pops[0].stock[food] = 10;
        let mut salted = base.clone();
        salted.pops[0].stock[salt] = 1;
        let run = |place: &mut crate::PlaceState| {
            let mut ledger = crate::DailyConsumptionLedger {
                opened: vec![0; rules.goods.len()],
                butchered: vec![0; rules.goods.len()],
                lost: vec![0; rules.goods.len()],
                herd_slaughter: vec![0; rules.herd_species.len()],
                ..Default::default()
            };
            let mut allowances = vec![vec![0; rules.goods.len()]];
            feed_noon(
                &rules,
                place,
                0,
                &[],
                &mut allowances,
                &integer(0),
                530_000,
                1,
                &mut ledger,
            )
            .unwrap();
            ledger
        };
        run(&mut base);
        let ledger = run(&mut salted);
        let adult = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        assert!(
            salted.pops[0].consumption.nutrients[adult].values[3]
                > base.pops[0].consumption.nutrients[adult].values[3]
        );
        assert_eq!(
            (
                ledger.opened[salt],
                salted.pops[0].consumption.salt_pantry_milli
            ),
            (1, 975)
        );
    }

    #[test]
    fn r8_status_converges_in_fixed_units_and_survives_reload() {
        use ck_sim::Canonical;
        let mut status = NutrientStatus::default();
        let targets = std::array::from_fn(|_| ratio(1, 4));
        let mut previous = 1_000_000;
        for day in 0..1000 {
            assert!(status.day(&targets, [45, 450, 180, 75, 90]));
            let current = status.units(0).unwrap();
            assert!(current <= previous && current >= 250_000);
            if previous > 250_000 {
                assert!(current < previous);
            }
            previous = current;
            if day == 499 {
                let mut bytes = Vec::new();
                status.encode(&mut bytes).unwrap();
                status = NutrientStatus::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(status.units(0), Some(250_000));
        assert!(status.day(&targets, [45, 450, 180, 75, 90]));
        assert_eq!(status.units(0), Some(250_000));
    }

    #[test]
    fn r8_nutrient_integer_targets_match_exact_floor_and_cap() {
        for input in [
            ratio(0, 1),
            ratio(1, 3),
            ratio(999_999, 1_000_000),
            ratio(1, 1),
            ratio(7, 4),
        ] {
            let expected = u32::try_from(
                (&input * integer(1_000_000))
                    .min(integer(1_000_000))
                    .to_integer(),
            )
            .unwrap();
            let mut status = NutrientStatus::default();
            assert!(status.day(&std::array::from_fn(|_| input.clone()), [1; 5]));
            assert_eq!(status.units(0), Some(expected));
        }
        let mut invalid = NutrientStatus::default();
        invalid.values[0] = ratio(1, 3);
        let original = invalid.clone();
        assert!(!invalid.day(&std::array::from_fn(|_| ratio(1, 1)), [1; 5]));
        assert_eq!(invalid, original);
    }

    #[test]
    fn r8_status_weighted_mean_rounds_nearest_halves_down() {
        let mut a = NutrientStatus::default();
        let mut b = NutrientStatus::default();
        a.values[0] = ratio(500_000, 1000);
        b.values[0] = ratio(500_002, 1000);
        assert!(a.mix(2, &b, 1));
        assert_eq!(a.units(0), Some(500_001));
        a.values[0] = ratio(500_000, 1000);
        b.values[0] = ratio(500_001, 1000);
        assert!(a.mix(1, &b, 1));
        assert_eq!(a.units(0), Some(500_000));
    }

    #[test]
    fn nutrient_movement_and_empty_destination_preserve_status_on_reload() {
        let mut source = NutrientStatus::default();
        assert!(source.day(&std::array::from_fn(|_| integer(0)), [45, 450, 180, 75, 90]));
        let mut destination = NutrientStatus::default();
        assert!(destination.mix(0, &source, 1));
        assert_eq!(destination, source);
        let mut bytes = Vec::new();
        destination.encode(&mut bytes).unwrap();
        assert_eq!(
            NutrientStatus::decode(&mut ck_sim::Reader::new(&bytes)).unwrap(),
            source
        );
    }

    #[test]
    fn history_replaces_one_expired_bucket_and_roundtrips() {
        use ck_sim::Canonical;
        let mut history = FoodHistory::seeded(1200);
        history.advance_month();
        assert!(history.receive(250));
        assert_eq!(history.expected_kcal(), 1350);
        assert_eq!(
            history.forecast_months()[0],
            100,
            "current receipts do not erase last year's same month"
        );
        let mut bytes = Vec::new();
        history.encode(&mut bytes).unwrap();
        let mut copy = FoodHistory::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
        assert_eq!(copy.forecast_months(), history.forecast_months());
        for _ in 0..11 {
            copy.advance_month();
        }
        assert_eq!(copy.expected_kcal(), 250);
        copy.advance_month();
        assert_eq!(copy.expected_kcal(), 0);
    }

    #[test]
    fn minimum_month_uses_the_cheapest_kcal_at_opening_prices() {
        let rules = crate::fixtures::rules();
        let mut prices = vec![u64::MAX; rules.goods.len()];
        let oats = crate::fixtures::good(&rules, "oats");
        let fish = crate::fixtures::good(&rules, "white_fish");
        prices[oats] = 406;
        prices[fish] = 132;
        assert_eq!(
            minimum_food_month(&rules.goods, &prices),
            Some(integer(720))
        );
    }

    #[test]
    fn shipped_food_values_and_rules_are_loaded() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
        let rules = crate::Rules::load(path).unwrap();
        assert_eq!(rules.food_energy, FoodEnergyRules::default());
        let oats = rules.goods.iter().find(|good| good.id == "oats").unwrap();
        assert_eq!(
            (oats.kcal, oats.protein_g, oats.iron_mg, oats.calcium_mg),
            (40_600, 1_250, 490, 5_600)
        );
        let fish = rules
            .goods
            .iter()
            .find(|good| good.id == "white_fish")
            .unwrap();
        assert_eq!((fish.kcal, fish.iodine_ug), (1_320, 1_350));
        let meal = meal_nutrients(&[(fish, integer(660)), (oats, integer(20_300))]).unwrap();
        assert_eq!(meal.protein_g, ratio(1_535, 2));
        assert_eq!(meal.amounts[3], integer(775));
    }

    #[test]
    fn food_data_refuses_the_removed_hunger_and_necessities_fields() {
        let source = include_str!("../../../assets/game/economy.toml");
        let old_hunger = source.replacen("id=\"oats\"", "id=\"oats\"\nhunger_centi=1", 1);
        assert!(toml::from_str::<crate::Rules>(&old_hunger).is_err());
        let old_necessities = source.replacen("id=\"oats\"", "id=\"oats\"\nnecessities_centi=1", 1);
        let rules = toml::from_str::<crate::Rules>(&old_necessities).unwrap();
        assert!(rules.validate("fixture").is_err());
    }

    #[test]
    fn burn_reflects_activity_sex_stage_and_weight() {
        let heavy = daily_burn(
            &FoodEnergyRules::default(),
            Stage::Adult,
            Sex::Man,
            &integer(68),
            &integer(4),
            12,
        )
        .unwrap();
        assert!(heavy > integer(4200) && heavy < integer(4400));
        let woman = daily_burn(
            &FoodEnergyRules::default(),
            Stage::Adult,
            Sex::Woman,
            &integer(60),
            &integer(2),
            6,
        )
        .unwrap();
        assert!(woman > integer(1800) && woman < integer(1900));
        let elder = daily_burn(
            &FoodEnergyRules::default(),
            Stage::Elder,
            Sex::Woman,
            &integer(60),
            &ratio(3, 2),
            4,
        )
        .unwrap();
        assert!(elder > integer(1400) && elder < integer(1500));
        assert!(
            daily_burn(
                &FoodEnergyRules::default(),
                Stage::Adult,
                Sex::Man,
                &integer(60),
                &integer(4),
                12
            )
            .unwrap()
                < heavy
        );
    }

    #[test]
    fn rationing_gorging_and_food_cap_are_separate() {
        for (held, expected) in [
            (547_500, 1250),
            (1_095_000, 2000),
            (292_000, 800),
            (109_500, 500),
        ] {
            assert_eq!(
                requested_intake(&FoodEnergyRules::default(), &integer(1000), &integer(held)),
                Some(integer(expected))
            );
        }
        assert_eq!(
            requested_intake(
                &FoodEnergyRules::default(),
                &integer(1000),
                &integer(365_000)
            )
            .unwrap()
            .min(integer(600)),
            integer(600)
        );
        assert_eq!(
            requested_intake(&FoodEnergyRules::default(), &integer(0), &integer(100)),
            None
        );
    }

    #[test]
    fn infant_deficit_uses_authored_twelve_kg_baseline() {
        let rules = FoodEnergyRules::default();
        let kg = weight_change(&rules, &integer(1000), &integer(1100)).unwrap();
        let per_mille = kg * integer(1000) / integer(i64::from(rules.infant_baseline_kg));
        assert_eq!(per_mille, ratio(-1000, 924));
    }

    #[test]
    fn nursing_and_energy_balance() {
        assert_eq!(
            nursing_milk(&FoodEnergyRules::default(), Some(&integer(800))),
            Some(integer(600))
        );
        assert_eq!(
            nursing_milk(&FoodEnergyRules::default(), Some(&integer(700))),
            Some(integer(300))
        );
        assert_eq!(
            nursing_milk(&FoodEnergyRules::default(), None),
            Some(integer(0))
        );
        assert_eq!(
            weight_change(&FoodEnergyRules::default(), &integer(1040), &integer(0)).unwrap()
                * integer(84),
            ratio(84, 10)
        );
        assert_eq!(
            weight_change(&FoodEnergyRules::default(), &integer(0), &integer(770)),
            Some(ratio(-1, 10))
        );
    }

    #[test]
    fn sunlight_mirrors_seasons_and_food_target_is_bounded() {
        assert_eq!(target_units(&integer(60_000), 500, 40_600), Some(1));
        assert_eq!(target_units(&integer(100_000), 500, 0), None);
        assert_eq!(
            household_target(
                &FoodEnergyRules::default(),
                &integer(0),
                &integer(1000),
                &integer(999_999)
            ),
            Some(integer(60_000))
        );
        assert_eq!(
            sun_fraction(&FoodEnergyRules::default(), 530_000, 1),
            Some(integer(0))
        );
        assert_eq!(
            sun_fraction(&FoodEnergyRules::default(), -530_000, 1),
            Some(integer(1))
        );
        assert_eq!(
            sun_fraction(&FoodEnergyRules::default(), 480_000, 3),
            Some(ratio(1, 2))
        );
        assert_eq!(
            sun_fraction(&FoodEnergyRules::default(), 340_000, 12),
            Some(integer(1))
        );
        assert_eq!(
            food_target(
                &FoodEnergyRules::default(),
                &integer(1000),
                &integer(400_000)
            ),
            Some(integer(60_000))
        );
        assert_eq!(
            food_target(
                &FoodEnergyRules::default(),
                &integer(1000),
                &integer(100_000)
            ),
            Some(integer(265_000))
        );
        assert_eq!(
            food_target(&FoodEnergyRules::default(), &integer(1000), &integer(0)),
            Some(integer(365_000))
        );
        assert_eq!(
            food_target(
                &FoodEnergyRules::default(),
                &integer(1000),
                &integer(-1_000_000)
            ),
            Some(integer(365_000))
        );
        assert_eq!(
            household_target(
                &FoodEnergyRules::default(),
                &integer(0),
                &integer(1000),
                &integer(-81_200)
            ),
            Some(integer(60_000))
        );
    }

    #[test]
    fn shared_job_activity_is_weighted_by_active_places() {
        let rules = crate::fixtures::shipped();
        let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let mut levels = vec![0; farm.methods.len()];
        for id in ["mixed_farming", "turf_cutting"] {
            levels[farm.methods.iter().position(|m| m.id == id).unwrap()] = 1;
        }
        assert_eq!(
            pooled_activity(farm, &levels, "peasant_labour"),
            Some(ratio(7, 2))
        );
        levels[farm
            .methods
            .iter()
            .position(|m| m.id == "turf_cutting")
            .unwrap()] = 0;
        assert_eq!(
            pooled_activity(farm, &levels, "peasant_labour"),
            Some(integer(3))
        );
    }

    #[test]
    fn cohort_includes_build_hands_and_milk_once() {
        let rules = FoodEnergyRules::default();
        let mut people = [0; 10];
        let adult = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
        let infant = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Infant);
        people[adult] = 2;
        people[infant] = 3;
        let jobs = [StaffedActivity {
            met: integer(4),
            people: [0, 2],
        }];
        let (cells, milk) = cohort_burn(
            &rules,
            people,
            &std::array::from_fn(|_| integer(1_000_000)),
            [68_000, 60_000],
            &jobs,
        )
        .unwrap();
        assert_eq!(milk, integer(600));
        assert_eq!(cells[infant].nursing, integer(1));
        assert_eq!(cells[infant].food_burn, integer(2200));
        let one = daily_burn(
            &rules,
            Stage::Adult,
            Sex::Woman,
            &integer(60),
            &integer(4),
            12,
        )
        .unwrap();
        assert_eq!(cells[adult].food_burn, one * integer(2) + integer(600));
        assert!(
            cohort_burn(
                &rules,
                people,
                &std::array::from_fn(|_| integer(1_000_000)),
                [68_000, 60_000],
                &[StaffedActivity {
                    met: integer(4),
                    people: [0, 3]
                }]
            )
            .is_none()
        );
    }

    #[test]
    fn empty_cohort_keeps_food_and_reports_no_sustainability() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].cells = crate::population::Population::default();
        let food = crate::fixtures::good(&rules, "oats");
        place.pops[0].stock[food] = 5;
        let prior_weights = place.pops[0].cell_weights.clone();
        let prior_nutrients = place.pops[0].consumption.nutrients.clone();
        let mut ledger = crate::DailyConsumptionLedger::default();
        let mut allowances = vec![vec![0; rules.goods.len()]];
        let meal = feed_noon(
            &rules,
            &mut place,
            0,
            &[],
            &mut allowances,
            &integer(0),
            530_000,
            1,
            &mut ledger,
        )
        .unwrap();
        assert_eq!(meal.sustainability, None);
        assert_eq!(place.pops[0].stock[food], 5);
        assert_eq!(place.pops[0].cell_weights, prior_weights);
        assert_eq!(place.pops[0].consumption.nutrients, prior_nutrients);
        assert_eq!(place.pops[0].consumption.food_part_pm, 1000);
    }

    #[test]
    fn inbound_cargo_leaves_forecast_when_it_unloads_into_store() {
        let mut rules = crate::fixtures::herd_rules();
        let mut state = crate::expedition_tests::two_places(&mut rules);
        let fish = crate::fixtures::good(&rules, "white_fish");
        let made = crate::expedition_tests::hours(crate::expedition_tests::at(10, 5));
        state
            .order_trade(
                &rules,
                0,
                0,
                crate::expedition_tests::the_plan(&rules, 6, 5),
                made,
            )
            .unwrap();
        for hour in 5..=12 {
            crate::expedition_tests::tick(
                &rules,
                &mut state,
                crate::expedition_tests::at(10, hour),
            );
        }
        let before = &state.places[0];
        let inbound = inbound_kcal(&rules, before, 0).unwrap();
        assert!(inbound > integer(0));
        let fish_before = before.pops[0].stock[fish];
        for hour in 13..=16 {
            crate::expedition_tests::tick(
                &rules,
                &mut state,
                crate::expedition_tests::at(10, hour),
            );
        }
        let after = &state.places[0];
        assert_eq!(inbound_kcal(&rules, after, 0), Some(integer(0)));
        assert_eq!(
            BigRational::from_integer(
                ((after.pops[0].stock[fish] - fish_before) * rules.goods[fish].kcal).into()
            ),
            inbound
        );
    }

    #[test]
    fn a_storehouse_claim_counts_once_even_when_the_pop_owns_the_building() {
        let mut rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        rules.goods[oats].kcal = 1_000;
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].stock[oats] = 2;
        place.pops[0].consumption.pantry_kcal[oats] = 500;
        let house = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 1);
        let mut accounts = crate::empty_storehouse_accounts(&rules, 1);
        accounts.pops[0][oats] = 4;
        accounts.communal[oats] = 6;
        place.buildings[house].stock[oats] = 10;
        place.buildings[house].storehouse_accounts = Some(accounts);
        assert_eq!(
            held_kcal(&rules, &place, 0, &[vec![1_000]]),
            Some(integer(12_500))
        );
    }

    #[test]
    fn communal_food_is_exactly_shared_and_a_coowner_draw_does_not_enter_rings() {
        let mut rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        rules.goods[oats].kcal = 40_600;
        let mut place = crate::fixtures::place(&rules, 2);
        for pop in &mut place.pops {
            pop.stock.fill(0);
            pop.consumption.pantry_kcal.fill(0);
        }
        let house = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 1);
        let mut accounts = crate::empty_storehouse_accounts(&rules, 2);
        accounts.communal[oats] = 9;
        place.buildings[house].stock[oats] = 9;
        place.buildings[house].storehouse_accounts = Some(accounts);
        let owners = vec![vec![750, 250]];
        assert_eq!(
            held_kcal(&rules, &place, 0, &owners),
            Some(integer(274_050))
        );
        assert_eq!(held_kcal(&rules, &place, 1, &owners), Some(integer(91_350)));
        crate::debit_storehouse(&mut place.buildings[house], None, oats, 3).unwrap();
        place.pops[0].stock[oats] = 3;
        assert_eq!(
            held_kcal(&rules, &place, 0, &owners),
            Some(integer(304_500))
        );
        assert_eq!(held_kcal(&rules, &place, 1, &owners), Some(integer(60_900)));
        for pop in &place.pops {
            assert_eq!(pop.consumption.food_history.expected_kcal(), 0);
            assert_eq!(pop.consumption.food_out_history.expected_kcal(), 0);
        }
        assert_eq!(
            held_kcal(&rules, &place, 1, &[vec![1_000, 0]]),
            Some(integer(0))
        );
    }

    #[test]
    fn estate_locks_precede_recipe_protection_in_food_held() {
        let rules = crate::fixtures::rules();
        let milk = crate::fixtures::good(&rules, "cow_milk");
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
            pop.kind = "peasant".into();
            pop.stock.fill(0);
            pop.consumption.pantry_kcal.fill(0);
        }
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        let method = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap()
            .methods
            .iter()
            .position(|method| method.id == "cheese_making")
            .unwrap();
        place.buildings[farm].method_levels[method] = 1;
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(method).unwrap(),
                None,
                13,
            ));
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].stock[milk] = 6;
        place.buildings[farm].stock[oats] = 4;
        let mut book = crate::contracts::ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        crate::swap_tests::own(&mut place, farm, 0, 0);
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let supply = locks.supply_view(&place).unwrap();
        assert_eq!(supply.buildings[farm].stock[milk], 3);
        assert_eq!(supply.buildings[farm].stock[oats], 2);
        let (_, protected) =
            crate::building_supply_protection(&rules, &supply, &supply.prices_milli).unwrap();
        assert_eq!(protected[farm][milk], 3);
        let mut ownership = supply.clone();
        let resolved = crate::resolve_owner_shares(&mut ownership, farm).unwrap();
        assert_eq!(resolved, vec![0, 1000]);
        let shares = vec![resolved];
        assert_eq!(
            held_kcal(&rules, &supply, 1, &shares),
            Some(integer(81_200))
        );
        let mut state = crate::fixtures::world(vec![place]);
        state.contracts = book;
        let mut bytes = Vec::new();
        Canonical::encode(&state, &mut bytes).unwrap();
        let mut reader = ck_sim::Reader::new(&bytes);
        let mut restored = <crate::EconomyState as Canonical>::decode(&mut reader).unwrap();
        reader.finish().unwrap();
        crate::rehydrate_market_prices(&rules, &mut restored).unwrap();
        let locked =
            crate::contracts::PlaceEstateLocks::snapshot(&restored.places[0], &restored.contracts)
                .unwrap();
        let reloaded_supply = locked.supply_view(&restored.places[0]).unwrap();
        assert_eq!(
            held_kcal(&rules, &reloaded_supply, 1, &shares),
            Some(integer(81_200))
        );
    }

    #[test]
    fn year_projection_keeps_monthly_receipts_and_remaining_days() {
        let mut rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        rules.goods[oats].kcal = 1000;
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].stock[oats] = 100;
        place.pops[0].consumption.food_history = FoodHistory::seeded(12_000);
        place.pops[0].consumption.last_food_burn = integer(1000);
        place.pops[0].consumption.last_food_eaten = integer(1000);
        let columns = year_projection(
            &rules,
            &place,
            0,
            ck_sim::Date {
                year: 768,
                month: 1,
                day: 16,
                hour: 12,
            },
        )
        .unwrap();
        assert_eq!(columns.len(), 12);
        assert_eq!((columns[0].0, columns[0].1), (768, 2));
        let expected = (integer(96_000) + ratio(16_000, 31)) / integer(365_000);
        assert_eq!(columns[0].2, expected);
        assert_eq!((columns[11].0, columns[11].1), (769, 1));
    }

    #[test]
    fn negative_net_food_is_clamped_and_paid_months_change_the_projection() {
        let mut rules = crate::fixtures::rules();
        let food = crate::fixtures::good(&rules, "oats");
        rules.goods[food].kcal = 1_000;
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].cells = crate::population::Population::default();
        place.pops[0].cells.men.adults = 1;
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        place.pops[0].stock[food] = 1;
        place.pops[0]
            .consumption
            .food_out_history
            .receive(1_000_000);
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..Default::default()
        };
        let mut allowances = vec![vec![0; rules.goods.len()]];
        let meal = feed_noon(
            &rules,
            &mut place,
            0,
            &[],
            &mut allowances,
            &integer(0),
            530_000,
            1,
            &mut ledger,
        )
        .unwrap();
        assert_eq!(meal.sustainability, Some(integer(0)));
        assert_eq!(meal.requested, &meal.burn / integer(2));
        let projected = year_projection(
            &rules,
            &place,
            0,
            ck_sim::Date {
                year: 768,
                month: 1,
                day: 16,
                hour: 12,
            },
        )
        .unwrap();
        assert!(projected.iter().all(|(_, _, score)| *score == integer(0)));
    }

    #[test]
    fn in_and_out_histories_roll_and_restore_together() {
        use ck_sim::Canonical;
        let rules = crate::fixtures::rules();
        let mut state = crate::fixtures::world(vec![crate::fixtures::place(&rules, 1)]);
        let consumption = &mut state.places[0].pops[0].consumption;
        assert!(consumption.food_history.receive(100));
        assert!(consumption.food_out_history.receive(250));
        consumption.food_history.advance_month();
        consumption.food_out_history.advance_month();
        assert!(consumption.food_history.receive(30));
        assert!(consumption.food_out_history.receive(10));
        let expected_in = consumption.food_history.forecast_months();
        let expected_out = consumption.food_out_history.forecast_months();
        let loaded = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        let c = &loaded.places[0].pops[0].consumption;
        assert_eq!(c.food_history.net_expected_kcal(&c.food_out_history), -130);
        assert_eq!(c.food_history.forecast_months(), expected_in);
        assert_eq!(c.food_out_history.forecast_months(), expected_out);
    }

    #[test]
    fn noon_never_eats_forecast_food() {
        let mut rules = crate::fixtures::rules();
        let food = crate::fixtures::good(&rules, "oats");
        rules.goods[food].kcal = 600;
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].cells = crate::population::Population::default();
        place.pops[0].cells.men.adults = 1;
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        place.pops[0].stock[food] = 1;
        let burn = household_burn(&rules, &place, 0)
            .unwrap()
            .0
            .into_iter()
            .fold(integer(0), |sum, c| sum + c.food_burn);
        let inbound = &burn * integer(365) - integer(600);
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..Default::default()
        };
        let mut allowances = vec![vec![0; rules.goods.len()]];
        let meal = feed_noon(
            &rules,
            &mut place,
            0,
            &[],
            &mut allowances,
            &inbound,
            530_000,
            1,
            &mut ledger,
        )
        .unwrap();
        assert_eq!(meal.sustainability, Some(integer(1)));
        assert_eq!(meal.requested, burn);
        assert_eq!(meal.realised, integer(600));
        let adult = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        let cell = meal.cells[adult].as_ref().unwrap();
        assert_eq!(cell.intake, integer(600));
        assert_eq!(cell.burn, burn);
        assert_eq!(meal.cells.iter().flatten().count(), 1);
        assert_eq!(ledger.opened[food], 1);
    }

    #[test]
    fn noon_eats_only_unreserved_personal_food() {
        let mut rules = crate::fixtures::rules();
        let food = crate::fixtures::good(&rules, "oats");
        rules.goods[food].kcal = 600;
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].id = 42;
        place.pops[0].cells = crate::population::Population::default();
        place.pops[0].cells.men.adults = 1;
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        place.pops[0].stock[food] = 4;
        let mut book = crate::contracts::ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        place.pops[0].stock[food] += 1;
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..Default::default()
        };
        let mut allowances = vec![vec![0; rules.goods.len()]];
        let prices = place.prices_milli.clone();
        let meal = feed_noon_at_prices(
            &rules,
            &mut place,
            0,
            &[],
            &mut allowances,
            &integer(0),
            530_000,
            1,
            &mut ledger,
            &prices,
            None,
            &locks,
        )
        .unwrap();
        assert_eq!(place.pops[0].stock[food], 4);
        assert_eq!(ledger.opened[food], 1);
        assert_eq!(meal.realised, integer(600));
    }

    #[test]
    fn food_draw_leaves_the_other_owners_reserved_building_stock() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].stock[oats] = 100;
        let mut book = crate::contracts::ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let mut allowances = vec![vec![0; rules.goods.len()]; 2];
        let prices = place.prices_milli.clone();
        draw_kcal_in_place(
            &rules,
            &mut place,
            1,
            &[vec![500, 500]],
            &mut allowances,
            u128::MAX,
            &prices,
            &locks,
        )
        .unwrap();
        assert_eq!(place.buildings[farm].stock[oats], 50);
        assert_eq!(place.pops[1].stock[oats], 50);
    }

    #[test]
    fn noon_rolls_back_private_draw_and_meal_on_late_failure() {
        let mut rules = crate::fixtures::rules();
        let food = crate::fixtures::good(&rules, "oats");
        rules.goods[food].kcal = 600;
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].cells = crate::population::Population::default();
        place.pops[0].cells.men.adults = 1;
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        place.pops[0].stock[food] = 100;
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..Default::default()
        };
        let mut allowances = vec![vec![0; rules.goods.len()]];
        let before_place = place.clone();
        let before_ledger = ledger.clone();
        let before_allowances = allowances.clone();
        assert!(
            feed_noon(
                &rules,
                &mut place,
                0,
                &[],
                &mut allowances,
                &integer(0),
                530_000,
                13,
                &mut ledger
            )
            .is_none()
        );
        assert_eq!(place, before_place);
        assert_eq!(ledger, before_ledger);
        assert_eq!(allowances, before_allowances);
        assert!(
            feed_noon(
                &rules,
                &mut place,
                0,
                &[],
                &mut allowances,
                &integer(0),
                530_000,
                1,
                &mut ledger
            )
            .is_some()
        );
        assert_ne!(place, before_place);
    }

    #[test]
    fn nursing_nutrients_count_realised_pap_once() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        let mut cells = (0..10)
            .map(|_| FeedingCell {
                people: 0,
                food_burn: integer(0),
                nursing: integer(0),
            })
            .collect::<Vec<_>>();
        let mother = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
        let infant = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Infant);
        cells[mother] = FeedingCell {
            people: 1,
            food_burn: integer(2300),
            nursing: integer(0),
        };
        cells[infant] = FeedingCell {
            people: 1,
            food_burn: integer(300),
            nursing: integer(1),
        };
        let meals = allocate_meal(&cells, &integer(1300), &integer(300)).unwrap();
        let mut nutrients = MealNutrients::default();
        nutrients.amounts[0] = ratio(65, 3);
        apply_meal_nutrients(
            &rules.food_energy,
            pop,
            &cells,
            &meals,
            &nutrients,
            530_000,
            1,
        )
        .unwrap();
        assert_eq!(
            pop.consumption.nutrients[infant].values[0],
            ratio(994_444, 1000)
        );
    }

    #[test]
    fn r11_womens_and_childrens_cells_stop_at_their_own_floors() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        pop.genetics.mean[0] = 170_000;
        pop.genetics.mean[1] = 68_000;
        let woman = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
        let child = crate::deaths::DeathPlans::index(Sex::Man, Stage::Child);
        let infant = crate::deaths::DeathPlans::index(Sex::Man, Stage::Infant);
        let mut cells = (0..10)
            .map(|_| FeedingCell {
                people: 0,
                food_burn: integer(0),
                nursing: integer(0),
            })
            .collect::<Vec<_>>();
        cells[woman] = FeedingCell {
            people: 1,
            food_burn: integer(4000),
            nursing: integer(0),
        };
        cells[child] = FeedingCell {
            people: 1,
            food_burn: integer(4000),
            nursing: integer(0),
        };
        cells[infant] = FeedingCell {
            people: 1,
            food_burn: integer(4000),
            nursing: integer(0),
        };
        for _ in 0..250 {
            apply_meal_weight(&rules, pop, &cells, &integer(0), &integer(0)).unwrap();
        }
        let height = crate::genetics::clamp_attribute(0, 170_000 + rules.genetics.female_offset(0));
        let baseline =
            crate::genetics::clamp_attribute(1, 68_000 + rules.genetics.female_offset(1));
        assert_eq!(
            pop.cell_weights.cells[woman].billionths(),
            crate::weight::minimum_ratio(12, height, baseline).unwrap()
        );
        assert_eq!(
            pop.cell_weights.cells[child].billionths(),
            crate::weight::minimum_ratio(12, 170_000, 68_000).unwrap()
        );
        assert_eq!(pop.cell_weights.cells[infant].billionths(), 510_000_000);
        for (index, stage, expected) in [
            (child, Stage::Child, 10_800),
            (infant, Stage::Infant, 14_400),
        ] {
            assert_eq!(
                pop.cell_weights.cells[index].starvation_pm(&rules.weight, Sex::Man, stage),
                Some(integer(expected))
            );
        }
    }

    #[test]
    fn feeding_two_people_or_a_build_only_cohort_preserves_balance() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        let mut cells = (0..10)
            .map(|_| FeedingCell {
                people: 0,
                food_burn: integer(0),
                nursing: integer(0),
            })
            .collect::<Vec<_>>();
        let adult = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        cells[adult] = FeedingCell {
            people: 2,
            food_burn: integer(4000),
            nursing: integer(0),
        };
        let before = pop.cell_weights.clone();
        apply_meal_weight(&rules, pop, &cells, &integer(4000), &integer(0)).unwrap();
        assert_eq!(pop.cell_weights, before);
        cells[adult].people = 1;
        cells[adult].food_burn = integer(2000);
        apply_meal_weight(&rules, pop, &cells, &integer(2000), &integer(0)).unwrap();
        assert_eq!(pop.cell_weights, before);
    }

    #[test]
    fn meal_charges_women_and_credits_milk_once() {
        let cells = [
            FeedingCell {
                people: 1,
                food_burn: integer(2300),
                nursing: integer(0),
            },
            FeedingCell {
                people: 1,
                food_burn: integer(300),
                nursing: integer(1),
            },
        ];
        let meal = allocate_meal(&cells, &integer(1300), &integer(300)).unwrap();
        assert_eq!(meal[0].food, integer(1150));
        assert_eq!(meal[0].burn, integer(2300));
        assert_eq!(meal[1].food, integer(150));
        assert_eq!(meal[1].milk, integer(300));
        assert_eq!(meal[1].burn, integer(600));
        let empty = allocate_meal(&cells, &integer(0), &integer(300)).unwrap();
        assert_eq!(empty[1].milk, integer(300));
        assert_eq!(empty[0].food, integer(0));
    }

    #[test]
    fn necessity_weights_and_gorging_match_the_witnesses() {
        let rules = FoodEnergyRules::default();
        assert_eq!(
            necessities(&rules, [900, 1000, 700, 1000]),
            Some(integer(905))
        );
        assert_eq!(
            necessities(&rules, [900, 1000, 700, 500]),
            Some(integer(780))
        );
        assert_eq!(surplus_niceties(&ratio(3, 2)), Some(integer(1)));
        assert_eq!(surplus_niceties(&integer(1)), Some(integer(0)));
    }

    #[test]
    fn nutrient_needs_follow_burn_and_nursing() {
        let rules = FoodEnergyRules::default();
        let need = nutrient_needs(
            &rules,
            &integer(2400),
            Stage::Adult,
            Sex::Woman,
            &ratio(1, 2),
        )
        .unwrap();
        assert_eq!(
            need,
            [
                integer(40),
                integer(600),
                integer(20),
                integer(200),
                integer(10),
                integer(800)
            ]
        );
        let child = nutrient_needs(
            &rules,
            &integer(1200),
            Stage::Child,
            Sex::Woman,
            &integer(0),
        )
        .unwrap();
        assert_eq!(child[2], integer(5));
    }

    #[test]
    fn maternal_nutrient_and_mark_multipliers_combine() {
        let rules = FoodEnergyRules::default();
        let mut status = NutrientStatus::default();
        status.values[0] = integer(0);
        status.values[2] = integer(0);
        status.values[3] = integer(0);
        assert_eq!(
            delivery_effects(&rules, &status, true),
            Some((ratio(39, 5), integer(3), ratio(1, 10)))
        );
    }

    #[test]
    fn vulnerabilities_multiply_and_stop_at_thresholds() {
        let rules = FoodEnergyRules::default();
        let mut status = NutrientStatus::default();
        status.values[1] = integer(0);
        status.values[0] = integer(0);
        status.values[4] = integer(0);
        assert_eq!(
            vulnerability(&rules, "pneumonia", &status),
            Some(ratio(507, 200))
        );
        assert_eq!(vulnerability(&rules, "age", &status), Some(integer(1)));
    }

    #[test]
    fn deficiency_thresholds_and_calcium_substitution() {
        assert_eq!(
            scurvy_onset(&FoodEnergyRules::default(), &integer(300)),
            Some(integer(0))
        );
        assert_eq!(
            scurvy_onset(&FoodEnergyRules::default(), &integer(150)),
            Some(ratio(1, 5))
        );
        assert_eq!(
            scurvy_onset(&FoodEnergyRules::default(), &integer(0)),
            Some(integer(1))
        );
        assert_eq!(shortage(&integer(250), 500), Some(ratio(1, 2)));
        assert_eq!(
            d_calcium_ratio(&ratio(1, 10), &ratio(1, 2), &integer(1)),
            Some(integer(1))
        );
    }

    #[test]
    fn nursing_pap_is_not_rationed_twice() {
        assert_eq!(
            nursing_nutrient_ratio(
                &FoodEnergyRules::default(),
                &integer(300),
                1000,
                &ratio(1, 4)
            ),
            Some(ratio(3, 4))
        );
    }

    #[test]
    fn nutrient_store_moves_toward_capped_daily_ratio() {
        assert_eq!(
            nutrient_step(&integer(900), &integer(0), 45),
            Some(integer(880))
        );
        assert_eq!(
            nutrient_step(&integer(500), &integer(2), 10),
            Some(integer(550))
        );
        assert_eq!(nutrient_step(&integer(500), &integer(1), 0), None);
    }
}
