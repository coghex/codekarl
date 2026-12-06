//! Hourly anonymous death credits.

use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use num_bigint::BigInt;
use num_rational::BigRational;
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
        weight: &crate::weight::Weight,
        nutrition: &crate::weight::WeightRules,
        satisfaction: i16,
        necessities: u16,
    ) -> Option<BigRational> {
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
        let curve = |points: &[[i32; 2]; 3], x: i32| -> BigRational {
            if x <= points[0][0] {
                return BigRational::from_integer(points[0][1].into());
            }
            if x >= points[2][0] {
                return BigRational::from_integer(points[2][1].into());
            }
            let p = if x <= points[1][0] {
                &points[0..2]
            } else {
                &points[1..3]
            };
            BigRational::new(
                (i64::from(p[0][1]) * i64::from(p[1][0] - p[0][0])
                    + i64::from(x - p[0][0]) * i64::from(p[1][1] - p[0][1]))
                .into(),
                (p[1][0] - p[0][0]).into(),
            )
        };
        let n = |v: u32| BigRational::from_integer(v.into());
        Some(match cause {
            "age" => n(if stage == Stage::Elder {
                self.elder_age_ppm
            } else {
                0
            }),
            "starvation" => weight.starvation_pm(nutrition, sex, stage)? * BigInt::from(1000),
            "accident" => {
                n(self.accident_ppm[age])
                    * if stage == Stage::Child {
                        BigRational::new(self.child_accident_sex_pm[si].into(), 1000.into())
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
pub fn steady_daily_millionths(annual_ppm: &BigRational, people: u64) -> Option<BigRational> {
    if annual_ppm < &BigRational::from_integer(0.into()) {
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
    ) -> Option<(BigRational, BigRational)> {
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
        for (method, jobs, levels) in entries {
            if levels == 0 {
                continue;
            }
            for definition in jobs.iter().filter(|definition| definition.id == job) {
                let count = u64::from(definition.places).checked_mul(levels)?;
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
            BigRational::new(death, places.into()),
            BigRational::new(injury, places.into()),
        ))
    }
}

impl Cause {
    /// Exact share at a clock hour, or none for an hour outside 0..24.
    #[must_use]
    pub fn share(&self, hour: usize) -> Option<BigRational> {
        let weight = *self.hours.get(hour)?;
        let sum: u64 = self.hours.iter().map(|n| u64::from(*n)).sum();
        if sum == 0 {
            return None;
        }
        let mut left = u64::from(weight);
        let mut right = sum;
        while right != 0 {
            (left, right) = (right, left % right);
        }
        Some(BigRational::new_raw(
            BigInt::from(u64::from(weight) / left),
            BigInt::from(sum / left),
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
    carry: BigRational,
    credits: Vec<BigRational>,
}

/// Saved noon-to-noon expectations and lazy cause-credit progress for one cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayPlan {
    ledger: Ledger,
    expected: Vec<BigRational>,
    /// The combined steady and disease accrual at each hour of the plan.
    hourly_totals: Vec<BigRational>,
    /// Number of hours already accrued to the combined carry.
    next_hour: u8,
    /// Number of hours already accrued to individual steady credits.
    credited_hours: u8,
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
    pub fn expected(&self) -> &[BigRational] {
        &self.expected
    }

    /// Start a plan using cause expectations in millionths and stable table order.
    #[must_use]
    pub fn new(ledger: Ledger, expected: Vec<BigRational>, causes: &Causes) -> Option<Self> {
        if expected.len() != ledger.credits.len()
            || expected
                .iter()
                .any(|n| n < &BigRational::from_integer(0.into()))
        {
            return None;
        }
        let hourly_totals = Self::hourly_totals(&expected, causes)?;
        Some(Self {
            ledger,
            expected,
            hourly_totals,
            next_hour: 0,
            credited_hours: 0,
        })
    }

    fn hourly_totals(expected: &[BigRational], causes: &Causes) -> Option<Vec<BigRational>> {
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
            .filter(|(_, amount)| amount.numer().sign() != num_bigint::Sign::NoSign)
            .collect();
        let mut totals: Vec<BigRational> = Vec::with_capacity(24);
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
                        .sum::<Option<BigRational>>()?,
                );
            }
        }
        Some(totals)
    }

    /// Verify the saved hourly totals against the current cause table.
    #[must_use]
    pub fn valid_for(&self, causes: &Causes) -> bool {
        Self::hourly_totals(&self.expected, causes)
            .is_some_and(|totals| totals == self.hourly_totals)
    }

    /// Accrue the next plan hour and any separately computed cold expectation.
    /// Returns false without mutation for a mismatched table or invalid input.
    pub fn hour(&mut self, causes: &Causes, cold_index: usize, cold: &BigRational) -> bool {
        if self.next_hour >= 24
            || causes.cause.len() != self.expected.len()
            || cold_index >= self.expected.len()
            || causes.cause[cold_index].id != "cold"
            || self.expected[cold_index] != BigRational::from_integer(0.into())
            || cold < &BigRational::from_integer(0.into())
        {
            return false;
        }
        self.ledger.carry += &self.hourly_totals[usize::from(self.next_hour)];
        self.ledger.carry += cold;
        self.ledger.credits[cold_index] += cold;
        self.next_hour += 1;
        true
    }

    fn bring_credits_current(&mut self, causes: &Causes) -> bool {
        if causes.cause.len() != self.expected.len() {
            return false;
        }
        // A complete, normalized day credits each cause by its exact daily
        // expectation. This also avoids repeatedly reducing 24 fractions.
        if self.credited_hours == 0
            && self.next_hour == 24
            && causes
                .cause
                .iter()
                .all(|c| c.hours.len() == 24 && c.hours.iter().any(|&v| v != 0))
        {
            for (credit, amount) in self.ledger.credits.iter_mut().zip(&self.expected) {
                *credit += amount;
            }
            self.credited_hours = self.next_hour;
            return true;
        }
        let mut additions = vec![BigRational::from_integer(0.into()); self.expected.len()];
        for k in self.credited_hours..self.next_hour {
            let clock_hour = (usize::from(k) + 12) % 24;
            for (i, cause) in causes.cause.iter().enumerate() {
                if self.expected[i].numer().sign() == num_bigint::Sign::NoSign {
                    if cause.hours.get(clock_hour).is_none() || cause.hours.iter().all(|&v| v == 0)
                    {
                        return false;
                    }
                    continue;
                }
                let Some(share) = cause.share(clock_hour) else {
                    return false;
                };
                additions[i] += &self.expected[i] * share;
            }
        }
        for (credit, addition) in self.ledger.credits.iter_mut().zip(additions) {
            *credit += addition;
        }
        self.credited_hours = self.next_hour;
        true
    }

    /// Take one due death after updating its cause credits, or leave it due.
    pub fn take(&mut self, causes: &Causes, eligible: &[bool]) -> Option<usize> {
        if self.ledger.carry < BigRational::from_integer(1_000_000.into())
            || eligible.len() != self.expected.len()
            || !self.bring_credits_current(causes)
        {
            return None;
        }
        self.ledger.take(eligible)
    }

    /// Close all 24 hours and cap credits to live pools at noon.
    #[must_use]
    pub fn finish(mut self, causes: &Causes, eligible_counts: &[u64]) -> Option<Ledger> {
        if self.next_hour != 24
            || !self.bring_credits_current(causes)
            || !self.ledger.cap_at_noon(eligible_counts)
        {
            return None;
        }
        Some(self.ledger)
    }
}

impl Canonical for DayPlan {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.ledger.encode(out)?;
        encode_length(self.expected.len(), out)?;
        for amount in &self.expected {
            crate::population::encode_signed(amount, out)?;
        }
        for total in &self.hourly_totals {
            crate::population::encode_signed(total, out)?;
        }
        self.next_hour.encode(out)?;
        self.credited_hours.encode(out)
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
            || expected
                .iter()
                .any(|n| n < &BigRational::from_integer(0.into()))
            || hourly_totals
                .iter()
                .any(|n| n < &BigRational::from_integer(0.into()))
        {
            return Err(CanonicalError::BadTag {
                ty: "death day plan",
                tag: next_hour,
            });
        }
        Ok(Self {
            ledger,
            expected,
            hourly_totals,
            next_hour,
            credited_hours,
        })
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
        if carry < BigRational::from_integer(0.into()) {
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
            carry: BigRational::from_integer(0.into()),
            credits: vec![BigRational::from_integer(0.into()); causes],
        }
    }

    /// Accrue exact millionths for each cause. A mismatched list is refused.
    pub fn accrue(&mut self, amounts: &[BigRational]) -> bool {
        if amounts.len() != self.credits.len()
            || amounts
                .iter()
                .any(|n| n < &BigRational::from_integer(0.into()))
        {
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
        if eligible.len() != self.credits.len()
            || self.carry < BigRational::from_integer(1_000_000.into())
        {
            return None;
        }
        let selected = eligible
            .iter()
            .enumerate()
            .filter(|(i, allowed)| {
                **allowed && self.credits[*i] > BigRational::from_integer(0.into())
            })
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
            let limit = BigRational::from_integer(BigInt::from(count) * 1_000_000);
            if *credit > limit {
                *credit = limit;
            }
        }
        let total: BigRational = self.credits.iter().cloned().sum();
        self.carry = self
            .carry
            .clone()
            .min(total.max(BigRational::from_integer(0.into())));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_hourly_profiles_match_independent_original_sums() {
        let mut causes = Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
        for mode in 0..4 {
            if mode == 1 {
                for cause in &mut causes.cause {
                    cause.hours.fill(1);
                }
            } else if mode == 2 {
                causes.cause[0].hours[5] = 7;
            } else if mode == 3 {
                causes.cause[0].hours.push(3);
            }
            let expected: Vec<_> = causes
                .cause
                .iter()
                .enumerate()
                .map(|(i, _)| match i % 4 {
                    0 => BigRational::new_raw(0.into(), 7.into()),
                    1 => BigRational::new_raw(2.into(), 4.into()),
                    2 => BigRational::new((-3).into(), 7.into()),
                    _ => BigRational::new((BigInt::from(1_u8) << 150) + 1, 9.into()),
                })
                .collect();
            let actual = DayPlan::hourly_totals(&expected, &causes).unwrap();
            for (k, total) in actual.iter().enumerate() {
                let original: BigRational = causes
                    .cause
                    .iter()
                    .zip(&expected)
                    .filter(|(_, amount)| amount.numer().sign() != num_bigint::Sign::NoSign)
                    .map(|(cause, amount)| amount * cause.share((k + 12) % 24).unwrap())
                    .sum();
                assert_eq!(
                    (total.numer(), total.denom()),
                    (original.numer(), original.denom()),
                    "mode={mode} hour={k}"
                );
            }
        }
        causes.cause[0].hours.fill(0);
        assert!(
            DayPlan::hourly_totals(
                &vec![BigRational::from_integer(0.into()); causes.cause.len()],
                &causes
            )
            .is_none()
        );
    }

    #[test]
    fn hourly_cause_share_matches_the_original_exact_reduction() {
        let mut profiles = vec![vec![], vec![0; 24], vec![1; 24], vec![u32::MAX; 24]];
        profiles.push(vec![0, 1, 2, u32::MAX, 17, 17, 240]);
        let mut seed = 42_u32;
        for _ in 0..64 {
            let profile = (0..24)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    seed
                })
                .collect();
            profiles.push(profile);
        }
        for hours in profiles {
            let cause = Cause {
                id: "test".into(),
                category: "test".into(),
                hours,
            };
            let sum: u64 = cause.hours.iter().map(|weight| u64::from(*weight)).sum();
            for hour in 0..=25 {
                let reference = cause.hours.get(hour).and_then(|weight| {
                    (sum != 0).then(|| BigRational::new(BigInt::from(*weight), BigInt::from(sum)))
                });
                let actual = cause.share(hour);
                assert_eq!(actual, reference, "hour={hour} profile={:?}", cause.hours);
                if let (Some(actual), Some(reference)) = (actual, reference) {
                    assert_eq!(
                        (actual.numer(), actual.denom()),
                        (reference.numer(), reference.denom())
                    );
                }
            }
        }
    }

    #[test]
    fn steady_death_rates_use_age_sex_weight_and_curves() {
        use crate::population::{Sex, Stage};
        let q = |n: i64, d: i64| BigRational::new(n.into(), d.into());
        let rules = SteadyRules::default();
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
        assert_eq!(crate::Rules::load(path).unwrap().steady_deaths, rules);
        let mut invalid = rules.clone();
        invalid.hunger[1][0] = i32::MIN;
        assert!(!invalid.valid());
        let mut missing = rules.clone();
        missing.genetic_ppm.remove("haemophilia");
        assert!(!missing.valid());
        let weight = crate::weight::Weight::default();
        let nutrition = crate::weight::WeightRules::default();
        assert_eq!(
            rules.annual_ppm("age", Sex::Man, Stage::Elder, &weight, &nutrition, 0, 1000),
            Some(q(15_000, 1))
        );
        assert_eq!(
            steady_daily_millionths(&q(15_000, 1), 10),
            Some(q(30_000, 73))
        );
        assert_eq!(steady_daily_millionths(&q(-1, 1), 10), None);
        assert_eq!(
            rules.annual_ppm(
                "accident",
                Sex::Woman,
                Stage::Child,
                &weight,
                &nutrition,
                0,
                1000
            ),
            Some(q(600, 1))
        );
        assert_eq!(
            rules.annual_ppm(
                "homicide",
                Sex::Man,
                Stage::Adult,
                &weight,
                &nutrition,
                -100,
                1000
            ),
            Some(q(1200, 1))
        );
        assert_eq!(
            rules.annual_ppm(
                "abandonment",
                Sex::Man,
                Stage::Infant,
                &weight,
                &nutrition,
                0,
                500
            ),
            Some(q(3000, 1))
        );
        assert_eq!(
            rules.annual_ppm(
                "starvation",
                Sex::Man,
                Stage::Adult,
                &weight,
                &nutrition,
                0,
                1000
            ),
            Some(q(0, 1))
        );
    }

    #[test]
    fn dairy_and_salt_jobs_use_the_authored_risks_in_pools() {
        use crate::population::Sex;
        let q = |numerator: i64, denominator: i64| {
            BigRational::new(numerator.into(), denominator.into())
        };
        let rules = crate::Rules::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        let mut farm = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap()
            .clone();
        let original = farm
            .methods
            .iter()
            .position(|method| method.id == "mixed_farming")
            .unwrap();
        let mut dairy = farm.methods[original].clone();
        dairy.id = "butter_making".into();
        dairy.jobs[0].places = 1;
        farm.methods.push(dairy.clone());
        let mut cheese = dairy.clone();
        cheese.id = "cheese_making".into();
        farm.methods.push(cheese);
        dairy.jobs[0].id = "dairy_maid".into();
        dairy.id = "butter_making".into();
        farm.methods.push(dairy);
        let mut salt = farm.methods[original].clone();
        salt.id = "salt_boiling".into();
        salt.jobs[0].id = "salt_boilers".into();
        salt.jobs[0].places = 2;
        farm.methods.push(salt);
        let mut levels = vec![0; farm.methods.len()];
        levels[original] = 1;
        levels[farm.methods.len() - 4] = 1;
        assert_eq!(
            rules
                .causes
                .work_rate(&farm, &levels, "peasant_labour", Sex::Man)
                .unwrap()
                .0,
            q(10_300, 11)
        );
        levels.fill(0);
        levels[farm.methods.len() - 3] = 1;
        assert_eq!(
            rules
                .causes
                .work_rate(&farm, &levels, "peasant_labour", Sex::Man)
                .unwrap(),
            (q(300, 1), q(600, 1))
        );
        levels.fill(0);
        levels[farm.methods.len() - 2] = 1;
        assert_eq!(
            rules
                .causes
                .work_rate(&farm, &levels, "dairy_maid", Sex::Woman)
                .unwrap(),
            (q(300, 1), q(600, 1))
        );
        levels.fill(0);
        levels[farm.methods.len() - 1] = 1;
        assert_eq!(
            rules
                .causes
                .work_rate(&farm, &levels, "salt_boilers", Sex::Woman)
                .unwrap(),
            (q(500, 1), q(1000, 1))
        );
    }

    #[test]
    fn farm_animal_method_risks_pool_by_their_job_places() {
        use crate::population::Sex;
        let rules = crate::Rules::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        let farm = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let mut levels = vec![0; farm.methods.len()];
        for (method, count) in [
            ("mixed_farming", 1),
            ("cattle_herding", 1),
            ("butchering", 1),
            ("milking", 2),
            ("shearing", 1),
        ] {
            levels[farm
                .methods
                .iter()
                .position(|item| item.id == method)
                .unwrap()] = count;
        }
        // Ten crop places and four herding/butchering places at 1000/500, six dairy/shearing places at 300/300.
        assert_eq!(
            rules
                .causes
                .work_rate(farm, &levels, "peasant_labour", Sex::Man)
                .unwrap(),
            (
                BigRational::from_integer(790.into()),
                BigRational::from_integer(1580.into())
            )
        );
        assert_eq!(
            rules
                .causes
                .work_rate(farm, &levels, "peasant_labour", Sex::Woman)
                .unwrap(),
            (
                BigRational::from_integer(440.into()),
                BigRational::from_integer(880.into())
            )
        );
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "Each shipped method and both sexes are checked together."
    )]
    fn work_rates_are_authored_by_method_and_pooled_by_places() {
        use crate::population::Sex;
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
        let rules = crate::Rules::load(path).unwrap();
        let farm = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let mut levels = vec![0; farm.methods.len()];
        levels[0] = 1;
        levels[1] = 3;
        let men = rules
            .causes
            .work_rate(farm, &levels, "peasant_labour", Sex::Man)
            .unwrap();
        let women = rules
            .causes
            .work_rate(farm, &levels, "peasant_labour", Sex::Woman)
            .unwrap();
        assert_eq!(
            men,
            (
                BigRational::new(25_000.into(), 7.into()),
                BigRational::new(50_000.into(), 7.into())
            )
        );
        assert_eq!(
            women,
            (
                BigRational::from_integer(500.into()),
                BigRational::from_integer(1000.into())
            )
        );
        assert!(
            rules
                .causes
                .work_rate(
                    farm,
                    &vec![0; farm.methods.len()],
                    "peasant_labour",
                    Sex::Man
                )
                .is_none()
        );
        assert!(
            rules
                .causes
                .work_rate(farm, &[1], "peasant_labour", Sex::Man)
                .is_none()
        );
        for building in &rules.buildings {
            if building.methods.is_empty() {
                for job in &building.jobs {
                    assert!(
                        rules
                            .causes
                            .work_rate(building, &[1], &job.id, Sex::Man)
                            .is_some(),
                        "{} / {}",
                        building.id,
                        job.id
                    );
                    assert!(
                        rules
                            .causes
                            .work_rate(building, &[1], &job.id, Sex::Woman)
                            .is_some(),
                        "{} / {}",
                        building.id,
                        job.id
                    );
                }
            } else {
                for (index, method) in building.methods.iter().enumerate() {
                    let mut levels = vec![0; building.methods.len()];
                    levels[index] = 1;
                    for job in &method.jobs {
                        assert!(
                            rules
                                .causes
                                .work_rate(building, &levels, &job.id, Sex::Man)
                                .is_some(),
                            "{} / {}",
                            method.id,
                            job.id
                        );
                        assert!(
                            rules
                                .causes
                                .work_rate(building, &levels, &job.id, Sex::Woman)
                                .is_some(),
                            "{} / {}",
                            method.id,
                            job.id
                        );
                    }
                }
            }
        }
        let source = include_str!("../../../assets/game/causes.toml");
        let duplicate = format!(
            "{source}\n[[work_risk]]\nmethod = \"mixed_farming\"\njob = \"peasant_labour\"\ndeath_ppm_year = [1000, 500]\ninjury_ppm_year = [2000, 1000]\n"
        );
        assert!(Causes::parse(&duplicate).is_err());
    }

    #[test]
    fn noon_to_noon_plan_saves_lazy_credits_and_lands_in_the_correct_hour() {
        assert_eq!(
            DeathPlans::index(
                crate::population::Sex::Man,
                crate::population::Stage::Infant
            ),
            0
        );
        assert_eq!(
            DeathPlans::index(
                crate::population::Sex::Woman,
                crate::population::Stage::Elder
            ),
            9
        );
        let table = Causes {
            work_risk: vec![],
            cause: vec![
                Cause {
                    id: "age".into(),
                    category: "age".into(),
                    hours: vec![1; 24],
                },
                Cause {
                    id: "cold".into(),
                    category: "cold".into(),
                    hours: vec![1; 24],
                },
            ],
        };
        let mut plan = DayPlan::new(
            Ledger::new(2),
            vec![
                BigRational::from_integer(1_200_000.into()),
                BigRational::from_integer(0.into()),
            ],
            &table,
        )
        .unwrap();
        let zero = BigRational::from_integer(0.into());
        for _ in 0..12 {
            assert!(plan.hour(&table, 1, &zero));
            assert_eq!(plan.take(&table, &[true, true]), None);
        }
        let mut bytes = Vec::new();
        let mut plans = DeathPlans::default();
        plans.cells[3] = Some(plan);
        plans.encode(&mut bytes).unwrap();
        let mut restored = DeathPlans::decode(&mut Reader::new(&bytes)).unwrap();
        let mut plan = restored.cells[3].take().unwrap();
        assert!(plan.valid_for(&table));
        let mut changed_table = table.clone();
        changed_table.cause[0].hours[0] = 2;
        assert!(!plan.valid_for(&changed_table));
        for _ in 12..19 {
            assert!(plan.hour(&table, 1, &zero));
            assert_eq!(plan.take(&table, &[true, true]), None);
        }
        assert!(plan.hour(&table, 1, &zero));
        assert_eq!(plan.take(&table, &[true, true]), Some(0));
        for _ in 20..24 {
            assert!(plan.hour(&table, 1, &zero));
        }
        let ledger = plan.finish(&table, &[10, 10]).unwrap();
        assert_eq!(ledger.carry, BigRational::from_integer(200_000.into()));
        assert_eq!(ledger.credits[0], ledger.carry);
    }

    #[test]
    fn lazy_full_day_credits_match_each_hour_and_reject_invalid_zero_profiles() {
        let table = Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
        let mut expected = vec![BigRational::from_integer(0.into()); table.cause.len()];
        let age = table.cause.iter().position(|c| c.id == "age").unwrap();
        let cold = table.cause.iter().position(|c| c.id == "cold").unwrap();
        expected[age] = BigRational::new(2_500_001.into(), 3.into());
        let mut lazy = DayPlan::new(Ledger::new(expected.len()), expected.clone(), &table).unwrap();
        let mut eager = lazy.clone();
        let pressure = BigRational::new(3.into(), 7.into());
        for _ in 0..24 {
            assert!(lazy.hour(&table, cold, &pressure));
            assert!(eager.hour(&table, cold, &pressure));
            assert!(eager.bring_credits_current(&table));
        }
        let counts = vec![10; expected.len()];
        assert_eq!(lazy.finish(&table, &counts), eager.finish(&table, &counts));
        let mut invalid = table;
        invalid.cause[cold].hours.fill(0);
        assert!(DayPlan::new(Ledger::new(expected.len()), expected, &invalid).is_none());
    }

    #[test]
    fn hourly_cold_accrues_immediately_and_ineligible_cause_keeps_a_due_death() {
        let table = Causes {
            work_risk: vec![],
            cause: vec![Cause {
                id: "cold".into(),
                category: "cold".into(),
                hours: vec![1; 24],
            }],
        };
        let mut plan = DayPlan::new(
            Ledger::new(1),
            vec![BigRational::from_integer(0.into())],
            &table,
        )
        .unwrap();
        let before = plan.clone();
        assert!(!plan.hour(&table, 1, &BigRational::from_integer(0.into())));
        assert_eq!(plan, before);
        assert!(plan.hour(&table, 0, &BigRational::from_integer(1_000_000.into())));
        assert_eq!(plan.take(&table, &[false]), None);
        assert_eq!(plan.take(&table, &[true]), Some(0));
    }

    #[test]
    fn authored_profiles_sum_to_one_and_preserve_the_specified_shapes() {
        let table = Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
        assert_eq!(table.cause.len(), 27);
        assert!(table.cause.iter().any(|cause| cause.id == "scurvy"));
        for cause in &table.cause {
            let sum: BigRational = (0..24).map(|h| cause.share(h).unwrap()).sum();
            assert_eq!(sum, BigRational::from_integer(1.into()));
        }
        let get = |id: &str| table.cause.iter().find(|c| c.id == id).unwrap();
        let homicide = get("homicide");
        let evening: BigRational = (18..24)
            .chain(0..2)
            .map(|h| homicide.share(h).unwrap())
            .sum();
        assert_eq!(evening, BigRational::new(3.into(), 5.into()));
        let age = get("age");
        assert_eq!(
            age.share(0).unwrap() / age.share(6).unwrap(),
            BigRational::new(4.into(), 3.into())
        );
        assert_eq!(
            get("accident").share(5).unwrap(),
            BigRational::from_integer(0.into())
        );
    }

    #[test]
    fn invalid_profiles_and_duplicate_causes_are_rejected() {
        let valid = include_str!("../../../assets/game/causes.toml");
        assert!(Causes::parse(&valid.replacen("id = \"childbirth\"", "id = \"age\"", 1)).is_err());
        assert!(Causes::parse(&valid.replacen("hours = [12, 12", "hours = [12", 1)).is_err());
    }

    #[test]
    fn combined_credit_causes_a_death_to_the_largest_eligible_cause() {
        let mut ledger = Ledger::new(2);
        ledger.accrue(&[600_000, 600_000].map(|n| BigRational::from_integer(n.into())));
        assert_eq!(ledger.take(&[true, true]), Some(0));
        assert_eq!(ledger.take(&[true, true]), None);
    }

    #[test]
    fn no_eligible_positive_credit_keeps_the_death_due() {
        let mut ledger = Ledger::new(2);
        ledger.accrue(&[1_000_000, 0].map(|n| BigRational::from_integer(n.into())));
        assert_eq!(ledger.take(&[false, true]), None);
        assert_eq!(ledger.take(&[true, true]), Some(0));
    }

    #[test]
    fn noon_caps_positive_credit_to_the_live_pool() {
        let mut ledger = Ledger::new(1);
        ledger.accrue(&[BigRational::from_integer(1_000_000.into())]);
        assert!(ledger.cap_at_noon(&[0]));
        assert_eq!(ledger.take(&[true]), None);
    }

    #[test]
    fn ck457_signed_rollover_selects_the_other_cause_across_noon_and_reload() {
        let table = Causes {
            work_risk: vec![],
            cause: ["a", "b", "cold"]
                .into_iter()
                .map(|id| Cause {
                    id: id.into(),
                    category: id.into(),
                    hours: vec![1; 24],
                })
                .collect(),
        };
        let amounts = [700_000, 300_000, 0].map(|n| BigRational::from_integer(n.into()));
        let zero = BigRational::from_integer(0.into());
        let mut ledger = Ledger::new(3);
        for day in 0..2 {
            let mut plan = DayPlan::new(ledger, amounts.to_vec(), &table).unwrap();
            let mut selected = Vec::new();
            for _ in 0..24 {
                assert!(plan.hour(&table, 2, &zero));
                if let Some(cause) = plan.take(&table, &[true, true, true]) {
                    selected.push(cause);
                }
            }
            assert_eq!(selected, vec![day]);
            ledger = plan.finish(&table, &[10, 10, 10]).unwrap();
            ledger = Ledger::decode(&mut Reader::new(&ledger.to_bytes().unwrap())).unwrap();
        }
    }

    #[test]
    fn ck457_noon_profiles_use_clock_hours_across_midnight_and_reload() {
        let mut a = vec![0; 24];
        a[13] = 1;
        let mut b = vec![0; 24];
        b[18] = 1;
        let mut noon = vec![0; 24];
        noon[12] = 1;
        let mut after_midnight = vec![0; 24];
        after_midnight[1] = 1;
        let table = Causes {
            work_risk: vec![],
            cause: vec![
                Cause {
                    id: "a".into(),
                    category: "age".into(),
                    hours: a,
                },
                Cause {
                    id: "b".into(),
                    category: "age".into(),
                    hours: b,
                },
                Cause {
                    id: "cold".into(),
                    category: "cold".into(),
                    hours: vec![1; 24],
                },
                Cause {
                    id: "noon".into(),
                    category: "age".into(),
                    hours: noon,
                },
                Cause {
                    id: "night".into(),
                    category: "age".into(),
                    hours: after_midnight,
                },
            ],
        };
        let zero = BigRational::from_integer(0.into());
        let mut plan = DayPlan::new(
            Ledger::new(5),
            [1_000_000, 2_000_000, 0, 1_000_000, 1_000_000]
                .map(|n| BigRational::from_integer(n.into()))
                .to_vec(),
            &table,
        )
        .unwrap();
        for k in 0..24 {
            if k == 0 || k == 12 {
                plan = DayPlan::decode(&mut Reader::new(&plan.to_bytes().unwrap())).unwrap();
            }
            assert!(plan.hour(&table, 2, &zero));
            let mut selected = Vec::new();
            while let Some(cause) = plan.take(&table, &[true; 5]) {
                selected.push(cause);
            }
            assert_eq!(
                selected,
                match k {
                    0 => vec![3],
                    1 => vec![0],
                    6 => vec![1, 1],
                    13 => vec![4],
                    _ => vec![],
                },
                "plan hour {k}"
            );
        }
        assert!(plan.finish(&table, &[10; 5]).is_some());
    }

    #[test]
    fn ck457_noon_discards_carry_for_an_emptied_cold_pool() {
        let mut ledger = Ledger::new(2);
        assert!(ledger.accrue(&[
            BigRational::from_integer(0.into()),
            BigRational::from_integer(1_000_000.into())
        ]));
        assert!(ledger.cap_at_noon(&[10, 0]));
        assert!(ledger.accrue(&[
            BigRational::from_integer(500_000.into()),
            BigRational::from_integer(0.into())
        ]));
        assert_eq!(ledger.take(&[true, true]), None);
    }

    #[test]
    fn signed_credit_survives_save_and_reload() {
        use ck_sim::{Canonical, Reader};
        let mut ledger = Ledger::new(2);
        ledger.accrue(&[600_000, 600_000].map(|n| BigRational::from_integer(n.into())));
        assert_eq!(ledger.take(&[true, true]), Some(0));
        let mut bytes = Vec::new();
        ledger.encode(&mut bytes).unwrap();
        let mut input = Reader::new(&bytes);
        assert_eq!(Ledger::decode(&mut input).unwrap(), ledger);
    }

    #[test]
    fn repeated_accrual_distributes_deaths_to_each_cause() {
        let mut ledger = Ledger::new(2);
        let mut deaths = [0; 2];
        let amounts = [200_000, 300_000].map(|n| BigRational::from_integer(n.into()));
        for _ in 0..1000 {
            assert!(ledger.accrue(&amounts));
            while let Some(cause) = ledger.take(&[true, true]) {
                deaths[cause] += 1;
            }
        }
        assert_eq!(deaths, [200, 300]);
    }

    #[test]
    fn monthly_demography_keeps_twelve_closed_months_and_sexes() {
        let mut counters = DemographyCounters::default();
        assert!(counters.death("age", crate::population::Sex::Woman));
        counters.roll();
        assert_eq!(counters.months[0].deaths["age"].women, 1);
        let mut bytes = Vec::new();
        counters.encode(&mut bytes).unwrap();
        let mut input = Reader::new(&bytes);
        assert_eq!(DemographyCounters::decode(&mut input).unwrap(), counters);
        for _ in 0..12 {
            counters.roll();
        }
        assert_eq!(counters.months.len(), 12);
        assert!(counters.months.iter().all(|month| month.deaths.is_empty()));
    }

    #[test]
    fn first_day_events_stay_in_the_new_month_even_if_prepared_twice() {
        let mut counters = DemographyCounters::default();
        counters.prepare_month(768, 1);
        assert!(counters.death("age", crate::population::Sex::Woman));
        counters.prepare_month(768, 2);
        assert!(counters.death("age", crate::population::Sex::Man));
        counters.prepare_month(768, 2);
        assert_eq!(counters.months.len(), 1);
        assert_eq!(counters.months[0].deaths["age"].women, 1);
        assert_eq!(counters.current.deaths["age"].men, 1);
        let mut bytes = Vec::new();
        counters.encode(&mut bytes).unwrap();
        let mut restored = DemographyCounters::decode(&mut Reader::new(&bytes)).unwrap();
        restored.prepare_month(768, 2);
        assert_eq!(restored, counters);
    }
}
