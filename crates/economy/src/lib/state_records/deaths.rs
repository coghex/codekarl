//! The saved plans of deaths of a pop, and its counters of births and deaths.

use crate::core_errors::DataError;
use crate::deaths::Causes;
use crate::economy_state::PlaceState;
use crate::rules_data::missing_data;
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use num_bigint::BigInt;
use std::collections::BTreeMap;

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
    #[inline]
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
    pub(crate) carry: ExactRatio,
    pub(crate) credits: Vec<ExactRatio>,
}

/// Saved noon-to-noon expectations and lazy cause-credit progress for one cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DayPlanInner {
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
pub struct DayPlan(pub(crate) std::sync::Arc<DayPlanInner>);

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

    pub(crate) fn hourly_totals(
        expected: &[ExactRatio],
        causes: &Causes,
    ) -> Option<Vec<ExactRatio>> {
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
    #[cfg(any(test, feature = "test-fixtures"))]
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
    pub fn preview_hour_validated(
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

    /// Applies the scalar updates produced by `preview_hour`.
    #[inline]
    pub fn apply_preview(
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
    pub(crate) fn bring_credits_current(&mut self, causes: &Causes) -> bool {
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

pub(crate) enum CreditAdditions {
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

/// The error of a record of deaths that does not fit the place.
#[must_use]
pub fn fail() -> DataError {
    missing_data(
        "death.remove".into(),
        "inconsistent home census or selected membership",
    )
}

/// What a pop was owed for work when it died out, kept so that a staged death can put it back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LapsedWork {
    /// Building index with the arrears, the current claim and the worth drawn that it held.
    claims: Vec<(usize, [Option<u64>; 3])>,
    /// Worked-day rows, by building, pop slot and job.
    worked_days: Vec<((u32, u32, String), u64)>,
    /// The part of a load of night soil that no one is left to finish (CK-875).
    night_soil_kcal: u64,
}

/// What a building owes for work and what has been drawn of it (CK-796), by pop slot.
pub(crate) fn claims_of(building: &mut crate::BuildingState) -> [&mut BTreeMap<u32, u64>; 3] {
    [
        &mut building.wage_arrears,
        &mut building.wage_current,
        &mut building.workers_part.drawn,
    ]
}

impl LapsedWork {
    /// Remove everything a place owes for work to a pop that has died out. A claim or worked day left behind would make the next
    /// payday pay a pop with no people; the employers keep the goods instead.
    pub fn clear(place: &mut PlaceState, pop_index: usize) -> Self {
        let mut lapsed = Self::default();
        if let Some(pop) = place.pops.get_mut(pop_index) {
            lapsed.night_soil_kcal = std::mem::take(&mut pop.consumption.night_soil_kcal);
        }
        // Claims and worked days are keyed by `u32`, so a slot past it has none.
        let Ok(slot) = u32::try_from(pop_index) else {
            return lapsed;
        };
        for (index, building) in place.buildings.iter_mut().enumerate() {
            let claims = claims_of(building).map(|claims| claims.remove(&slot));
            if claims.iter().any(Option::is_some) {
                lapsed.claims.push((index, claims));
            }
        }
        place.trade.worked_days_millionths.retain(|key, days| {
            let kept = key.1 != slot;
            if !kept {
                lapsed.worked_days.push((key.clone(), *days));
            }
            kept
        });
        lapsed
    }

    /// Put back exactly what [`clear`](Self::clear) removed from the pop.
    pub(crate) fn restore(&self, place: &mut PlaceState, pop_index: usize) {
        if self.night_soil_kcal > 0
            && let Some(pop) = place.pops.get_mut(pop_index)
        {
            pop.consumption.night_soil_kcal = self.night_soil_kcal;
        }
        let Ok(slot) = u32::try_from(pop_index) else {
            return;
        };
        for (index, amounts) in &self.claims {
            if let Some(building) = place.buildings.get_mut(*index) {
                for (claims, amount) in claims_of(building).into_iter().zip(amounts) {
                    if let Some(amount) = amount {
                        claims.insert(slot, *amount);
                    }
                }
            }
        }
        place
            .trade
            .worked_days_millionths
            .extend(self.worked_days.iter().cloned());
    }
}

/// A cause's eligible condition membership.
#[derive(Clone, Copy, Debug)]
pub enum CausePool<'a> {
    /// An infectious condition and its exclusive state.
    Disease(&'a str, usize),
    /// A genetic or environmental condition and its exact affected state.
    Condition(&'a str, usize),
}
