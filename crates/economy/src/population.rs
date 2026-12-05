//! Population counts by sex and life stage.

use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use num_bigint::BigInt;
use num_rational::BigRational;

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

pub(crate) fn encode_signed(value: &BigRational, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
    let negative = value < &BigRational::from_integer(0.into());
    negative.encode(out)?;
    let magnitude = if negative {
        -value.clone()
    } else {
        value.clone()
    };
    crate::expedition::encode_ratio(&magnitude, out)
}

pub(crate) fn decode_signed(input: &mut Reader<'_>) -> Result<BigRational, CanonicalError> {
    let negative = bool::decode(input)?;
    let magnitude = crate::expedition::decode_ratio(input)?;
    if negative && magnitude == BigRational::from_integer(0.into()) {
        return Err(CanonicalError::BadTag {
            ty: "negative zero",
            tag: 0,
        });
    }
    Ok(if negative { -magnitude } else { magnitude })
}

/// Exact people owed by one anonymous daily ageing flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgeFlow {
    carry: BigRational,
}

/// Fractional background disability from unmarked childhood exits, in millionths.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildDisability {
    fraction: u32,
}

impl ChildDisability {
    /// Count the unmarked exits who become disabled, retaining only the fraction.
    ///
    /// # Panics
    /// Panics if a remainder below one million cannot fit in `u32`.
    pub fn take(&mut self, unmarked: u64) -> u64 {
        let total = u128::from(self.fraction) + u128::from(unmarked) * 30_000;
        self.fraction = u32::try_from(total % 1_000_000).expect("fraction is below one million");
        u64::try_from(total / 1_000_000)
            .unwrap_or(u64::MAX)
            .min(unmarked)
    }
}

impl Canonical for ChildDisability {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.fraction.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let fraction = u32::decode(input)?;
        if fraction >= 1_000_000 {
            return Err(CanonicalError::BadTag {
                ty: "disability carry",
                tag: 0,
            });
        }
        Ok(Self { fraction })
    }
}

impl Default for AgeFlow {
    fn default() -> Self {
        Self {
            carry: BigRational::from_integer(0.into()),
        }
    }
}

impl Canonical for AgeFlow {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        encode_signed(&self.carry, out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            carry: decode_signed(input)?,
        })
    }
}

impl AgeFlow {
    /// Accrue one day and return the number who can leave the free pool.
    /// Returns `None` for a zero-length stage.
    pub fn tick(&mut self, available: u64, years: u32) -> Option<u64> {
        if years == 0 {
            return None;
        }
        self.carry += BigRational::new(BigInt::from(available), BigInt::from(years) * 365);
        if self.carry <= BigRational::from_integer(0.into()) {
            return Some(0);
        }
        let whole = self.carry.to_integer();
        let taken = u64::try_from(whole).unwrap_or(u64::MAX).min(available);
        self.carry -= BigInt::from(taken);
        Some(taken)
    }
}

/// Saved daily anonymous ageing carries, independently for each sex and flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ageing {
    flows: [[AgeFlow; 4]; 2],
    marks: [[Allocation; 2]; 2],
    disability: [ChildDisability; 2],
}

impl Default for Ageing {
    fn default() -> Self {
        Self {
            flows: std::array::from_fn(|_| std::array::from_fn(|_| AgeFlow::default())),
            marks: std::array::from_fn(|_| std::array::from_fn(|_| Allocation::new(2))),
            disability: std::array::from_fn(|_| ChildDisability::default()),
        }
    }
}

impl Canonical for Ageing {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        for sex in 0..2 {
            for flow in &self.flows[sex] {
                flow.encode(out)?;
            }
            for mark in &self.marks[sex] {
                mark.encode(out)?;
            }
            self.disability[sex].encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let mut result = Self::default();
        for sex in 0..2 {
            for flow in &mut result.flows[sex] {
                *flow = AgeFlow::decode(input)?;
            }
            for mark in &mut result.marks[sex] {
                *mark = Allocation::decode(input)?;
                if mark.carries.len() != 2 {
                    return Err(CanonicalError::BadTag {
                        ty: "ageing marks",
                        tag: 0,
                    });
                }
            }
            result.disability[sex] = ChildDisability::decode(input)?;
        }
        Ok(result)
    }
}

/// One anonymous person who crossed a life-stage boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgeingMove {
    /// Their former cell and childhood mark.
    pub from: PersonCell,
    /// Their new cell and childhood mark.
    pub to: PersonCell,
}

impl Ageing {
    /// Age the supplied at-home anonymous population by one day. The caller
    /// settles employment for returned adult exits. All inputs commit together.
    /// Returns none if the census or a disease membership is inconsistent.
    pub fn advance(
        &mut self,
        population: &mut Population,
        free: &mut Population,
        disease: &mut crate::disease::DiseaseStates,
        memberships: &mut Option<crate::conditions::ConditionStates>,
        weights: &mut crate::weight::CellWeights,
        nutrients: &mut [crate::food_energy::NutrientStatus; 10],
    ) -> Option<Vec<AgeingMove>> {
        population.without(free)?;
        let mut next = self.clone();
        let mut people = population.clone();
        let mut home = free.clone();
        let mut conditions = disease.clone();
        let mut next_memberships = memberships.clone();
        let mut next_weights = weights.clone();
        let mut next_nutrients = nutrients.clone();
        let mut moves = Vec::new();
        for (sex_index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
            let stages = [Stage::Infant, Stage::Child, Stage::Adult, Stage::Disabled];
            let years = [6, 9, 45, 45];
            let amounts = std::array::from_fn::<_, 4, _>(|i| {
                next.flows[sex_index][i].tick(home.cell_count(sex, stages[i]), years[i])
            });
            for (i, stage) in stages.into_iter().enumerate() {
                for _ in 0..amounts[i]? {
                    let s = match sex {
                        Sex::Man => &home.men,
                        Sex::Woman => &home.women,
                    };
                    let marked = match stage {
                        Stage::Infant => s.marked_infants,
                        Stage::Child => s.marked_children,
                        _ => 0,
                    };
                    let count = home.cell_count(sex, stage);
                    let has_mark = if i < 2 {
                        let mut counts = [count.checked_sub(marked)?, marked];
                        next.marks[sex_index][i].take(&mut counts)? == 1
                    } else {
                        false
                    };
                    let destination = match stage {
                        Stage::Infant => Stage::Child,
                        Stage::Child if has_mark => Stage::Disabled,
                        Stage::Child if next.disability[sex_index].take(1) == 1 => Stage::Disabled,
                        Stage::Child => Stage::Adult,
                        Stage::Adult | Stage::Disabled => Stage::Elder,
                        Stage::Elder => return None,
                    };
                    let from = PersonCell {
                        sex,
                        stage,
                        childhood_mark: has_mark,
                    };
                    let to = PersonCell {
                        sex,
                        stage: destination,
                        childhood_mark: has_mark && stage == Stage::Infant,
                    };
                    let source = crate::deaths::DeathPlans::index(sex, stage);
                    let target = crate::deaths::DeathPlans::index(sex, destination);
                    let moved_weight = next_weights.cells[source].clone();
                    if !next_weights.cells[target].mix(
                        people.cell_count(sex, destination),
                        &moved_weight,
                        1,
                    ) {
                        return None;
                    }
                    let moved_nutrients = next_nutrients[source].clone();
                    if !next_nutrients[target].mix(
                        people.cell_count(sex, destination),
                        &moved_nutrients,
                        1,
                    ) {
                        return None;
                    }
                    if let Some(memberships) = &mut next_memberships {
                        move_ageing_memberships(memberships, from, to)?;
                    }
                    if !people.move_person(from, to)
                        || !home.move_person(from, to)
                        || !conditions.move_person(
                            crate::deaths::DeathPlans::index(sex, stage),
                            crate::deaths::DeathPlans::index(sex, destination),
                        )
                    {
                        return None;
                    }
                    moves.push(AgeingMove { from, to });
                }
            }
        }
        *self = next;
        *population = people;
        *free = home;
        *disease = conditions;
        *memberships = next_memberships;
        *weights = next_weights;
        *nutrients = next_nutrients;
        Some(moves)
    }
}

fn move_ageing_memberships(
    memberships: &mut crate::conditions::ConditionStates,
    from: PersonCell,
    to: PersonCell,
) -> Option<()> {
    let source = crate::deaths::DeathPlans::index(from.sex, from.stage);
    let target = crate::deaths::DeathPlans::index(to.sex, to.stage);
    let pku = memberships
        .ids()
        .binary_search_by(|id| id.as_str().cmp("pku_mark"))
        .ok()?;
    let mut selected = if matches!(from.stage, Stage::Infant | Stage::Child) {
        memberships.take_restricted(
            source,
            "pku_mark",
            if from.childhood_mark { &[1, 2] } else { &[0] },
        )?
    } else {
        memberships.take(source, &vec![None; memberships.ids().len()])?
    };
    if from.stage == Stage::Child && from.childhood_mark {
        selected[pku] = match selected[pku] {
            1 => 0,
            2 => 3,
            _ => return None,
        };
    }
    memberships.put(target, &selected).then_some(())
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
    unemployed: BigRational,
    jobs: Vec<(u32, String, BigRational)>,
}

impl Default for EmploymentAllocation {
    fn default() -> Self {
        Self {
            unemployed: BigRational::from_integer(0.into()),
            jobs: Vec::new(),
        }
    }
}

impl EmploymentAllocation {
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
                .unwrap_or_else(|| BigRational::from_integer(0.into()));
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
        next.unemployed += BigRational::new(unemployed.into(), total.into());
        for (credit, job) in next.jobs.iter_mut().zip(jobs) {
            credit.2 += BigRational::new(job.count.into(), total.into());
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
        if sum != BigRational::from_integer(0.into()) {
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
    carries: Vec<BigRational>,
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
            carries: vec![BigRational::from_integer(0.into()); states],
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
            *carry += BigRational::new(count.into(), total.clone());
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
    #[must_use]
    pub fn workers(&self) -> u64 {
        self.women.adults + self.men.adults
    }

    /// Number of people outside the able adult cells.
    #[must_use]
    pub fn dependents(&self) -> u64 {
        [&self.women, &self.men]
            .iter()
            .map(|s| s.infants + s.children + s.disabled + s.elders)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn employment_carries_freeze_empty_jobs_and_transfer_removed_jobs_to_unemployment() {
        let job = |building, name: &str, count| EmploymentJob {
            building,
            job: name.into(),
            count,
        };
        let mut fixed = EmploymentAllocation::default();
        let chosen = EmploymentChoice::Job {
            building: 0,
            job: "field".into(),
        };
        assert!(fixed.take_fixed(1, &[job(0, "field", 1)], &chosen));
        assert_eq!(
            fixed.take(1, &[job(0, "field", 1)]),
            Some(EmploymentChoice::Unemployed)
        );
        let mut tie = EmploymentAllocation::default();
        assert_eq!(
            tie.take(0, &[job(0, "field", 1), job(1, "brew", 1)]),
            Some(EmploymentChoice::Job {
                building: 0,
                job: "field".into()
            })
        );
        let mut allocation = EmploymentAllocation::default();
        let both = [job(0, "field", 1), job(1, "brew", 0)];
        assert_eq!(
            allocation.take(1, &both),
            Some(EmploymentChoice::Unemployed)
        );
        let field = [job(0, "field", 1), job(1, "brew", 0)];
        assert_eq!(
            allocation.take(0, &field),
            Some(EmploymentChoice::Job {
                building: 0,
                job: "field".into()
            })
        );
        let brew = [job(0, "field", 0), job(1, "brew", 1)];
        assert_eq!(
            allocation.take(0, &brew),
            Some(EmploymentChoice::Job {
                building: 1,
                job: "brew".into()
            })
        );
        let mut bytes = Vec::new();
        allocation.encode(&mut bytes).unwrap();
        let mut loaded = EmploymentAllocation::decode(&mut Reader::new(&bytes)).unwrap();
        let removed = [job(1, "brew", 1)];
        assert_eq!(loaded.take(1, &removed), Some(EmploymentChoice::Unemployed));
        let before = loaded.clone();
        assert_eq!(
            loaded.take(1, &[job(1, "brew", 1), job(1, "brew", 0)]),
            None
        );
        assert_eq!(loaded, before);
    }

    #[test]
    fn anonymous_ageing_carries_marks_and_disease_without_moving_named_people() {
        use crate::disease::{DiseaseCell, DiseaseStates, DiseaseTrack, PlagueCell};
        let mut free = Population {
            men: Stages {
                infants: 2190,
                marked_infants: 2190,
                children: 3285,
                marked_children: 3285,
                ..Stages::default()
            },
            ..Population::default()
        };
        let mut people = free.clone();
        people.men.infants += 1; // A named, unmarked infant is outside the flow.
        let mut disease = DiseaseStates::default();
        let infant = crate::deaths::DeathPlans::index(Sex::Man, Stage::Infant);
        let child = crate::deaths::DeathPlans::index(Sex::Man, Stage::Child);
        let disabled = crate::deaths::DeathPlans::index(Sex::Man, Stage::Disabled);
        let mut cells = std::array::from_fn(|_| DiseaseCell::default());
        cells[infant] = DiseaseCell::new(0, 2190, 0);
        cells[child] = DiseaseCell::new(0, 0, 3285);
        disease.diseases.insert(
            "smallpox".into(),
            DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
        disease.plague[infant] = PlagueCell::new(2190, 0, 0, 0);
        disease.plague[child] = PlagueCell::new(3285, 0, 0, 0);
        let mut member_cells =
            std::array::from_fn(|_| Memberships::new(0, vec![vec![0; 4]]).unwrap());
        member_cells[infant] = Memberships::new(2190, vec![vec![0, 0, 2190, 0]]).unwrap();
        member_cells[child] = Memberships::new(3285, vec![vec![0, 0, 3285, 0]]).unwrap();
        let mut memberships = Some(
            crate::conditions::ConditionStates::new(vec!["pku_mark".into()], member_cells).unwrap(),
        );
        let mut weights = crate::weight::CellWeights::default();
        weights.cells[infant] = crate::weight::Weight::new(800_000);
        let mut nutrients = std::array::from_fn(|_| crate::food_energy::NutrientStatus::default());
        nutrients[infant].values[0] = BigRational::from_integer(300.into());
        let mut ageing = Ageing::default();
        let moved = ageing
            .advance(
                &mut people,
                &mut free,
                &mut disease,
                &mut memberships,
                &mut weights,
                &mut nutrients,
            )
            .unwrap();
        assert_eq!(moved.len(), 2);
        assert_eq!((people.men.infants, free.men.infants), (2190, 2189));
        assert_eq!((people.men.marked_children, people.men.disabled), (3285, 1));
        assert_eq!(disease.diseases["smallpox"].cells[child].infected, 1);
        assert_eq!(disease.diseases["smallpox"].cells[disabled].immune, 1);
        assert!(nutrients[child].values[0] < BigRational::from_integer(1000.into()));
        assert_eq!(weights.cells[child].value(), 999_939);
        assert_eq!(weights.cells[disabled].value(), 999_939);
        assert_eq!(
            memberships
                .as_ref()
                .unwrap()
                .cell(child)
                .unwrap()
                .states()
                .next()
                .unwrap(),
            [0, 0, 3285, 0]
        );
        assert_eq!(
            memberships
                .as_ref()
                .unwrap()
                .cell(disabled)
                .unwrap()
                .states()
                .next()
                .unwrap(),
            [0, 0, 0, 1]
        );
        let mut bytes = Vec::new();
        ageing.encode(&mut bytes).unwrap();
        assert_eq!(Ageing::decode(&mut Reader::new(&bytes)).unwrap(), ageing);
    }

    #[test]
    fn ck456_adult_and_disabled_ageing_each_accumulate_one_forty_fifth_per_year() {
        let mut free = Population {
            men: Stages {
                adults: 16_425,
                disabled: 16_425,
                ..Stages::default()
            },
            ..Population::default()
        };
        let mut people = free.clone();
        let mut ageing = Ageing::default();
        let mut disease = crate::disease::DiseaseStates::default();
        let adult = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        let disabled = crate::deaths::DeathPlans::index(Sex::Man, Stage::Disabled);
        let elder = crate::deaths::DeathPlans::index(Sex::Man, Stage::Elder);
        disease.plague[adult] = crate::disease::PlagueCell::new(16_425, 0, 0, 0);
        disease.plague[disabled] = crate::disease::PlagueCell::new(16_425, 0, 0, 0);
        let mut cells = std::array::from_fn(|_| crate::disease::DiseaseCell::default());
        cells[adult] = crate::disease::DiseaseCell::new(16_425, 0, 0);
        cells[disabled] = crate::disease::DiseaseCell::new(16_425, 0, 0);
        disease.diseases.insert(
            "fixture".into(),
            crate::disease::DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
        let mut memberships = None;
        let mut weights = crate::weight::CellWeights::default();
        let mut totals = [0_u64; 2];
        for _ in 0..365 {
            let moves = ageing
                .advance(
                    &mut people,
                    &mut free,
                    &mut disease,
                    &mut memberships,
                    &mut weights,
                    &mut std::array::from_fn(|_| crate::food_energy::NutrientStatus::default()),
                )
                .unwrap();
            for item in moves {
                let index = match item.from.stage {
                    Stage::Adult => 0,
                    Stage::Disabled => 1,
                    _ => panic!("unexpected stage"),
                };
                totals[index] += 1;
                disease.diseases.get_mut("fixture").unwrap().cells[elder].susceptible -= 1;
                disease.diseases.get_mut("fixture").unwrap().cells
                    [if index == 0 { adult } else { disabled }]
                .susceptible += 1;
                disease.plague[elder].susceptible -= 1;
                disease.plague[if index == 0 { adult } else { disabled }].susceptible += 1;
                // Replenish the fixed at-home pools, so the exact yearly rate has a fixed denominator.
                for population in [&mut people, &mut free] {
                    population.men.elders -= 1;
                    if index == 0 {
                        population.men.adults += 1;
                    } else {
                        population.men.disabled += 1;
                    }
                }
            }
        }
        assert_eq!(totals, [365, 365]);
    }

    #[test]
    fn background_disability_is_in_addition_to_marked_childhood_exits() {
        use crate::disease::{DiseaseCell, DiseaseStates, DiseaseTrack, PlagueCell};
        let mut free = Population {
            men: Stages {
                children: 328_500,
                marked_children: 32_850,
                ..Stages::default()
            },
            ..Population::default()
        };
        let mut people = free.clone();
        let child = crate::deaths::DeathPlans::index(Sex::Man, Stage::Child);
        let mut disease = DiseaseStates::default();
        let mut cells = std::array::from_fn(|_| DiseaseCell::default());
        cells[child] = DiseaseCell::new(328_500, 0, 0);
        disease.diseases.insert(
            "smallpox".into(),
            DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
        disease.plague[child] = PlagueCell::new(328_500, 0, 0, 0);
        let moved = Ageing::default()
            .advance(
                &mut people,
                &mut free,
                &mut disease,
                &mut None,
                &mut crate::weight::CellWeights::default(),
                &mut std::array::from_fn(|_| crate::food_energy::NutrientStatus::default()),
            )
            .unwrap();
        let marked = moved.iter().filter(|item| item.from.childhood_mark).count();
        let disabled = moved
            .iter()
            .filter(|item| item.to.stage == Stage::Disabled)
            .count();
        assert_eq!(moved.len(), 100);
        assert_eq!(marked, 10);
        assert_eq!(disabled, 12); // 10 marked, plus floor(90 × 30‰).
        assert_eq!(people.men.disabled, 12);
    }

    use super::*;

    #[test]
    fn named_and_away_subtraction_preserves_mark_subsets() {
        let total = Population {
            women: Stages {
                children: 3,
                marked_children: 2,
                adults: 4,
                ..Stages::default()
            },
            ..Population::default()
        };
        let named = Population {
            women: Stages {
                children: 1,
                marked_children: 1,
                adults: 1,
                ..Stages::default()
            },
            ..Population::default()
        };
        let free = total.without(&named).unwrap();
        assert_eq!(
            (
                free.women.children,
                free.women.marked_children,
                free.women.adults
            ),
            (2, 1, 3)
        );
        let impossible = Population {
            women: Stages {
                children: 2,
                adults: 5,
                ..Stages::default()
            },
            ..Population::default()
        };
        assert!(total.without(&impossible).is_none());
        let inconsistent = Population {
            women: Stages {
                children: 2,
                ..Stages::default()
            },
            ..Population::default()
        };
        assert!(total.without(&inconsistent).is_none());
    }

    #[test]
    fn age_flow_keeps_fraction_between_days() {
        let mut flow = AgeFlow::default();
        assert_eq!(flow.tick(1095, 6), Some(0));
        assert_eq!(flow.tick(1095, 6), Some(1));
    }

    #[test]
    fn age_flow_keeps_a_due_person_when_none_is_available() {
        let mut flow = AgeFlow {
            carry: BigRational::from_integer(2.into()),
        };
        assert_eq!(flow.tick(0, 6), Some(0));
        assert_eq!(flow.tick(1, 6), Some(1));
        assert!(flow.carry >= BigRational::from_integer(1.into()));
    }

    #[test]
    fn age_flow_fraction_survives_save() {
        let mut flow = AgeFlow::default();
        assert_eq!(flow.tick(1095, 6), Some(0));
        let mut bytes = Vec::new();
        flow.encode(&mut bytes).unwrap();
        let mut input = Reader::new(&bytes);
        let mut loaded = AgeFlow::decode(&mut input).unwrap();
        assert_eq!(loaded.tick(1095, 6), Some(1));
    }

    #[test]
    fn background_disability_carries_only_unmarked_exits() {
        let mut flow = ChildDisability::default();
        assert_eq!(flow.take(33), 0);
        assert_eq!(flow.take(1), 1);
        assert_eq!(flow.fraction, 20_000);
    }

    #[test]
    fn allocation_takes_one_exclusive_state_and_never_an_empty_state() {
        let mut carries = Allocation::new(3);
        let mut counts = [1, 1, 0];
        let first = carries.take(&mut counts).unwrap();
        assert_eq!(first, 0);
        let second = carries.take(&mut counts).unwrap();
        assert_eq!(second, 1);
        assert_eq!(counts, [0, 0, 0]);
        assert_eq!(carries.take(&mut counts), None);
    }

    #[test]
    fn fixed_membership_does_not_change_the_allocation_carries() {
        let mut condition = Condition::new(vec![1, 1]);
        let before = condition.allocation.clone();
        assert_eq!(condition.take(Some(1)), Some(1));
        assert_eq!(condition.allocation, before);
        assert_eq!(condition.counts, [1, 0]);
        assert_eq!(condition.take(Some(1)), None);
        assert_eq!(condition.take(None), Some(0));
    }

    #[test]
    fn removal_keeps_one_state_per_condition_and_rejects_impossible_fixed_state_atomically() {
        let mut members = Memberships::new(2, vec![vec![1, 1], vec![1, 1]]).unwrap();
        let before = members.clone();
        assert_eq!(members.remove(&[Some(0), Some(2)]), None);
        assert_eq!(members, before);
        let selected = members.remove(&[Some(0), None]).unwrap();
        assert_eq!(selected, [0, 0]);
        assert_eq!(members.people, 1);
        assert_eq!(members.conditions[0].counts, [0, 1]);
        assert_eq!(members.conditions[1].counts, [0, 1]);
        assert!(members.add(&selected));
        assert_eq!(members.people, 2);
        assert_eq!(members.conditions[0].counts, [1, 1]);
        assert_eq!(members.conditions[1].counts, [1, 1]);
    }

    #[test]
    fn memberships_resume_allocation_after_save() {
        let mut original = Memberships::new(3, vec![vec![2, 1], vec![1, 2]]).unwrap();
        original.remove(&[None, None]).unwrap();
        let mut bytes = Vec::new();
        original.encode(&mut bytes).unwrap();
        let mut input = Reader::new(&bytes);
        let mut restored = Memberships::decode(&mut input).unwrap();
        assert_eq!(
            restored.remove(&[None, None]),
            original.remove(&[None, None])
        );
        assert_eq!(restored, original);
    }

    #[test]
    fn condition_transition_cannot_create_or_repeat_a_person() {
        let mut condition = Condition::new(vec![0, 1, 0]);
        assert!(condition.transition(1, 2, 1));
        assert!(!condition.transition(1, 2, 1));
        assert_eq!(condition.counts, [0, 0, 1]);
    }

    #[test]
    fn target_hiring_only_advances_on_the_called_sex() {
        let mut carry = HireCarry::default();
        assert_eq!(carry.called(500), Some(Sex::Man));
        assert!(!carry.hired(500, Sex::Woman));
        assert_eq!(carry.called(500), Some(Sex::Man));
        assert!(carry.hired(500, Sex::Man));
        assert_eq!(carry.called(500), Some(Sex::Woman));
        assert!(!carry.hired(500, Sex::Man));
        assert_eq!(carry.called(500), Some(Sex::Woman));
        assert!(carry.hired(500, Sex::Woman));
        assert_eq!(carry.called(500), Some(Sex::Man));
    }

    #[test]
    fn proportional_carry_calls_three_women_in_five_at_six_hundred() {
        let mut carry = HireCarry::default();
        let mut result = Vec::new();
        for _ in 0..5 {
            let called = carry.called(600).unwrap();
            result.push(called);
            assert!(carry.hired(600, called));
        }
        assert_eq!(
            result,
            [Sex::Man, Sex::Woman, Sex::Man, Sex::Woman, Sex::Woman]
        );
    }

    #[test]
    fn named_age_boundaries_use_disabled_only_for_working_age() {
        assert_eq!(stage_for_age(5, false), Stage::Infant);
        assert_eq!(stage_for_age(6, false), Stage::Child);
        assert_eq!(stage_for_age(15, true), Stage::Disabled);
        assert_eq!(stage_for_age(59, false), Stage::Adult);
        assert_eq!(stage_for_age(60, true), Stage::Elder);
    }

    #[test]
    fn named_mark_follows_child_cell_and_is_not_a_second_person() {
        let mut p = Population::default();
        let person = PersonCell {
            sex: Sex::Woman,
            stage: Stage::Child,
            childhood_mark: true,
        };
        assert!(p.add_person(person));
        assert_eq!(p.women.children, 1);
        assert_eq!(p.women.marked_children, 1);
        assert_eq!(p.dependents(), 1);
        assert!(p.remove_person(person));
        assert_eq!(p, Population::default());
        assert!(!p.remove_person(person));
    }

    #[test]
    fn named_crossing_moves_mark_to_disabled_and_is_atomic() {
        let mut p = Population::default();
        let child = PersonCell {
            sex: Sex::Woman,
            stage: Stage::Child,
            childhood_mark: true,
        };
        let adult = PersonCell {
            sex: Sex::Woman,
            stage: Stage::Disabled,
            childhood_mark: false,
        };
        assert!(!p.move_person(child, adult));
        assert_eq!(p, Population::default());
        assert!(p.add_person(child));
        assert!(p.move_person(child, adult));
        assert_eq!(p.women.children, 0);
        assert_eq!(p.women.marked_children, 0);
        assert_eq!(p.women.disabled, 1);
    }

    #[test]
    fn sex_cap_rounds_down_whole_people() {
        assert_eq!(sex_capacity(9, 100), Some(0));
        assert_eq!(sex_capacity(10, 100), Some(1));
        assert_eq!(sex_capacity(10, 1001), None);
    }

    #[test]
    fn allocation_carries_survive_a_round_trip() {
        use ck_sim::{Canonical, Reader};
        let mut original = Allocation::new(2);
        let mut counts = [2, 1];
        assert_eq!(original.take(&mut counts), Some(0));
        let mut bytes = Vec::new();
        original.encode(&mut bytes).unwrap();
        let mut reader = Reader::new(&bytes);
        let mut restored = Allocation::decode(&mut reader).unwrap();
        assert_eq!(restored, original);
        let mut restored_counts = counts;
        assert_eq!(
            restored.take(&mut restored_counts),
            original.take(&mut counts)
        );
        assert_eq!(restored_counts, counts);
    }

    #[test]
    fn population_cells_round_trip() {
        let value = Population::opening(60, 40, false);
        let mut bytes = Vec::new();
        value.encode(&mut bytes).unwrap();
        let mut input = Reader::new(&bytes);
        assert_eq!(Population::decode(&mut input).unwrap(), value);
    }

    #[test]
    fn opening_preserves_authored_totals_and_uses_largest_remainders() {
        let p = Population::opening(60, 40, false);
        assert_eq!(p.workers(), 60);
        assert_eq!(p.dependents(), 40);
        assert_eq!(p.women.infants + p.men.infants, 14);
        assert_eq!(p.women.children + p.men.children, 18);
        assert_eq!(p.women.elders + p.men.elders, 6);
        assert_eq!(p.women.disabled + p.men.disabled, 2);
    }

    #[test]
    fn opening_splits_only_the_anonymous_remainder() {
        let named = Population {
            women: Stages {
                adults: 1,
                ..Stages::default()
            },
            men: Stages {
                elders: 1,
                ..Stages::default()
            },
        };
        let p = Population::opening_with_named(1, 1, false, &named).unwrap();
        assert_eq!(p, named);
        let raised = Population::opening_with_named(0, 0, false, &named).unwrap();
        assert_eq!(raised, named);
        let all_named = Population {
            women: Stages {
                adults: 60,
                ..Stages::default()
            },
            ..Population::default()
        };
        let split = Population::opening_with_named(60, 0, false, &all_named).unwrap();
        assert_eq!(split, all_named);
    }

    #[test]
    fn religious_opening_has_only_men_and_no_children() {
        let p = Population::opening(5, 3, true);
        assert_eq!(p.women, Stages::default());
        assert_eq!(p.men.adults, 5);
        assert_eq!(p.men.disabled, 1);
        assert_eq!(p.men.elders, 2);
    }

    #[test]
    fn totals_include_disability_marks_only_once() {
        let women = Stages {
            infants: 3,
            children: 5,
            adults: 7,
            disabled: 2,
            elders: 4,
            marked_infants: 1,
            marked_children: 2,
        };
        let men = Stages {
            infants: 2,
            children: 4,
            adults: 6,
            disabled: 1,
            elders: 3,
            marked_infants: 2,
            marked_children: 4,
        };
        let cells = Population { women, men };
        assert!(cells.valid());
        assert_eq!(cells.workers(), 13);
        assert_eq!(cells.dependents(), 24);
    }

    #[test]
    fn marks_must_fit_their_own_cell() {
        let cells = Population {
            women: Stages {
                infants: 1,
                marked_infants: 2,
                ..Stages::default()
            },
            ..Population::default()
        };
        assert!(!cells.valid());
    }
}
