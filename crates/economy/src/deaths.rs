//! Hourly anonymous death credits.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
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
pub(crate) struct WorkRiskIndex<'a> {
    by_method: std::collections::HashMap<&'a str, Vec<(&'a str, &'a WorkRisk)>>,
}

impl<'a> WorkRiskIndex<'a> {
    #[must_use]
    pub(crate) fn new(causes: &'a Causes) -> Self {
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
pub(crate) struct StandingWorkTotals {
    pub(crate) places: u64,
    pub(crate) death: [u128; 2],
    pub(crate) injury: [u128; 2],
}

impl StandingWorkTotals {
    pub(crate) fn into_rates(self) -> [(ExactRatio, ExactRatio); 2] {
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
    pub(crate) fn standing_work_totals(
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
    pub(crate) fn standing_work_rate_both(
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

/// Demographic events in one calendar month.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DemographyMonth {
    /// Live births by sex.
    pub births: crate::SexCounts,
    /// Stillbirths by sex.
    pub stillbirths: crate::SexCounts,
    /// Mothers lost in childbirth.
    pub mothers_lost: u64,
    /// Deaths by cause and sex.
    pub deaths: BTreeMap<String, crate::SexCounts>,
}

impl Canonical for DemographyMonth {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.births.encode(out)?;
        self.stillbirths.encode(out)?;
        self.mothers_lost.encode(out)?;
        self.deaths.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            births: crate::SexCounts::decode(input)?,
            stillbirths: crate::SexCounts::decode(input)?,
            mothers_lost: u64::decode(input)?,
            deaths: BTreeMap::decode(input)?,
        })
    }
}

/// Open month and up to twelve closed months, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DemographyCounters {
    /// The open month.
    pub current: DemographyMonth,
    /// The closed months, newest first.
    pub months: Vec<DemographyMonth>,
    /// Calendar month currently open, as year times twelve plus month.
    pub open_month: Option<u64>,
}

impl DemographyCounters {
    /// Open the calendar month before any events in it, rolling at most once.
    pub fn prepare_month(&mut self, year: u16, month: u8) {
        let next = u64::from(year) * 12 + u64::from(month);
        if self.open_month.is_some_and(|current| current != next) {
            self.roll();
        }
        self.open_month = Some(next);
    }
    /// Count one death by cause and sex, refusing overflow without mutation.
    pub fn death(&mut self, cause: &str, sex: crate::population::Sex) -> bool {
        let mut count = self.current.deaths.get(cause).cloned().unwrap_or_default();
        let value = match sex {
            crate::population::Sex::Woman => &mut count.women,
            crate::population::Sex::Man => &mut count.men,
        };
        let Some(next) = value.checked_add(1) else {
            return false;
        };
        *value = next;
        self.current.deaths.insert(cause.to_owned(), count);
        true
    }
    pub(crate) fn undo_death(&mut self, cause: &str, sex: crate::population::Sex) -> bool {
        let Some(count) = self.current.deaths.get_mut(cause) else {
            return false;
        };
        let value = match sex {
            crate::population::Sex::Woman => &mut count.women,
            crate::population::Sex::Man => &mut count.men,
        };
        let Some(next) = value.checked_sub(1) else {
            return false;
        };
        *value = next;
        if count.women == 0 && count.men == 0 {
            self.current.deaths.remove(cause);
        }
        true
    }
    /// Close the open month and discard the oldest month past twelve.
    pub fn roll(&mut self) {
        self.months.insert(0, std::mem::take(&mut self.current));
        self.months.truncate(12);
    }
}

impl Canonical for DemographyCounters {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.current.encode(out)?;
        self.months.encode(out)?;
        self.open_month.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let current = DemographyMonth::decode(input)?;
        let months = Vec::<DemographyMonth>::decode(input)?;
        let open_month = Option::<u64>::decode(input)?;
        if months.len() > 12 {
            return Err(CanonicalError::BadTag {
                ty: "demography months",
                tag: 0,
            });
        }
        Ok(Self {
            current,
            months,
            open_month,
        })
    }
}

/// Exact outstanding anonymous death credits for a cell, in millionths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ledger {
    carry: ExactRatio,
    credits: Vec<ExactRatio>,
}

/// Saved noon-to-noon expectations and lazy cause-credit progress for one cell.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DayPlanInner {
    ledger: Ledger,
    expected: Vec<ExactRatio>,
    /// The combined steady and disease accrual at each hour of the plan.
    hourly_totals: Vec<ExactRatio>,
    /// Number of hours already accrued to the combined carry.
    next_hour: u8,
    /// Number of hours already accrued to individual steady credits.
    credited_hours: u8,
}

/// Saved plan for one sex-and-stage cell, backed by copy-on-write [`std::sync::Arc`]
/// storage so read-only [`crate::PlaceState`] clones share the plan in O(1).
#[derive(Clone, PartialEq, Eq)]
pub struct DayPlan(std::sync::Arc<DayPlanInner>);

impl std::fmt::Debug for DayPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DayPlan")
            .field("ledger", &self.0.ledger)
            .field("expected", &self.0.expected)
            .field("hourly_totals", &self.0.hourly_totals)
            .field("next_hour", &self.0.next_hour)
            .field("credited_hours", &self.0.credited_hours)
            .finish()
    }
}

/// Saved plans for the ten sex-and-stage cells in stable population order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeathPlans {
    /// Plans for the cells; an empty slot has not yet been planned.
    pub cells: [Option<DayPlan>; 10],
}

impl Default for DeathPlans {
    fn default() -> Self {
        Self {
            cells: std::array::from_fn(|_| None),
        }
    }
}

impl DeathPlans {
    /// Index cells by stage from infant to elder, men before women.
    #[must_use]
    pub const fn index(sex: crate::population::Sex, stage: crate::population::Stage) -> usize {
        let stage = match stage {
            crate::population::Stage::Infant => 0,
            crate::population::Stage::Child => 1,
            crate::population::Stage::Adult => 2,
            crate::population::Stage::Disabled => 3,
            crate::population::Stage::Elder => 4,
        };
        stage * 2
            + match sex {
                crate::population::Sex::Man => 0,
                crate::population::Sex::Woman => 1,
            }
    }
}

impl Canonical for DeathPlans {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        for plan in &self.cells {
            plan.encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let mut cells = std::array::from_fn(|_| None);
        for plan in &mut cells {
            *plan = Option::decode(input)?;
        }
        Ok(Self { cells })
    }
}

impl DayPlan {
    /// The fixed noon expectations in millionths, in cause-table order.
    /// Named characters read infectious odds from these values without debiting them.
    #[must_use]
    pub fn expected(&self) -> &[ExactRatio] {
        &self.0.expected
    }

    /// Start a plan using cause expectations in millionths and stable table order.
    #[must_use]
    pub fn new(ledger: Ledger, expected: Vec<ExactRatio>, causes: &Causes) -> Option<Self> {
        if expected.len() != ledger.credits.len() || expected.iter().any(|n| n < &ExactRatio::ZERO)
        {
            return None;
        }
        let hourly_totals = Self::hourly_totals(&expected, causes)?;
        Some(Self(std::sync::Arc::new(DayPlanInner {
            ledger,
            expected,
            hourly_totals,
            next_hour: 0,
            credited_hours: 0,
        })))
    }

    fn hourly_totals(expected: &[ExactRatio], causes: &Causes) -> Option<Vec<ExactRatio>> {
        if causes.cause.len() != expected.len()
            || causes
                .cause
                .iter()
                .any(|c| c.hours.len() < 24 || c.hours.iter().all(|&n| n == 0))
        {
            return None;
        }
        // Most causes are absent in a given cell. Their exact contribution is
        // zero in every hour, so avoid constructing 24 rational products each.
        let present: Vec<_> = causes
            .cause
            .iter()
            .zip(expected)
            .filter(|(_, amount)| !amount.is_zero())
            .collect();
        let mut totals: Vec<ExactRatio> = Vec::with_capacity(24);
        for k in 0..24 {
            let hour = (k + 12) % 24;
            if let Some(previous) = (0..k).find(|&j| {
                let other = (j + 12) % 24;
                present
                    .iter()
                    .all(|(cause, _)| cause.hours[hour] == cause.hours[other])
            }) {
                totals.push(totals[previous].clone());
            } else {
                totals.push(
                    present
                        .iter()
                        .map(|(cause, amount)| cause.share(hour).map(|share| *amount * share))
                        .sum::<Option<ExactRatio>>()?,
                );
            }
        }
        Some(totals)
    }

    /// Verify the saved hourly totals against the current cause table.
    #[must_use]
    pub fn valid_for(&self, causes: &Causes) -> bool {
        Self::hourly_totals(&self.0.expected, causes)
            .is_some_and(|totals| totals == self.0.hourly_totals)
    }

    /// Accrue the next plan hour and any separately computed cold expectation.
    /// Returns false without mutation for a mismatched table or invalid input.
    pub fn hour(&mut self, causes: &Causes, cold_index: usize, cold: &ExactRatio) -> bool {
        if self.0.next_hour >= 24
            || causes.cause.len() != self.0.expected.len()
            || cold_index >= self.0.expected.len()
            || causes.cause[cold_index].id != "cold"
            || self.0.expected[cold_index] != ExactRatio::ZERO
            || cold < &ExactRatio::ZERO
        {
            return false;
        }
        let inner = std::sync::Arc::make_mut(&mut self.0);
        inner.ledger.carry += &inner.hourly_totals[usize::from(inner.next_hour)];
        inner.ledger.carry += cold;
        inner.ledger.credits[cold_index] += cold;
        inner.next_hour += 1;
        true
    }

    /// Computes the scalar updates of a quiet [`Self::hour`] without cloning `expected`,
    /// `hourly_totals`, or the remaining cause credits.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn preview_hour(
        &self,
        causes: &Causes,
        cold_index: usize,
        cold: &ExactRatio,
    ) -> Option<(ExactRatio, Option<ExactRatio>, u8)> {
        if cold_index >= causes.cause.len() || causes.cause[cold_index].id != "cold" {
            return None;
        }
        self.preview_hour_validated(causes.cause.len(), cold_index, cold)
    }

    /// Computes the scalar updates of a quiet [`Self::hour`] when the caller has already verified
    /// that `cold_index < causes_len` names `"cold"`.
    #[must_use]
    pub(crate) fn preview_hour_validated(
        &self,
        causes_len: usize,
        cold_index: usize,
        cold: &ExactRatio,
    ) -> Option<(ExactRatio, Option<ExactRatio>, u8)> {
        if self.0.next_hour >= 24
            || causes_len != self.0.expected.len()
            || cold_index >= self.0.expected.len()
            || self.0.expected[cold_index] != ExactRatio::ZERO
            || cold < &ExactRatio::ZERO
        {
            return None;
        }
        let hourly = &self.0.hourly_totals[usize::from(self.0.next_hour)];
        let mut carry = if hourly.is_zero() {
            self.0.ledger.carry.clone()
        } else {
            &self.0.ledger.carry + hourly
        };
        let cold_credit = if cold.is_zero() {
            None
        } else {
            carry += cold;
            Some(&self.0.ledger.credits[cold_index] + cold)
        };
        Some((carry, cold_credit, self.0.next_hour + 1))
    }

    /// Applies the scalar updates produced by [`Self::preview_hour`].
    pub(crate) fn apply_preview(
        &mut self,
        cold_index: usize,
        carry: ExactRatio,
        cold_credit: Option<ExactRatio>,
        next_hour: u8,
    ) {
        let inner = std::sync::Arc::make_mut(&mut self.0);
        inner.ledger.carry = carry;
        if let Some(cold_credit) = cold_credit {
            inner.ledger.credits[cold_index] = cold_credit;
        }
        inner.next_hour = next_hour;
    }

    fn compute_credit_additions(inner: &DayPlanInner, causes: &Causes) -> Option<CreditAdditions> {
        if causes.cause.len() != inner.expected.len() {
            return None;
        }
        // A complete, normalized day credits each cause by its exact daily
        // expectation. This also avoids repeatedly reducing 24 fractions.
        if inner.credited_hours == 0
            && inner.next_hour == 24
            && causes
                .cause
                .iter()
                .all(|c| c.hours.len() == 24 && c.hours.iter().any(|&v| v != 0))
        {
            return Some(CreditAdditions::FullExpected);
        }
        let mut additions = vec![ExactRatio::ZERO; inner.expected.len()];
        for k in inner.credited_hours..inner.next_hour {
            let clock_hour = (usize::from(k) + 12) % 24;
            for (i, cause) in causes.cause.iter().enumerate() {
                if inner.expected[i].is_zero() {
                    if cause.hours.get(clock_hour).is_none() || cause.hours.iter().all(|&v| v == 0)
                    {
                        return None;
                    }
                    continue;
                }
                let share = cause.share(clock_hour)?;
                additions[i] += &inner.expected[i] * share;
            }
        }
        Some(CreditAdditions::Delta(additions))
    }

    fn apply_credit_additions(inner: &mut DayPlanInner, update: CreditAdditions) {
        match update {
            CreditAdditions::FullExpected => {
                for (credit, amount) in inner.ledger.credits.iter_mut().zip(&inner.expected) {
                    *credit += amount;
                }
            }
            CreditAdditions::Delta(additions) => {
                for (credit, addition) in inner.ledger.credits.iter_mut().zip(additions) {
                    *credit += addition;
                }
            }
        }
        inner.credited_hours = inner.next_hour;
    }

    #[cfg(test)]
    fn bring_credits_current(&mut self, causes: &Causes) -> bool {
        let Some(update) = Self::compute_credit_additions(&self.0, causes) else {
            return false;
        };
        Self::apply_credit_additions(std::sync::Arc::make_mut(&mut self.0), update);
        true
    }

    /// Take one due death after updating its cause credits, or leave it due.
    pub fn take(&mut self, causes: &Causes, eligible: &[bool]) -> Option<usize> {
        if self.0.ledger.carry < ExactRatio::from(1_000_000)
            || eligible.len() != self.0.expected.len()
        {
            return None;
        }
        let update = Self::compute_credit_additions(&self.0, causes)?;
        if self.0.credited_hours == self.0.next_hour
            && !self
                .0
                .ledger
                .credits
                .iter()
                .zip(eligible)
                .any(|(credit, &ok)| ok && credit > &ExactRatio::ZERO)
        {
            return None;
        }
        let inner = std::sync::Arc::make_mut(&mut self.0);
        Self::apply_credit_additions(inner, update);
        inner.ledger.take(eligible)
    }

    /// Close all 24 hours and cap credits to live pools at noon.
    #[must_use]
    pub fn finish(self, causes: &Causes, eligible_counts: &[u64]) -> Option<Ledger> {
        if self.0.next_hour != 24 || eligible_counts.len() != self.0.ledger.credits.len() {
            return None;
        }
        let update = Self::compute_credit_additions(&self.0, causes)?;
        let mut inner = std::sync::Arc::unwrap_or_clone(self.0);
        Self::apply_credit_additions(&mut inner, update);
        if !inner.ledger.cap_at_noon(eligible_counts) {
            return None;
        }
        Some(inner.ledger)
    }
}

enum CreditAdditions {
    FullExpected,
    Delta(Vec<ExactRatio>),
}

impl Canonical for DayPlan {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.0.ledger.encode(out)?;
        encode_length(self.0.expected.len(), out)?;
        for amount in &self.0.expected {
            crate::population::encode_signed(amount, out)?;
        }
        for total in &self.0.hourly_totals {
            crate::population::encode_signed(total, out)?;
        }
        self.0.next_hour.encode(out)?;
        self.0.credited_hours.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let ledger = Ledger::decode(input)?;
        let count = input.length()?;
        let mut expected = Vec::with_capacity(count);
        for _ in 0..count {
            expected.push(crate::population::decode_signed(input)?);
        }
        let mut hourly_totals = Vec::with_capacity(24);
        for _ in 0..24 {
            hourly_totals.push(crate::population::decode_signed(input)?);
        }
        let next_hour = u8::decode(input)?;
        let credited_hours = u8::decode(input)?;
        if count != ledger.credits.len()
            || next_hour > 24
            || credited_hours > next_hour
            || expected.iter().any(|n| n < &ExactRatio::ZERO)
            || hourly_totals.iter().any(|n| n < &ExactRatio::ZERO)
        {
            return Err(CanonicalError::BadTag {
                ty: "death day plan",
                tag: next_hour,
            });
        }
        Ok(Self(std::sync::Arc::new(DayPlanInner {
            ledger,
            expected,
            hourly_totals,
            next_hour,
            credited_hours,
        })))
    }
}

impl Canonical for Ledger {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        crate::population::encode_signed(&self.carry, out)?;
        encode_length(self.credits.len(), out)?;
        for credit in &self.credits {
            crate::population::encode_signed(credit, out)?;
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let carry = crate::population::decode_signed(input)?;
        if carry < ExactRatio::ZERO {
            return Err(CanonicalError::BadTag {
                ty: "death carry",
                tag: 0,
            });
        }
        let count = input.length()?;
        let mut credits = Vec::with_capacity(count);
        for _ in 0..count {
            credits.push(crate::population::decode_signed(input)?);
        }
        Ok(Self { carry, credits })
    }
}

impl Ledger {
    /// Create a ledger with causes in their stable table order.
    #[must_use]
    pub fn new(causes: usize) -> Self {
        Self {
            carry: ExactRatio::ZERO,
            credits: vec![ExactRatio::ZERO; causes],
        }
    }

    /// Accrue exact millionths for each cause. A mismatched list is refused.
    pub fn accrue(&mut self, amounts: &[ExactRatio]) -> bool {
        if amounts.len() != self.credits.len() || amounts.iter().any(|n| n < &ExactRatio::ZERO) {
            return false;
        }
        for (credit, amount) in self.credits.iter_mut().zip(amounts) {
            *credit += amount;
            self.carry += amount;
        }
        true
    }

    /// Select and debit one eligible cause, or leave the due credit in place.
    pub fn take(&mut self, eligible: &[bool]) -> Option<usize> {
        if eligible.len() != self.credits.len() || self.carry < ExactRatio::from(1_000_000) {
            return None;
        }
        let selected = eligible
            .iter()
            .enumerate()
            .filter(|(i, allowed)| **allowed && self.credits[*i] > ExactRatio::ZERO)
            .max_by(|(a, _), (b, _)| {
                self.credits[*a]
                    .cmp(&self.credits[*b])
                    .then_with(|| b.cmp(a))
            })?
            .0;
        self.credits[selected] -= BigInt::from(1_000_000);
        self.carry -= BigInt::from(1_000_000);
        Some(selected)
    }

    /// Cap positive credits to live eligible pools, preserving negative debts.
    pub fn cap_at_noon(&mut self, eligible_counts: &[u64]) -> bool {
        if eligible_counts.len() != self.credits.len() {
            return false;
        }
        for (credit, &count) in self.credits.iter_mut().zip(eligible_counts) {
            let limit = ExactRatio::from_integer(BigInt::from(count) * 1_000_000);
            if *credit > limit {
                *credit = limit;
            }
        }
        let total: ExactRatio = self.credits.iter().cloned().sum();
        self.carry = self.carry.clone().min(total.max(ExactRatio::ZERO));
        true
    }
}

#[cfg(test)]
mod tests;
