//! Hourly anonymous death credits.

pub use crate::state_records::deaths::DayPlan;
pub use crate::state_records::deaths::DeathPlans;
pub use crate::state_records::deaths::DemographyCounters;
pub use crate::state_records::deaths::DemographyMonth;
pub use crate::state_records::deaths::Ledger;
use ck_sim::exact_ratio::ExactRatio;
#[cfg(test)]
use ck_sim::{Canonical, Reader};
use num_bigint::BigInt;
use serde::Deserialize;
use std::collections::BTreeMap;

/// Authored yearly steady-cause rates in parts per million, by age stage.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct SteadyRules {
    /// Annual elder age mortality.
    pub elder_age_ppm: u32,
    /// Accident rates, infants through elders; disabled use adults.
    pub accident_ppm: [u32; 4],
    /// Child accident sex multipliers, men then women, per thousand.
    pub child_accident_sex_pm: [u32; 2],
    /// Suicide rates by sex and stage.
    pub suicide_ppm: [[u32; 4]; 2],
    /// Homicide rates by sex and stage.
    pub homicide_ppm: [[u32; 4]; 2],
    /// Annual infant abandonment rate.
    pub abandonment_ppm: u32,
    /// Annual deaths per million affected, by genetic cause and age stage.
    pub genetic_ppm: BTreeMap<String, [u32; 4]>,
    /// Satisfaction and hunger modifier curves, in per thousand.
    pub satisfaction: [[i32; 2]; 3],
    /// Necessities-met modifier curve for abandonment, in per thousand.
    pub hunger: [[i32; 2]; 3],
}
impl Default for SteadyRules {
    fn default() -> Self {
        Self {
            elder_age_ppm: 15_000,
            accident_ppm: [1500, 800, 300, 800],
            child_accident_sex_pm: [1250, 750],
            suicide_ppm: [[0, 5, 100, 150], [0, 5, 30, 50]],
            homicide_ppm: [[0, 50, 600, 200], [0, 50, 70, 50]],
            abandonment_ppm: 1000,
            genetic_ppm: BTreeMap::from([
                (
                    "cystic_fibrosis".into(),
                    [600_000, 300_000, 300_000, 300_000],
                ),
                ("haemophilia".into(), [50_000, 60_000, 40_000, 40_000]),
                ("haemochromatosis".into(), [0, 0, 100_000, 100_000]),
            ]),
            satisfaction: [[-100, 2000], [0, 1000], [100, 700]],
            hunger: [[0, 6000], [500, 3000], [1000, 1000]],
        }
    }
}
impl SteadyRules {
    /// Whether the authored curves and annual rates are valid.
    #[must_use]
    pub fn valid(&self) -> bool {
        let curve = |v: &[[i32; 2]; 3], first: i32, last: i32| {
            v[0][0] == first
                && v[2][0] == last
                && v.windows(2).all(|w| w[0][0] < w[1][0])
                && v.iter().all(|v| (0..=10_000).contains(&v[1]))
        };
        curve(&self.satisfaction, -100, 100)
            && curve(&self.hunger, 0, 1000)
            && self.elder_age_ppm <= 1_000_000
            && self.abandonment_ppm <= 1_000_000
            && self
                .accident_ppm
                .iter()
                .chain(self.suicide_ppm.iter().flatten())
                .chain(self.homicide_ppm.iter().flatten())
                .all(|rate| *rate <= 1_000_000)
            && self
                .child_accident_sex_pm
                .iter()
                .all(|factor| *factor <= 10_000)
            && self
                .genetic_ppm
                .iter()
                .all(|(id, rates)| !id.is_empty() && rates.iter().all(|rate| *rate <= 1_000_000))
            && ["cystic_fibrosis", "haemophilia", "haemochromatosis"]
                .iter()
                .all(|id| self.genetic_ppm.contains_key(*id))
    }
    /// Annual rate in parts per million, retaining exact curve interpolation.
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "The cause, person and pop inputs determine the rate."
    )]
    pub fn annual_ppm(
        &self,
        cause: &str,
        sex: crate::population::Sex,
        stage: crate::population::Stage,
        share_millionths: i64,
        nutrition: &crate::weight::WeightRules,
        satisfaction: i16,
        necessities: u16,
    ) -> Option<ExactRatio> {
        use crate::population::{Sex, Stage};
        if !self.valid() || necessities > 1000 || !(-100..=100).contains(&satisfaction) {
            return None;
        }
        let si = usize::from(sex == Sex::Woman);
        let age = match stage {
            Stage::Infant => 0,
            Stage::Child => 1,
            Stage::Adult | Stage::Disabled => 2,
            Stage::Elder => 3,
        };
        let curve = |points: &[[i32; 2]; 3], x: i32| -> ExactRatio {
            if x <= points[0][0] {
                return ExactRatio::from_integer(points[0][1].into());
            }
            if x >= points[2][0] {
                return ExactRatio::from_integer(points[2][1].into());
            }
            let p = if x <= points[1][0] {
                &points[0..2]
            } else {
                &points[1..3]
            };
            ExactRatio::new(
                (i64::from(p[0][1]) * i64::from(p[1][0] - p[0][0])
                    + i64::from(x - p[0][0]) * i64::from(p[1][1] - p[0][1]))
                .into(),
                (p[1][0] - p[0][0]).into(),
            )
        };
        let n = |v: u32| ExactRatio::from(v);
        Some(match cause {
            "age" => n(if stage == Stage::Elder {
                self.elder_age_ppm
            } else {
                0
            }),
            "starvation" => {
                crate::weight::starvation_pm(nutrition, sex, stage, share_millionths)?
                    * BigInt::from(1000)
            }
            "accident" => {
                n(self.accident_ppm[age])
                    * if stage == Stage::Child {
                        ExactRatio::from_signed(i128::from(self.child_accident_sex_pm[si]), 1000)
                    } else {
                        n(1)
                    }
            }
            "suicide" => {
                n(self.suicide_ppm[si][age]) * curve(&self.satisfaction, i32::from(satisfaction))
                    / BigInt::from(1000)
            }
            "homicide" => {
                n(self.homicide_ppm[si][age]) * curve(&self.satisfaction, i32::from(satisfaction))
                    / BigInt::from(1000)
            }
            "abandonment" => {
                n(if stage == Stage::Infant {
                    self.abandonment_ppm
                } else {
                    0
                }) * curve(&self.hunger, i32::from(necessities))
                    / BigInt::from(1000)
            }
            _ => return None,
        })
    }
}

/// Convert an annual rate in parts per million and an eligible pool into the
/// exact number of millionths of a death expected in one day.
#[must_use]
pub fn steady_daily_millionths(annual_ppm: &ExactRatio, people: u64) -> Option<ExactRatio> {
    if annual_ppm < &ExactRatio::ZERO {
        return None;
    }
    Some(annual_ppm * BigInt::from(people) / BigInt::from(365))
}

/// Authored causes, in the order used to break equal-credit ties.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Causes {
    /// Stable ordered causes.
    pub cause: Vec<Cause>,
    /// Sex-specific annual work casualties by production method and job.
    #[serde(default)]
    pub work_risk: Vec<WorkRisk>,
}

/// Annual work death and disabling-injury rates in millionths, men then women.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WorkRisk {
    /// Production method, or empty for a building's own jobs.
    pub method: String,
    /// Job pool identifier.
    pub job: String,
    /// Annual deaths per million workers.
    pub death_ppm_year: [u32; 2],
    /// Annual disabling injuries per million workers.
    pub injury_ppm_year: [u32; 2],
}

/// A cause's stable id, category and relative weights by clock hour.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Cause {
    /// Shared character and population cause id.
    pub id: String,
    /// Cause category.
    pub category: String,
    /// Nonnegative relative weights for hours 00 through 23.
    pub hours: Vec<u32>,
}

/// Borrowed per-call index over [`Causes::work_risk`] preserving first-match semantics.
///
/// Built from an immutable `&Causes` for a single hourly pass so Rust's borrow checker prevents
/// any mutation while indexed, without persistent cache state on [`crate::Rules`].
pub struct WorkRiskIndex<'a> {
    by_method: std::collections::HashMap<&'a str, Vec<(&'a str, &'a WorkRisk)>>,
}

impl<'a> WorkRiskIndex<'a> {
    /// The index of a table of causes. For a method and a job that have two rows the first one counts.
    #[must_use]
    pub fn new(causes: &'a Causes) -> Self {
        let mut by_method: std::collections::HashMap<&'a str, Vec<(&'a str, &'a WorkRisk)>> =
            std::collections::HashMap::new();
        for row in &causes.work_risk {
            let entries = by_method.entry(row.method.as_str()).or_default();
            if !entries.iter().any(|(job, _)| *job == row.job.as_str()) {
                entries.push((row.job.as_str(), row));
            }
        }
        Self { by_method }
    }

    #[inline]
    #[must_use]
    pub(crate) fn get(&self, method: &str, job: &str) -> Option<&'a WorkRisk> {
        let entries = self.by_method.get(method)?;
        entries.iter().find(|(j, _)| *j == job).map(|&(_, row)| row)
    }
}

/// Pooled standing work-risk numerators for `[Sex::Man, Sex::Woman]` over `places`.
///
/// Since `places = sum(count_i) <= u64::MAX` and each `*_ppm_year <= u32::MAX`, every weighted
/// sum is bounded by `(2^64 - 1) * (2^32 - 1) < 2^96`, so `u128` accumulation is exact and
/// cannot overflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StandingWorkTotals {
    /// The places of work that the sums cover.
    pub places: u64,
    /// The sums for deaths, of men and of women.
    pub death: [u128; 2],
    /// The sums for injuries, of men and of women.
    pub injury: [u128; 2],
}

impl StandingWorkTotals {
    /// The yearly rates of death and of injury for one place of work, for men and for women.
    #[inline]
    #[must_use]
    pub fn into_rates(self) -> [(ExactRatio, ExactRatio); 2] {
        let denom = u128::from(self.places);
        [
            (
                ExactRatio::from_unsigned(self.death[0], denom),
                ExactRatio::from_unsigned(self.injury[0], denom),
            ),
            (
                ExactRatio::from_unsigned(self.death[1], denom),
                ExactRatio::from_unsigned(self.injury[1], denom),
            ),
        ]
    }
}

impl Causes {
    /// Parse and validate a cause table. Profiles are normalized when read.
    ///
    /// # Errors
    /// Rejects malformed tables, duplicate ids and invalid hourly profiles.
    pub fn parse(source: &str) -> Result<Self, String> {
        let table: Self = toml::from_str(source).map_err(|e| format!("{e}"))?;
        let mut ids = std::collections::BTreeSet::new();
        if table.cause.is_empty() {
            return Err("cause table is empty".into());
        }
        for cause in &table.cause {
            if cause.id.is_empty() || cause.category.is_empty() || !ids.insert(&cause.id) {
                return Err(format!("empty or duplicate cause: {}", cause.id));
            }
            if cause.hours.len() != 24 || cause.hours.iter().all(|weight| *weight == 0) {
                return Err(format!("invalid hourly profile: {}", cause.id));
            }
        }
        let mut jobs = std::collections::BTreeSet::new();
        for row in &table.work_risk {
            if row.job.is_empty()
                || !jobs.insert((&row.method, &row.job))
                || row
                    .death_ppm_year
                    .iter()
                    .chain(&row.injury_ppm_year)
                    .any(|&rate| rate > 1_000_000)
            {
                return Err(format!(
                    "invalid or duplicate work risk: {} / {}",
                    row.method, row.job
                ));
            }
        }
        Ok(table)
    }

    /// Pool a job's work casualty rates across active methods, weighted by their places.
    /// Returns none for missing rates, no active places, or inconsistent level dimensions.
    #[must_use]
    pub fn work_rate(
        &self,
        building: &crate::BuildingType,
        levels: &[u32],
        job: &str,
        sex: crate::population::Sex,
    ) -> Option<(ExactRatio, ExactRatio)> {
        self.pooled_rate(building, levels, |_, _| 0, job, sex)
    }

    /// [`Self::work_rate`] of a standing building, by the places of its working levels.
    #[must_use]
    pub fn standing_work_rate(
        &self,
        building: &crate::BuildingType,
        state: &crate::BuildingState,
        job: &str,
        sex: crate::population::Sex,
    ) -> Option<(ExactRatio, ExactRatio)> {
        let levels = if building.methods.is_empty() {
            vec![state.levels]
        } else {
            crate::working_method_levels(state).ok()?
        };
        let idle = |method, places| crate::idle_places(state, method, places);
        self.pooled_rate(building, &levels, idle, job, sex)
    }

    /// Single-pass standing work-risk sums for both sexes without intermediate `Vec`/`BigInt`
    /// allocations.
    #[must_use]
    pub fn standing_work_totals(
        &self,
        work_risk: Option<&WorkRiskIndex<'_>>,
        building: &crate::BuildingType,
        state: &crate::BuildingState,
        job: &str,
    ) -> Option<StandingWorkTotals> {
        let has_boat_held = state
            .level_records
            .iter()
            .any(|record| !record.paused && record.held_by_boat());
        let mut places = 0_u64;
        let mut death = [0_u128; 2];
        let mut injury = [0_u128; 2];

        let mut visit_method = |index: usize,
                                method: &str,
                                jobs: &[crate::ProductionJob],
                                level_count: u64|
         -> Option<()> {
            if level_count == 0 {
                return Some(());
            }
            for definition in jobs.iter().filter(|definition| definition.id == job) {
                let idle = if has_boat_held {
                    crate::idle_places(state, index, definition.places)
                } else {
                    0
                };
                let count = u64::from(definition.places)
                    .checked_mul(level_count)?
                    .checked_sub(idle)?;
                if count == 0 {
                    continue;
                }
                let risk = match work_risk {
                    Some(index) => index.get(method, job)?,
                    None => self
                        .work_risk
                        .iter()
                        .find(|row| row.method == method && row.job == job)?,
                };
                places = places.checked_add(count)?;
                let count128 = u128::from(count);
                for sex in 0..2 {
                    death[sex] += count128 * u128::from(risk.death_ppm_year[sex]);
                    injury[sex] += count128 * u128::from(risk.injury_ppm_year[sex]);
                }
            }
            Some(())
        };

        if building.methods.is_empty() {
            visit_method(0, "", &building.jobs, u64::from(state.levels))?;
        } else {
            let levels = crate::working_method_levels_cow(state).ok()?;
            if levels.len() != building.methods.len() {
                return None;
            }
            for (index, (method, &level_count)) in
                building.methods.iter().zip(levels.iter()).enumerate()
            {
                visit_method(
                    index,
                    method.id.as_str(),
                    &method.jobs,
                    u64::from(level_count),
                )?;
            }
        }
        if places == 0 {
            return None;
        }
        Some(StandingWorkTotals {
            places,
            death,
            injury,
        })
    }

    /// Single-pass standing work rates for `[Sex::Man, Sex::Woman]`.
    #[must_use]
    pub fn standing_work_rate_both(
        &self,
        work_risk: Option<&WorkRiskIndex<'_>>,
        building: &crate::BuildingType,
        state: &crate::BuildingState,
        job: &str,
    ) -> Option<[(ExactRatio, ExactRatio); 2]> {
        Some(
            self.standing_work_totals(work_risk, building, state, job)?
                .into_rates(),
        )
    }

    fn pooled_rate(
        &self,
        building: &crate::BuildingType,
        levels: &[u32],
        idle: impl Fn(usize, u16) -> u64,
        job: &str,
        sex: crate::population::Sex,
    ) -> Option<(ExactRatio, ExactRatio)> {
        if !building.methods.is_empty() && levels.len() != building.methods.len() {
            return None;
        }
        let sex_index = usize::from(sex == crate::population::Sex::Woman);
        let entries: Vec<(&str, &[crate::ProductionJob], u64)> = if building.methods.is_empty() {
            vec![(
                "",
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
                .map(|(method, &count)| {
                    (method.id.as_str(), method.jobs.as_slice(), u64::from(count))
                })
                .collect()
        };
        let mut places = 0_u64;
        let mut death = BigInt::from(0);
        let mut injury = BigInt::from(0);
        for (index, (method, jobs, levels)) in entries.into_iter().enumerate() {
            if levels == 0 {
                continue;
            }
            for definition in jobs.iter().filter(|definition| definition.id == job) {
                let count = u64::from(definition.places)
                    .checked_mul(levels)?
                    .checked_sub(idle(index, definition.places))?;
                if count == 0 {
                    continue;
                }
                let risk = self
                    .work_risk
                    .iter()
                    .find(|row| row.method == method && row.job == job)?;
                places = places.checked_add(count)?;
                death += BigInt::from(count) * risk.death_ppm_year[sex_index];
                injury += BigInt::from(count) * risk.injury_ppm_year[sex_index];
            }
        }
        if places == 0 {
            return None;
        }
        Some((
            ExactRatio::new(death, places.into()),
            ExactRatio::new(injury, places.into()),
        ))
    }
}

impl Cause {
    /// Exact share at a clock hour, or none for an hour outside 0..24.
    #[must_use]
    pub fn share(&self, hour: usize) -> Option<ExactRatio> {
        let weight = *self.hours.get(hour)?;
        let sum: u64 = self.hours.iter().map(|n| u64::from(*n)).sum();
        if sum == 0 {
            return None;
        }
        Some(ExactRatio::from_unsigned(
            u128::from(weight),
            u128::from(sum),
        ))
    }
}

#[cfg(test)]
mod tests;
