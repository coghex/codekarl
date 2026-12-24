//! Food energy rules, nutrient stores, and serialized history ledgers.

use super::{BTreeMap, BigInt, Canonical, Deserialize, ExactRatio};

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
) -> Result<ExactRatio, ck_sim::CanonicalError> {
    Ok(ExactRatio::new(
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
    pub nutrient_store_days: [u16; 6],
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
            weight_kcal_per_kg: [7700, 10400],
            nutrient_reference: [40, 600, 10, 150, 10, 800],
            iron_women: 20,
            iodine_nursing: 250,
            nutrient_reference_kcal: 2400,
            nutrient_store_days: [45, 450, 180, 75, 90, 90],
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

    /// Add the food of the past year, a twelfth to each month (CK-717).
    ///
    /// What twelve does not divide goes one kcal each to the month in progress and those after it. This month last year grows as the
    /// month in progress does. Refuses overflow without mutation.
    pub(crate) fn add_past_year(&mut self, kcal: u128) -> bool {
        let grown = || {
            let each = u64::try_from(kcal / 12).ok()?;
            let left = usize::try_from(kcal % 12).ok()?;
            let mut next = self.clone();
            for offset in 0..12 {
                let slot = &mut next.months[(usize::from(self.current) + offset) % 12];
                *slot = slot
                    .checked_add(each)?
                    .checked_add(u64::from(offset < left))?;
            }
            let now = usize::from(self.current);
            let grew = next.months[now] - self.months[now];
            next.prior_current = next.prior_current.checked_add(grew)?;
            Some(next)
        };
        let Some(next) = grown() else {
            return false;
        };
        *self = next;
        true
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

    /// Food recorded in the current in-progress calendar month, in whole kcal.
    #[must_use]
    pub fn current_month_kcal(&self) -> u64 {
        self.months[usize::from(self.current)]
    }

    /// Food recorded in the most recently completed calendar month, in whole kcal.
    #[must_use]
    pub fn last_completed_month_kcal(&self) -> u64 {
        self.months[(usize::from(self.current) + 11) % 12]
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
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        for units in self.units {
            if units > FULL_STORE {
                return Err(ck_sim::CanonicalError::BadTag {
                    ty: "nutrient status",
                    tag: 0,
                });
            }
            units.encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let mut result = Self::default();
        for units in &mut result.units {
            *units = u32::decode(input)?;
            if *units > FULL_STORE {
                return Err(ck_sim::CanonicalError::BadTag {
                    ty: "nutrient status",
                    tag: 0,
                });
            }
        }
        Ok(result)
    }
}
