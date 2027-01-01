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

/// A year's food by calendar month, January first, in whole kcal: what came on each month's first day and what on its other days.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct YearFood {
    /// What came on each month's first day.
    pub first: [u64; 12],
    /// What came on the other days of each month.
    pub other: [u64; 12],
    /// Of the other days' food of the month in progress, what has come so far.
    pub so_far: u64,
}

/// Food received or paid out in the month in progress and the eleven before it, and in this month last year. A month turns at its
/// payday. What came on a month's first day is kept apart from what came on its other days.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoodHistory {
    first: [u64; 12],
    other: [u64; 12],
    current: u8,
    prior_first: u64,
    prior_other: u64,
    /// Whether it is still the first day of the month in progress.
    on_first_day: bool,
}

impl FoodHistory {
    /// Seed a year of expected production, distributed exactly over the months, on their other days.
    #[must_use]
    pub fn seeded(annual_kcal: u64) -> Self {
        let mut other = [annual_kcal / 12; 12];
        for month in other.iter_mut().take((annual_kcal % 12) as usize) {
            *month += 1;
        }
        Self {
            first: [0; 12],
            prior_first: 0,
            prior_other: other[0],
            other,
            current: 0,
            on_first_day: false,
        }
    }

    /// The record of a year that ends in the course of this calendar month (1 to 12).
    #[must_use]
    pub fn of_year(year: &YearFood, month: u8) -> Option<Self> {
        let now = usize::from(month.checked_sub(1)?);
        let prior_other = *year.other.get(now)?;
        let from_now = |months: &[u64; 12]| std::array::from_fn(|after| months[(now + after) % 12]);
        let mut other: [u64; 12] = from_now(&year.other);
        other[0] = year.so_far;
        Some(Self {
            first: from_now(&year.first),
            other,
            current: 0,
            prior_first: year.first[now],
            prior_other,
            on_first_day: false,
        })
    }

    /// Advance one calendar month, clearing only the expired month. The new month starts with its first day.
    pub fn advance_month(&mut self) {
        self.current = (self.current + 1) % 12;
        let now = usize::from(self.current);
        self.prior_first = std::mem::take(&mut self.first[now]);
        self.prior_other = std::mem::take(&mut self.other[now]);
        self.on_first_day = true;
    }

    /// Tell the record the day of the month, before anything is received on it.
    pub(crate) fn begin_day(&mut self, day: u8) {
        self.on_first_day &= day == 1;
    }

    /// Whether the month in progress has turned and is still on its first day.
    #[must_use]
    pub(crate) fn on_first_day(&self) -> bool {
        self.on_first_day
    }

    /// Add a received production quantity, refusing overflow without mutation.
    pub fn receive(&mut self, kcal: u64) -> bool {
        let now = usize::from(self.current);
        let (slot, rest) = if self.on_first_day {
            (&mut self.first[now], self.other[now])
        } else {
            (&mut self.other[now], self.first[now])
        };
        // The month's two parts together stay in range too.
        match slot.checked_add(kcal) {
            Some(total) if total.checked_add(rest).is_some() => {
                *slot = total;
                true
            }
            _ => false,
        }
    }

    /// What this month's other days brought last year beyond what they have brought so far.
    pub(crate) fn still_to_come(&self) -> u64 {
        self.prior_other
            .saturating_sub(self.other[usize::from(self.current)])
    }

    /// What the month this many months after this one is expected to bring, on its first day and on its other days. This month
    /// stands for the same month a year on with its own first day, and with the larger of its other days' food and last year's.
    pub(crate) fn month_ahead(&self, after: usize) -> [u64; 2] {
        let now = usize::from(self.current);
        let month = (now + after) % 12;
        let other = self.other[month];
        [
            self.first[month],
            if month == now {
                other.max(self.prior_other)
            } else {
                other
            },
        ]
    }

    fn month_kcal(&self, month: usize) -> u64 {
        self.first[month].saturating_add(self.other[month])
    }

    /// The same calendar months of the preceding year, starting with this month.
    #[must_use]
    pub fn forecast_months(&self) -> [u64; 12] {
        std::array::from_fn(|offset| {
            if offset == 0 {
                self.prior_first.saturating_add(self.prior_other)
            } else {
                self.month_kcal((usize::from(self.current) + offset) % 12)
            }
        })
    }

    /// Total of the month in progress and the eleven before it, in kcal.
    #[must_use]
    pub fn expected_kcal(&self) -> u128 {
        self.first
            .iter()
            .chain(&self.other)
            .map(|&v| u128::from(v))
            .sum()
    }

    /// Food recorded in the current in-progress calendar month, in whole kcal.
    #[must_use]
    pub fn current_month_kcal(&self) -> u64 {
        self.month_kcal(usize::from(self.current))
    }

    /// Food recorded in the most recently completed calendar month, in whole kcal.
    #[must_use]
    pub fn last_completed_month_kcal(&self) -> u64 {
        self.month_kcal((usize::from(self.current) + 11) % 12)
    }
}

impl Default for FoodHistory {
    fn default() -> Self {
        Self::seeded(0)
    }
}

impl Canonical for FoodHistory {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        for month in self.first.iter().chain(&self.other) {
            month.encode(out)?;
        }
        self.current.encode(out)?;
        self.prior_first.encode(out)?;
        self.prior_other.encode(out)?;
        self.on_first_day.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let mut months = [[0; 12]; 2];
        for month in months.iter_mut().flatten() {
            *month = u64::decode(input)?;
        }
        let [first, other] = months;
        let current = u8::decode(input)?;
        if current >= 12 {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "food history month",
                tag: current,
            });
        }
        Ok(Self {
            first,
            other,
            current,
            prior_first: u64::decode(input)?,
            prior_other: u64::decode(input)?,
            on_first_day: bool::decode(input)?,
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
