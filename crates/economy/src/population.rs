//! Population counts by sex and life stage.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use num_bigint::BigInt;

/// The sex of a population cell or employment place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sex {
    /// Female.
    Woman,
    /// Male.
    Man,
}

/// A population life-stage cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Ages zero through five.
    Infant,
    /// Ages six through fourteen.
    Child,
    /// Able ages fifteen through fifty-nine.
    Adult,
    /// Disabled ages fifteen through fifty-nine.
    Disabled,
    /// Ages sixty and above.
    Elder,
}

/// A named person's population cell and childhood mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersonCell {
    /// Sex of the cell.
    pub sex: Sex,
    /// Life stage of the cell.
    pub stage: Stage,
    /// Whether an infant or child is marked to become disabled.
    pub childhood_mark: bool,
}

/// Determine a character's life-stage cell from their exact age and disability state.
#[must_use]
pub const fn stage_for_age(age: u32, disabled: bool) -> Stage {
    match age {
        0..=5 => Stage::Infant,
        6..=14 => Stage::Child,
        15..=59 if disabled => Stage::Disabled,
        15..=59 => Stage::Adult,
        _ => Stage::Elder,
    }
}

/// Whole job places allowed by a per-mille sex maximum.
#[inline]
#[must_use]
pub fn sex_capacity(places: u64, maximum: u16) -> Option<u64> {
    if maximum > 1000 {
        return None;
    }
    u64::try_from(u128::from(places) * u128::from(maximum) / 1000).ok()
}

/// Saved per-job target hiring carry, in per-mille.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HireCarry(u16);

impl HireCarry {
    /// Construct a valid saved carry in per-mille.
    #[must_use]
    pub const fn from_permille(value: u16) -> Option<Self> {
        if value < 1000 {
            Some(Self(value))
        } else {
            None
        }
    }
    /// The next called sex for a valid target, or `None` for an invalid target.
    #[must_use]
    pub fn called(&self, women_target: u16) -> Option<Sex> {
        if women_target > 1000 {
            return None;
        }
        Some(if u32::from(self.0) + u32::from(women_target) >= 1000 {
            Sex::Woman
        } else {
            Sex::Man
        })
    }

    /// Advance only for a hire of the called sex; return whether it advanced.
    pub fn hired(&mut self, women_target: u16, hired: Sex) -> bool {
        if self.called(women_target) != Some(hired) {
            return false;
        }
        self.0 = if hired == Sex::Woman {
            self.0 + women_target - 1000
        } else {
            self.0 + women_target
        };
        true
    }
}

impl Canonical for HireCarry {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.0.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let carry = u16::decode(input)?;
        if carry >= 1000 {
            return Err(CanonicalError::BadTag {
                ty: "hire carry",
                tag: 0,
            });
        }
        Ok(Self(carry))
    }
}

pub(crate) fn encode_signed(value: &ExactRatio, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
    let negative = value < &ExactRatio::ZERO;
    negative.encode(out)?;
    let magnitude = if negative {
        -value.clone()
    } else {
        value.clone()
    };
    crate::trade_data::expedition::encode_ratio(&magnitude, out)
}

pub(crate) fn decode_signed(input: &mut Reader<'_>) -> Result<ExactRatio, CanonicalError> {
    let negative = bool::decode(input)?;
    let magnitude = crate::trade_data::expedition::decode_ratio(input)?;
    if negative && magnitude == ExactRatio::ZERO {
        return Err(CanonicalError::BadTag {
            ty: "negative zero",
            tag: 0,
        });
    }
    Ok(if negative { -magnitude } else { magnitude })
}

/// One existing job's anonymous at-home occupants, in building and job order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmploymentJob {
    /// Stable building slot.
    pub building: u32,
    /// Job identifier.
    pub job: String,
    /// Anonymous workers of the selected sex at home.
    pub count: u64,
}

/// The employment state selected for one anonymous adult.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmploymentChoice {
    /// The person was unemployed.
    Unemployed,
    /// The person held this job.
    Job {
        /// Building slot.
        building: u32,
        /// Job identifier.
        job: String,
    },
}

/// Saved signed allocation carries for unemployment and every existing job of one sex.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmploymentAllocation {
    unemployed: ExactRatio,
    jobs: Vec<(u32, String, ExactRatio)>,
}

impl Default for EmploymentAllocation {
    fn default() -> Self {
        Self {
            unemployed: ExactRatio::ZERO,
            jobs: Vec::new(),
        }
    }
}

impl EmploymentAllocation {
    /// Remove a building slot, returning its saved job carries to unemployment
    /// and preserving the carries of every later building under its new slot.
    pub fn remove_building_slot(&mut self, removed: u32) {
        let mut retained = Vec::with_capacity(self.jobs.len());
        for (building, job, carry) in std::mem::take(&mut self.jobs) {
            if building == removed {
                self.unemployed += carry;
            } else {
                retained.push((building - u32::from(building > removed), job, carry));
            }
        }
        self.jobs = retained;
    }

    /// Retain carries for existing jobs, returning removed job carries to unemployment.
    /// Rejects duplicate or empty job identifiers without changing the allocation.
    pub fn reconcile(&mut self, jobs: &[EmploymentJob]) -> bool {
        let mut seen = std::collections::BTreeSet::new();
        if jobs
            .iter()
            .any(|job| job.job.is_empty() || !seen.insert((job.building, job.job.as_str())))
        {
            return false;
        }
        let mut old = self
            .jobs
            .iter()
            .map(|(building, job, carry)| ((*building, job.clone()), carry.clone()))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut next = Vec::with_capacity(jobs.len());
        for job in jobs {
            let carry = old
                .remove(&(job.building, job.job.clone()))
                .unwrap_or(ExactRatio::ZERO);
            next.push((job.building, job.job.clone(), carry));
        }
        for carry in old.into_values() {
            self.unemployed += carry;
        }
        self.jobs = next;
        true
    }

    /// Confirm a fixed employment state without advancing its allocation carries.
    /// Returns false without mutation if the selected state has no worker.
    pub fn take_fixed(
        &mut self,
        unemployed: u64,
        jobs: &[EmploymentJob],
        choice: &EmploymentChoice,
    ) -> bool {
        let available = match choice {
            EmploymentChoice::Unemployed => unemployed > 0,
            EmploymentChoice::Job { building, job } => jobs
                .iter()
                .any(|entry| entry.building == *building && entry.job == *job && entry.count > 0),
        };
        available && self.reconcile(jobs)
    }

    /// Select one at-home anonymous worker, ties unemployed then supplied job order.
    /// Returns none without mutation when the roster is invalid or empty.
    pub fn take(&mut self, unemployed: u64, jobs: &[EmploymentJob]) -> Option<EmploymentChoice> {
        let mut next = self.clone();
        if !next.reconcile(jobs) {
            return None;
        }
        let total = jobs
            .iter()
            .try_fold(unemployed, |sum, job| sum.checked_add(job.count))?;
        if total == 0 {
            return None;
        }
        next.unemployed += ExactRatio::from_signed(i128::from(unemployed), i128::from(total));
        for (credit, job) in next.jobs.iter_mut().zip(jobs) {
            credit.2 += ExactRatio::from_signed(i128::from(job.count), i128::from(total));
        }
        let mut selected: Option<Option<usize>> = (unemployed > 0).then_some(None);
        for (index, job) in jobs.iter().enumerate() {
            if job.count == 0 {
                continue;
            }
            let better = match selected {
                None => true,
                Some(None) => next.jobs[index].2 > next.unemployed,
                Some(Some(other)) => next.jobs[index].2 > next.jobs[other].2,
            };
            if better {
                selected = Some(Some(index));
            }
        }
        let choice = match selected? {
            None => {
                next.unemployed -= BigInt::from(1);
                EmploymentChoice::Unemployed
            }
            Some(index) => {
                next.jobs[index].2 -= BigInt::from(1);
                EmploymentChoice::Job {
                    building: jobs[index].building,
                    job: jobs[index].job.clone(),
                }
            }
        };
        *self = next;
        Some(choice)
    }
}

impl Canonical for EmploymentAllocation {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        encode_signed(&self.unemployed, out)?;
        encode_length(self.jobs.len(), out)?;
        for (building, job, carry) in &self.jobs {
            building.encode(out)?;
            job.encode(out)?;
            encode_signed(carry, out)?;
        }
        Ok(())
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let unemployed = decode_signed(input)?;
        let count = input.length()?;
        let mut jobs = Vec::with_capacity(count.min(input.remaining()));
        let mut seen = std::collections::BTreeSet::new();
        let mut sum = unemployed.clone();
        for _ in 0..count {
            let building = u32::decode(input)?;
            let job = String::decode(input)?;
            let carry = decode_signed(input)?;
            if job.is_empty() || !seen.insert((building, job.clone())) {
                return Err(CanonicalError::BadTag {
                    ty: "employment allocation",
                    tag: 0,
                });
            }
            sum += &carry;
            jobs.push((building, job, carry));
        }
        if sum != ExactRatio::ZERO {
            return Err(CanonicalError::BadTag {
                ty: "employment allocation total",
                tag: 0,
            });
        }
        Ok(Self { unemployed, jobs })
    }
}

/// Saved exact allocation carries for exclusive states of one condition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allocation {
    carries: Vec<ExactRatio>,
}

/// One condition's exclusive states for the people in a cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    counts: Vec<u64>,
    allocation: Allocation,
}

/// Independent exclusive conditions over the same anonymous people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Memberships {
    people: u64,
    conditions: Vec<Condition>,
}

impl Memberships {
    /// Number of people represented in this cell.
    #[must_use]
    pub const fn people(&self) -> u64 {
        self.people
    }

    /// Exclusive state counts for each condition in stable condition order.
    pub fn states(&self) -> impl Iterator<Item = &[u64]> {
        self.conditions
            .iter()
            .map(|condition| condition.counts.as_slice())
    }

    /// Insert another independent condition without changing the people in this cell.
    pub fn insert_condition(&mut self, index: usize, counts: Vec<u64>) -> bool {
        if index > self.conditions.len()
            || counts.is_empty()
            || counts
                .iter()
                .try_fold(0_u64, |sum, &count| sum.checked_add(count))
                != Some(self.people)
        {
            return false;
        }
        self.conditions.insert(index, Condition::new(counts));
        true
    }

    /// Create memberships if each condition accounts for every person exactly once.
    #[must_use]
    pub fn new(people: u64, states: Vec<Vec<u64>>) -> Option<Self> {
        if states
            .iter()
            .any(|counts| counts.iter().try_fold(0_u64, |a, &b| a.checked_add(b)) != Some(people))
        {
            return None;
        }
        Some(Self {
            people,
            conditions: states.into_iter().map(Condition::new).collect(),
        })
    }

    /// Move members between states of one condition without affecting other memberships.
    pub fn transition(&mut self, condition: usize, from: usize, to: usize, count: u64) -> bool {
        self.conditions
            .get_mut(condition)
            .is_some_and(|row| row.transition(from, to, count))
    }

    /// Whether [`Self::remove`] will succeed without mutating or cloning.
    #[must_use]
    pub(crate) fn can_remove(&self, fixed: &[Option<usize>]) -> bool {
        self.people > 0
            && fixed.len() == self.conditions.len()
            && self
                .conditions
                .iter()
                .zip(fixed)
                .all(|(condition, &state)| condition.can_take(state))
    }

    /// Whether [`Self::remove_restricted`] will succeed without mutating or cloning.
    #[must_use]
    pub(crate) fn can_remove_restricted(&self, condition: usize, allowed: &[usize]) -> bool {
        self.people > 0
            && condition < self.conditions.len()
            && self.conditions.iter().enumerate().all(|(index, value)| {
                if index == condition {
                    value.can_take_allowed(allowed)
                } else {
                    value.can_take(None)
                }
            })
    }

    /// Whether [`Self::add`] will succeed without mutating or cloning.
    #[must_use]
    pub(crate) fn can_add(&self, states: &[usize]) -> bool {
        states.len() == self.conditions.len()
            && self.people < u64::MAX
            && self
                .conditions
                .iter()
                .zip(states)
                .all(|(c, &s)| c.counts.get(s).is_some_and(|&n| n < u64::MAX))
    }

    /// Whether every fixed state index in `fixed` is valid and non-saturated in `self`.
    #[must_use]
    pub(crate) fn can_accept_fixed(&self, fixed: &[Option<usize>]) -> bool {
        fixed.len() == self.conditions.len()
            && self.people < u64::MAX
            && self
                .conditions
                .iter()
                .zip(fixed)
                .all(|(c, f)| f.is_none_or(|s| c.counts.get(s).is_some_and(|&n| n < u64::MAX)))
    }

    /// Remove one person, fixing any preselected states and returning all memberships.
    pub fn remove(&mut self, fixed: &[Option<usize>]) -> Option<Vec<usize>> {
        if self.people == 0 || fixed.len() != self.conditions.len() {
            return None;
        }
        let mut next = self.conditions.clone();
        let states = next
            .iter_mut()
            .zip(fixed)
            .map(|(condition, &state)| condition.take(state))
            .collect::<Option<Vec<_>>>()?;
        self.people -= 1;
        self.conditions = next;
        Some(states)
    }

    /// Remove a person while restricting one condition to an allowed state set.
    pub fn remove_restricted(&mut self, condition: usize, allowed: &[usize]) -> Option<Vec<usize>> {
        if self.people == 0 || condition >= self.conditions.len() {
            return None;
        }
        let mut next = self.conditions.clone();
        let states = next
            .iter_mut()
            .enumerate()
            .map(|(index, value)| {
                if index == condition {
                    value.take_allowed(allowed)
                } else {
                    value.take(None)
                }
            })
            .collect::<Option<Vec<_>>>()?;
        self.people -= 1;
        self.conditions = next;
        Some(states)
    }

    /// Restore one person to the given states without changing allocation carries.
    pub fn add(&mut self, states: &[usize]) -> bool {
        if states.len() != self.conditions.len()
            || self.people == u64::MAX
            || self
                .conditions
                .iter()
                .zip(states)
                .any(|(c, &s)| c.counts.get(s).is_none_or(|n| *n == u64::MAX))
        {
            return false;
        }
        for (condition, &state) in self.conditions.iter_mut().zip(states) {
            condition.counts[state] += 1;
        }
        self.people += 1;
        true
    }
}

impl Canonical for Memberships {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.people.encode(out)?;
        encode_length(self.conditions.len(), out)?;
        for condition in &self.conditions {
            condition.encode(out)?;
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let people = u64::decode(input)?;
        let count = input.length()?;
        let mut conditions = Vec::with_capacity(count);
        for _ in 0..count {
            conditions.push(Condition::decode(input)?);
        }
        if conditions
            .iter()
            .any(|c| c.counts.iter().try_fold(0_u64, |a, &b| a.checked_add(b)) != Some(people))
        {
            return Err(CanonicalError::BadTag {
                ty: "membership counts",
                tag: 0,
            });
        }
        Ok(Self { people, conditions })
    }
}

impl Condition {
    /// Create a condition in its stable state order.
    #[must_use]
    pub fn new(counts: Vec<u64>) -> Self {
        let allocation = Allocation::new(counts.len());
        Self { counts, allocation }
    }

    /// Move people between exclusive states without changing the condition's total.
    pub fn transition(&mut self, from: usize, to: usize, count: u64) -> bool {
        if from >= self.counts.len() || to >= self.counts.len() || self.counts[from] < count {
            return false;
        }
        if from == to {
            return true;
        }
        let Some(next) = self.counts[to].checked_add(count) else {
            return false;
        };
        self.counts[from] -= count;
        self.counts[to] = next;
        true
    }

    fn can_take(&self, fixed: Option<usize>) -> bool {
        if let Some(state) = fixed {
            self.counts.get(state).is_some_and(|&count| count > 0)
        } else {
            self.counts.len() == self.allocation.carries.len()
                && self.counts.iter().any(|&count| count > 0)
        }
    }

    fn can_take_allowed(&self, allowed: &[usize]) -> bool {
        self.counts.len() == self.allocation.carries.len()
            && allowed.iter().all(|&index| index < self.counts.len())
            && allowed.iter().any(|&index| self.counts[index] > 0)
    }

    /// Take one person, with an optional previously selected state.
    pub fn take(&mut self, fixed: Option<usize>) -> Option<usize> {
        if let Some(state) = fixed {
            let count = self.counts.get_mut(state)?;
            if *count == 0 {
                return None;
            }
            *count -= 1;
            Some(state)
        } else {
            self.allocation.take(&mut self.counts)
        }
    }

    fn take_allowed(&mut self, allowed: &[usize]) -> Option<usize> {
        if allowed.iter().any(|&index| index >= self.counts.len()) {
            return None;
        }
        let mut eligible = self
            .counts
            .iter()
            .enumerate()
            .map(
                |(index, &count)| {
                    if allowed.contains(&index) { count } else { 0 }
                },
            )
            .collect::<Vec<_>>();
        let index = self.allocation.take(&mut eligible)?;
        self.counts[index] -= 1;
        Some(index)
    }
}

impl Canonical for Condition {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.counts.encode(out)?;
        self.allocation.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let counts = Vec::<u64>::decode(input)?;
        let allocation = Allocation::decode(input)?;
        if counts.len() != allocation.carries.len() {
            return Err(CanonicalError::BadTag {
                ty: "condition states",
                tag: 0,
            });
        }
        Ok(Self { counts, allocation })
    }
}

impl Canonical for Allocation {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        encode_length(self.carries.len(), out)?;
        for carry in &self.carries {
            encode_signed(carry, out)?;
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let count = input.length()?;
        let mut carries = Vec::with_capacity(count);
        for _ in 0..count {
            carries.push(decode_signed(input)?);
        }
        Ok(Self { carries })
    }
}

impl Allocation {
    /// Number of exclusive states tracked by these carries.
    #[must_use]
    pub fn state_count(&self) -> usize {
        self.carries.len()
    }
    /// Create zero carries in the stable order of the condition's states.
    #[must_use]
    pub fn new(states: usize) -> Self {
        Self {
            carries: vec![ExactRatio::ZERO; states],
        }
    }

    /// Take one person, updating the counts and carries; ties use state order.
    pub fn take(&mut self, counts: &mut [u64]) -> Option<usize> {
        if counts.len() != self.carries.len() {
            return None;
        }
        let total: BigInt = counts.iter().map(|&n| BigInt::from(n)).sum();
        if total == BigInt::from(0) {
            return None;
        }
        for (carry, &count) in self.carries.iter_mut().zip(counts.iter()) {
            *carry += ExactRatio::new(count.into(), total.clone());
        }
        let chosen = counts
            .iter()
            .enumerate()
            .filter(|&(_, count)| *count > 0)
            .max_by(|(a, _), (b, _)| {
                self.carries[*a]
                    .cmp(&self.carries[*b])
                    .then_with(|| b.cmp(a))
            })?
            .0;
        self.carries[chosen] -= BigInt::from(1);
        counts[chosen] -= 1;
        Some(chosen)
    }
}

/// Counts for one sex. Marks are subsets of the corresponding childhood cells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stages {
    /// Ages zero through five.
    pub infants: u64,
    /// Ages six through fourteen.
    pub children: u64,
    /// Able adults aged fifteen through fifty-nine.
    pub adults: u64,
    /// Disabled adults aged fifteen through fifty-nine.
    pub disabled: u64,
    /// People aged sixty and above.
    pub elders: u64,
    /// Infants marked to become disabled.
    pub marked_infants: u64,
    /// Children marked to become disabled.
    pub marked_children: u64,
}

/// The ten population cells and their childhood disability marks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Population {
    /// Female cells.
    pub women: Stages,
    /// Male cells.
    pub men: Stages,
}

impl Canonical for Population {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        for cell in [&self.women, &self.men] {
            for n in [
                cell.infants,
                cell.children,
                cell.adults,
                cell.disabled,
                cell.elders,
                cell.marked_infants,
                cell.marked_children,
            ] {
                n.encode(out)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let mut read = || -> Result<Stages, CanonicalError> {
            Ok(Stages {
                infants: u64::decode(input)?,
                children: u64::decode(input)?,
                adults: u64::decode(input)?,
                disabled: u64::decode(input)?,
                elders: u64::decode(input)?,
                marked_infants: u64::decode(input)?,
                marked_children: u64::decode(input)?,
            })
        };
        let value = Self {
            women: read()?,
            men: read()?,
        };
        if !value.valid() {
            return Err(CanonicalError::BadTag {
                ty: "population marks",
                tag: 0,
            });
        }
        Ok(value)
    }
}

impl Population {
    /// Count people in one sex and life-stage cell.
    #[must_use]
    pub const fn cell_count(&self, sex: Sex, stage: Stage) -> u64 {
        let stages = match sex {
            Sex::Woman => &self.women,
            Sex::Man => &self.men,
        };
        match stage {
            Stage::Infant => stages.infants,
            Stage::Child => stages.children,
            Stage::Adult => stages.adults,
            Stage::Disabled => stages.disabled,
            Stage::Elder => stages.elders,
        }
    }
    /// Subtract a named or away census from these cells without changing either input.
    /// Returns none if a cell or childhood-mark count would be inconsistent.
    #[must_use]
    pub fn without(&self, census: &Self) -> Option<Self> {
        fn difference(a: &Stages, b: &Stages) -> Option<Stages> {
            Some(Stages {
                infants: a.infants.checked_sub(b.infants)?,
                children: a.children.checked_sub(b.children)?,
                adults: a.adults.checked_sub(b.adults)?,
                disabled: a.disabled.checked_sub(b.disabled)?,
                elders: a.elders.checked_sub(b.elders)?,
                marked_infants: a.marked_infants.checked_sub(b.marked_infants)?,
                marked_children: a.marked_children.checked_sub(b.marked_children)?,
            })
        }
        if !self.valid() || !census.valid() {
            return None;
        }
        let free = Self {
            women: difference(&self.women, &census.women)?,
            men: difference(&self.men, &census.men)?,
        };
        free.valid().then_some(free)
    }
    /// Move a named person between cells atomically.
    pub fn move_person(&mut self, from: PersonCell, to: PersonCell) -> bool {
        let mut next = self.clone();
        if !next.remove_person(from) || !next.add_person(to) {
            return false;
        }
        *self = next;
        true
    }
    /// Remove one named person from their exact cell and mark, refusing inconsistent state.
    pub fn remove_person(&mut self, person: PersonCell) -> bool {
        let stages = match person.sex {
            Sex::Woman => &mut self.women,
            Sex::Man => &mut self.men,
        };
        let (cell, mark) = match person.stage {
            Stage::Infant => (&mut stages.infants, Some(&mut stages.marked_infants)),
            Stage::Child => (&mut stages.children, Some(&mut stages.marked_children)),
            Stage::Adult => (&mut stages.adults, None),
            Stage::Disabled => (&mut stages.disabled, None),
            Stage::Elder => (&mut stages.elders, None),
        };
        if *cell == 0 {
            return false;
        }
        if person.childhood_mark {
            let Some(mark) = mark else {
                return false;
            };
            if *mark == 0 {
                return false;
            }
            *mark -= 1;
        } else if mark.as_ref().is_some_and(|mark| **mark >= *cell) {
            return false;
        }
        *cell -= 1;
        true
    }
    /// Add one named person to their exact cell and, if applicable, its mark.
    pub fn add_person(&mut self, person: PersonCell) -> bool {
        let stages = match person.sex {
            Sex::Woman => &mut self.women,
            Sex::Man => &mut self.men,
        };
        let (cell, mark) = match person.stage {
            Stage::Infant => (&mut stages.infants, Some(&mut stages.marked_infants)),
            Stage::Child => (&mut stages.children, Some(&mut stages.marked_children)),
            Stage::Adult => (&mut stages.adults, None),
            Stage::Disabled => (&mut stages.disabled, None),
            Stage::Elder => (&mut stages.elders, None),
        };
        let Some(next) = cell.checked_add(1) else {
            return false;
        };
        if person.childhood_mark {
            let Some(mark) = mark else {
                return false;
            };
            let Some(next_mark) = mark.checked_add(1) else {
                return false;
            };
            *mark = next_mark;
        }
        *cell = next;
        true
    }
    /// Combine named characters with a split of the anonymous remainder.
    /// Returns `None` if the resulting counts cannot fit.
    #[must_use]
    pub fn opening_with_named(
        workers: u64,
        dependents: u64,
        religious: bool,
        named: &Self,
    ) -> Option<Self> {
        let named_workers = named.women.adults.checked_add(named.men.adults)?;
        let mut named_dependents = 0_u64;
        for s in [&named.women, &named.men] {
            for n in [s.infants, s.children, s.disabled, s.elders] {
                named_dependents = named_dependents.checked_add(n)?;
            }
        }
        if !named.valid() {
            return None;
        }
        let mut result = Self::opening(
            workers.saturating_sub(named_workers),
            dependents.saturating_sub(named_dependents),
            religious,
        );
        for (dst, src) in [
            (&mut result.women, &named.women),
            (&mut result.men, &named.men),
        ] {
            dst.infants = dst.infants.checked_add(src.infants)?;
            dst.children = dst.children.checked_add(src.children)?;
            dst.adults = dst.adults.checked_add(src.adults)?;
            dst.disabled = dst.disabled.checked_add(src.disabled)?;
            dst.elders = dst.elders.checked_add(src.elders)?;
            dst.marked_infants = src.marked_infants;
            dst.marked_children = src.marked_children;
        }
        Some(result)
    }

    /// Split anonymous authored workers and dependents into opening cells.
    ///
    /// # Panics
    /// Panics if a calculated share cannot fit its source count, which cannot happen
    /// for the fixed weights used here.
    #[must_use]
    pub fn opening(workers: u64, dependents: u64, religious: bool) -> Self {
        if religious {
            return Self {
                men: Stages {
                    adults: workers,
                    disabled: dependents / 2,
                    elders: dependents - dependents / 2,
                    ..Stages::default()
                },
                ..Self::default()
            };
        }
        let disabled = u64::try_from((u128::from(workers) * 3 + 50) / 100)
            .unwrap_or(u64::MAX)
            .min(dependents);
        let rest = dependents - disabled;
        let mut counts = [0; 3];
        let mut remainders = [0; 3];
        for (i, weight) in [37_u128, 46, 17].into_iter().enumerate() {
            let value = u128::from(rest) * weight;
            counts[i] = u64::try_from(value / 100).expect("share fits");
            remainders[i] = value % 100;
        }
        let left = rest - counts.iter().sum::<u64>();
        for _ in 0..left {
            let i = (0..3)
                .max_by_key(|&i| (remainders[i], std::cmp::Reverse(i)))
                .expect("three shares");
            counts[i] += 1;
            remainders[i] = 0;
        }
        let male = |n: u64, pm: u128| {
            u64::try_from((u128::from(n) * pm + 500) / 1000).expect("share fits")
        };
        let men = Stages {
            infants: male(counts[0], 512),
            children: male(counts[1], 512),
            adults: workers / 2 + workers % 2,
            disabled: disabled / 2 + disabled % 2,
            elders: male(counts[2], 450),
            ..Stages::default()
        };
        let women = Stages {
            infants: counts[0] - men.infants,
            children: counts[1] - men.children,
            adults: workers - men.adults,
            disabled: disabled - men.disabled,
            elders: counts[2] - men.elders,
            ..Stages::default()
        };
        Self { women, men }
    }

    /// Whether marks fit within their cells.
    #[must_use]
    pub fn valid(&self) -> bool {
        [&self.women, &self.men]
            .iter()
            .all(|s| s.marked_infants <= s.infants && s.marked_children <= s.children)
    }

    /// Number of able adults.
    #[inline]
    #[must_use]
    pub fn workers(&self) -> u64 {
        self.women.adults + self.men.adults
    }

    /// Number of people outside the able adult cells.
    #[inline]
    #[must_use]
    pub fn dependents(&self) -> u64 {
        [&self.women, &self.men]
            .iter()
            .map(|s| s.infants + s.children + s.disabled + s.elders)
            .sum()
    }
}

mod ageing;
pub use ageing::{AgeFlow, Ageing, AgeingMove, ChildDisability};

#[cfg(test)]
mod tests;
