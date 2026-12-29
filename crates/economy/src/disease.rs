//! Exact daily infectious-disease state transitions.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::BigInt;
use std::collections::BTreeMap;

/// Update introduction in millionths after the day's new infections.
/// An empty pop has no infections and keeps its existing value.
#[must_use]
pub fn introduction_after_infections(
    introduction: u32,
    infections: u64,
    people: u64,
) -> Option<u32> {
    if introduction > 1_000_000 || infections > people {
        return None;
    }
    if people == 0 {
        return Some(introduction);
    }
    let people = i128::from(people);
    let fraction = (i128::from(infections) * 2).min(people);
    let numerator = i128::from(1_000_000 - introduction) * fraction;
    let rise = (numerator + people / 2) / people;
    u32::try_from(i128::from(introduction) + rise).ok()
}

/// Blend resident and incoming introduction in millionths, weighted by people.
#[must_use]
pub fn blend_introduction(
    resident: u32,
    residents: u64,
    incoming: u32,
    movers: u64,
) -> Option<u32> {
    if resident > 1_000_000 || incoming > 1_000_000 {
        return None;
    }
    let total = i128::from(residents) + i128::from(movers);
    if total == 0 {
        return None;
    }
    let numerator =
        i128::from(resident) * i128::from(residents) + i128::from(incoming) * i128::from(movers);
    u32::try_from((numerator + total / 2) / total).ok()
}

/// One infectious disease's saved home cells and introduction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiseaseTrack {
    /// Local introduction in millionths.
    pub introduction_ppm: u32,
    /// Home cells in stage, then sex order.
    pub cells: [DiseaseCell; 10],
}

impl Canonical for DiseaseTrack {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.introduction_ppm.encode(out)?;
        for cell in &self.cells {
            cell.encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let introduction_ppm = u32::decode(input)?;
        if introduction_ppm > 1_000_000 {
            return Err(CanonicalError::BadTag {
                ty: "disease introduction",
                tag: 0,
            });
        }
        let mut cells = std::array::from_fn(|_| DiseaseCell::default());
        for cell in &mut cells {
            *cell = DiseaseCell::decode(input)?;
        }
        Ok(Self {
            introduction_ppm,
            cells,
        })
    }
}

/// Saved at-home disease cells for a pop; plague shares one condition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiseaseStates {
    /// Non-plague rows, keyed by their disease id.
    pub diseases: crate::Shared<BTreeMap<String, DiseaseTrack>>,
    /// Plague introduction for bubonic and pneumonic forms.
    pub plague_introduction_ppm: [u32; 2],
    /// The ten shared plague cells.
    pub plague: crate::Shared<[PlagueCell; 10]>,
}

impl Default for DiseaseStates {
    fn default() -> Self {
        Self {
            diseases: BTreeMap::new().into(),
            plague_introduction_ppm: [0; 2],
            plague: std::array::from_fn(|_| PlagueCell::default()).into(),
        }
    }
}

impl DiseaseStates {
    /// Create empty disease tracks with the same identifiers and no carried progress.
    #[must_use]
    pub fn empty_like(&self) -> Self {
        Self {
            diseases: self
                .diseases
                .keys()
                .map(|id| {
                    (
                        id.clone(),
                        DiseaseTrack {
                            introduction_ppm: 0,
                            cells: std::array::from_fn(|_| DiseaseCell::default()),
                        },
                    )
                })
                .collect(),
            ..Self::default()
        }
    }

    /// Remove one home person's memberships, fixing the chosen disease state when supplied.
    /// The special condition id `plague` uses its four exclusive states.
    /// Returns false without mutation if any state or condition is unavailable.
    pub fn remove_person(&mut self, cell: usize, fixed: Option<(&str, usize)>) -> bool {
        if cell >= 10
            || self.diseases.is_empty()
            || fixed.is_some_and(|(id, _)| id != "plague" && !self.diseases.contains_key(id))
        {
            return false;
        }
        let mut next = self.clone();
        for (id, track) in &mut next.diseases {
            let choice = fixed.and_then(|(name, state)| (name == id).then_some(state));
            if track.cells[cell].take_membership(choice).is_none() {
                return false;
            }
        }
        let choice = fixed.and_then(|(id, state)| (id == "plague").then_some(state));
        if next.plague[cell].take_membership(choice).is_none() {
            return false;
        }
        *self = next;
        true
    }

    /// Add one live newborn as susceptible in every infectious condition.
    /// Returns false without mutation if the state is uninitialized or a count overflows.
    pub fn add_newborn(&mut self, sex: crate::population::Sex) -> bool {
        if self.diseases.is_empty() {
            return false;
        }
        let mut next = self.clone();
        let index = crate::deaths::DeathPlans::index(sex, crate::population::Stage::Infant);
        for track in next.diseases.values_mut() {
            if !track.cells[index].put_membership(0) {
                return false;
            }
        }
        if !next.plague[index].put_membership(0) {
            return false;
        }
        *self = next;
        true
    }

    /// Move one anonymous person's independent disease memberships between cells.
    /// Allocation carries belong to the source cell and are committed only if
    /// every condition and the destination can accept the person.
    pub fn move_person(&mut self, from: usize, to: usize) -> bool {
        self.move_person_fixed(from, to, None)
    }

    /// Move one person while fixing one chosen disease state, without advancing
    /// that condition's allocation carry. `plague` names its shared condition.
    pub fn move_person_fixed(
        &mut self,
        from: usize,
        to: usize,
        fixed: Option<(&str, usize)>,
    ) -> bool {
        if from >= 10
            || to >= 10
            || from == to
            || self.diseases.is_empty()
            || fixed.is_some_and(|(id, _)| id != "plague" && !self.diseases.contains_key(id))
        {
            return false;
        }
        let mut next = self.clone();
        for (id, track) in &mut next.diseases {
            let choice = fixed.and_then(|(name, state)| (name == id).then_some(state));
            let Some(state) = track.cells[from].take_membership(choice) else {
                return false;
            };
            if !track.cells[to].put_membership(state) {
                return false;
            }
        }
        let choice = fixed.and_then(|(id, state)| (id == "plague").then_some(state));
        let Some(state) = next.plague[from].take_membership(choice) else {
            return false;
        };
        if !next.plague[to].put_membership(state) {
            return false;
        }
        *self = next;
        true
    }

    /// Transfer one person's disease memberships between populations, leaving carries at the source.
    /// Both states must contain the same disease rows. Returns false without mutation on failure.
    pub fn transfer_person_to(&mut self, destination: &mut Self, cell: usize) -> bool {
        if cell >= 10
            || self.diseases.is_empty()
            || self.diseases.keys().ne(destination.diseases.keys())
        {
            return false;
        }
        let mut source = self.clone();
        let mut target = destination.clone();
        for (id, track) in &mut source.diseases {
            let Some(selected) = track.cells[cell].take_membership(None) else {
                return false;
            };
            let Some(other) = target.diseases.get_mut(id) else {
                return false;
            };
            if !other.cells[cell].put_membership(selected) {
                return false;
            }
        }
        let Some(selected) = source.plague[cell].take_membership(None) else {
            return false;
        };
        if !target.plague[cell].put_membership(selected) {
            return false;
        }
        *self = source;
        *destination = target;
        true
    }

    /// Select and restore a person in the same cell, advancing the independent
    /// allocation carries while preserving each membership's count.
    pub fn touch_person_fixed(&mut self, cell: usize, fixed: Option<(&str, usize)>) -> bool {
        if cell >= 10
            || self.diseases.is_empty()
            || fixed.is_some_and(|(id, _)| id != "plague" && !self.diseases.contains_key(id))
        {
            return false;
        }
        let mut next = self.clone();
        for (id, track) in &mut next.diseases {
            let choice = fixed.and_then(|(name, state)| (name == id).then_some(state));
            let Some(state) = track.cells[cell].take_membership(choice) else {
                return false;
            };
            if !track.cells[cell].put_membership(state) {
                return false;
            }
        }
        let choice = fixed.and_then(|(id, state)| (id == "plague").then_some(state));
        let Some(state) = next.plague[cell].take_membership(choice) else {
            return false;
        };
        if !next.plague[cell].put_membership(state) {
            return false;
        }
        *self = next;
        true
    }

    /// Anonymous adult men and women at home, if the disease state is initialized.
    ///
    /// # Errors
    /// Refuses inconsistent condition totals or overflow.
    pub fn home_adults(&self) -> Result<Option<crate::SexCounts>, String> {
        if self.diseases.is_empty() {
            return Ok(None);
        }
        let mut result = crate::SexCounts::default();
        for sex in [crate::population::Sex::Man, crate::population::Sex::Woman] {
            let index = crate::deaths::DeathPlans::index(sex, crate::population::Stage::Adult);
            let plague = &self.plague[index];
            let total = [
                plague.susceptible,
                plague.bubonic,
                plague.pneumonic,
                plague.immune,
            ]
            .into_iter()
            .try_fold(0_u64, u64::checked_add)
            .ok_or("disease count overflow")?;
            for track in self.diseases.values() {
                let cell = &track.cells[index];
                let sum = [cell.susceptible, cell.infected, cell.immune]
                    .into_iter()
                    .try_fold(0_u64, u64::checked_add)
                    .ok_or("disease count overflow")?;
                if sum != total {
                    return Err("disease condition totals disagree".into());
                }
            }
            match sex {
                crate::population::Sex::Man => result.men = total,
                crate::population::Sex::Woman => result.women = total,
            }
        }
        Ok(Some(result))
    }
}

impl Canonical for DiseaseStates {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.diseases.encode(out)?;
        for value in self.plague_introduction_ppm {
            value.encode(out)?;
        }
        for cell in &self.plague {
            cell.encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let diseases = BTreeMap::decode(input)?;
        let plague_introduction_ppm = [u32::decode(input)?, u32::decode(input)?];
        if plague_introduction_ppm
            .iter()
            .any(|value| *value > 1_000_000)
        {
            return Err(CanonicalError::BadTag {
                ty: "plague introduction",
                tag: 0,
            });
        }
        let mut plague = std::array::from_fn(|_| PlagueCell::default());
        for cell in &mut plague {
            *cell = PlagueCell::decode(input)?;
        }
        Ok(Self {
            diseases: diseases.into(),
            plague_introduction_ppm,
            plague: plague.into(),
        })
    }
}

/// A saved fractional person owed by one disease flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowCarry(ExactRatio);

impl Default for FlowCarry {
    fn default() -> Self {
        Self(ExactRatio::ZERO)
    }
}

impl FlowCarry {
    /// Commit an expected count against the current source, dropping blocked whole people.
    /// Returns none without mutation for a negative expectation.
    pub fn take(&mut self, expectation: &ExactRatio, source: u64) -> Option<u64> {
        if expectation < &ExactRatio::ZERO {
            return None;
        }
        let total = &self.0 + expectation;
        let whole = total.to_integer();
        let taken = u64::try_from(whole.clone()).unwrap_or(u64::MAX).min(source);
        self.0 = total - ExactRatio::from_integer(whole);
        Some(taken)
    }
}

impl Canonical for FlowCarry {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        crate::population::encode_signed(&self.0, out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let value = crate::population::decode_signed(input)?;
        if value < ExactRatio::ZERO || value >= ExactRatio::ONE {
            return Err(CanonicalError::BadTag {
                ty: "disease flow carry",
                tag: 0,
            });
        }
        Ok(Self(value))
    }
}

/// Exclusive susceptible, infected and immune people at home in one cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiseaseCell {
    /// Susceptible people.
    pub susceptible: u64,
    /// Infected people, including those whose death credit has not landed.
    pub infected: u64,
    /// Immune people.
    pub immune: u64,
    infection: FlowCarry,
    recovery: FlowCarry,
    waning: FlowCarry,
    disability: FlowCarry,
    allocation: crate::population::Allocation,
}

impl Default for DiseaseCell {
    fn default() -> Self {
        Self {
            susceptible: 0,
            infected: 0,
            immune: 0,
            infection: FlowCarry::default(),
            recovery: FlowCarry::default(),
            waning: FlowCarry::default(),
            disability: FlowCarry::default(),
            allocation: crate::population::Allocation::new(3),
        }
    }
}

/// Daily expected flows computed from the start-of-day snapshot, in people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyFlows {
    /// New infections.
    pub infections: ExactRatio,
    /// Survivors recovering from infection.
    pub recoveries: ExactRatio,
    /// Immune people whose immunity wanes.
    pub waning: ExactRatio,
    /// Whether recovery confers immunity.
    pub immunity: bool,
}

/// Plague's mutually exclusive at-home states for one population cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlagueCell {
    /// People susceptible to both forms.
    pub susceptible: u64,
    /// People infected with bubonic plague.
    pub bubonic: u64,
    /// People infected with pneumonic plague.
    pub pneumonic: u64,
    /// People immune to both forms.
    pub immune: u64,
    carries: [FlowCarry; 6],
    allocation: crate::population::Allocation,
}

impl Default for PlagueCell {
    fn default() -> Self {
        Self {
            susceptible: 0,
            bubonic: 0,
            pneumonic: 0,
            immune: 0,
            carries: std::array::from_fn(|_| FlowCarry::default()),
            allocation: crate::population::Allocation::new(4),
        }
    }
}

fn take_state(
    allocation: &mut crate::population::Allocation,
    counts: &mut [u64],
    fixed: Option<usize>,
) -> Option<usize> {
    if let Some(state) = fixed {
        let count = counts.get_mut(state)?;
        *count = count.checked_sub(1)?;
        Some(state)
    } else {
        allocation.take(counts)
    }
}

/// One ordered transition in the shared plague condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlagueTransition {
    /// Susceptible to bubonic.
    BubonicInfection,
    /// Susceptible to pneumonic.
    PneumonicInfection,
    /// Pneumonic to immune.
    PneumonicRecovery,
    /// Immune to susceptible.
    Waning,
}

impl PlagueCell {
    /// Start a cell with the supplied mutually exclusive counts.
    #[must_use]
    pub fn new(susceptible: u64, bubonic: u64, pneumonic: u64, immune: u64) -> Self {
        Self {
            susceptible,
            bubonic,
            pneumonic,
            immune,
            ..Self::default()
        }
    }
    /// Remove one member, optionally fixing a state: susceptible, bubonic, pneumonic, immune.
    pub fn take_membership(&mut self, fixed: Option<usize>) -> Option<usize> {
        let mut counts = [self.susceptible, self.bubonic, self.pneumonic, self.immune];
        let state = take_state(&mut self.allocation, &mut counts, fixed)?;
        [self.susceptible, self.bubonic, self.pneumonic, self.immune] = counts;
        Some(state)
    }

    /// Restore a chosen member without rerolling its allocation.
    pub fn put_membership(&mut self, state: usize) -> bool {
        let target = match state {
            0 => &mut self.susceptible,
            1 => &mut self.bubonic,
            2 => &mut self.pneumonic,
            3 => &mut self.immune,
            _ => return false,
        };
        let Some(value) = target.checked_add(1) else {
            return false;
        };
        *target = value;
        true
    }

    /// Commit the bubonic survivor carry while leaving those survivors infected.
    pub fn reserve_bubonic_survivors(&mut self, expected: &ExactRatio) -> Option<u64> {
        self.carries[2].take(expected, self.bubonic)
    }

    /// Allocate pneumonic turnings from whole committed bubonic survivors.
    pub fn survivor_turnings(&mut self, survivors: u64, share_pm: u16) -> Option<u64> {
        if share_pm > 1000 {
            return None;
        }
        let expected = ExactRatio::new(BigInt::from(survivors) * share_pm, 1000.into());
        self.carries[3].take(&expected, survivors.min(self.bubonic))
    }

    /// Move selected bubonic survivors to pneumonic infection without advancing a carry.
    pub fn turn_fixed(&mut self, count: u64) -> bool {
        let Some(source) = self.bubonic.checked_sub(count) else {
            return false;
        };
        let Some(target) = self.pneumonic.checked_add(count) else {
            return false;
        };
        self.bubonic = source;
        self.pneumonic = target;
        true
    }

    /// Recover selected bubonic survivors to immunity without advancing a carry.
    pub fn recover_bubonic_fixed(&mut self, count: u64) -> bool {
        let Some(source) = self.bubonic.checked_sub(count) else {
            return false;
        };
        let Some(target) = self.immune.checked_add(count) else {
            return false;
        };
        self.bubonic = source;
        self.immune = target;
        true
    }
    /// Commit one transition against its live source and return the people moved.
    pub fn commit(&mut self, transition: PlagueTransition, expected: &ExactRatio) -> Option<u64> {
        let (carry, from, to) = match transition {
            PlagueTransition::BubonicInfection => (0, 0, 1),
            PlagueTransition::PneumonicInfection => (1, 0, 2),
            PlagueTransition::PneumonicRecovery => (4, 2, 3),
            PlagueTransition::Waning => (5, 3, 0),
        };
        let mut next = self.clone();
        let mut counts = [next.susceptible, next.bubonic, next.pneumonic, next.immune];
        let moved = next.carries[carry].take(expected, counts[from])?;
        counts[from] -= moved;
        counts[to] = counts[to].checked_add(moved)?;
        [next.susceptible, next.bubonic, next.pneumonic, next.immune] = counts;
        *self = next;
        Some(moved)
    }
}

impl Canonical for PlagueCell {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.susceptible.encode(out)?;
        self.bubonic.encode(out)?;
        self.pneumonic.encode(out)?;
        self.immune.encode(out)?;
        for carry in &self.carries {
            carry.encode(out)?;
        }
        self.allocation.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let susceptible = u64::decode(input)?;
        let bubonic = u64::decode(input)?;
        let pneumonic = u64::decode(input)?;
        let immune = u64::decode(input)?;
        let mut carries = std::array::from_fn(|_| FlowCarry::default());
        for carry in &mut carries {
            *carry = FlowCarry::decode(input)?;
        }
        let allocation = crate::population::Allocation::decode(input)?;
        if allocation.state_count() != 4 {
            return Err(CanonicalError::BadTag {
                ty: "plague allocation",
                tag: 0,
            });
        }
        Ok(Self {
            susceptible,
            bubonic,
            pneumonic,
            immune,
            carries,
            allocation,
        })
    }
}

impl DiseaseCell {
    /// Start a cell with the supplied mutually exclusive counts.
    #[must_use]
    pub fn new(susceptible: u64, infected: u64, immune: u64) -> Self {
        Self {
            susceptible,
            infected,
            immune,
            ..Self::default()
        }
    }
    /// Remove one member, optionally fixing susceptible, infected or immune state (0, 1, 2).
    pub fn take_membership(&mut self, fixed: Option<usize>) -> Option<usize> {
        let mut counts = [self.susceptible, self.infected, self.immune];
        let state = take_state(&mut self.allocation, &mut counts, fixed)?;
        [self.susceptible, self.infected, self.immune] = counts;
        Some(state)
    }

    /// Restore a chosen member without rerolling its allocation.
    pub fn put_membership(&mut self, state: usize) -> bool {
        let target = match state {
            0 => &mut self.susceptible,
            1 => &mut self.infected,
            2 => &mut self.immune,
            _ => return false,
        };
        let Some(value) = target.checked_add(1) else {
            return false;
        };
        *target = value;
        true
    }
    /// Commit new infections against the live susceptible pool, returning the people moved.
    pub fn commit_infections(&mut self, expected: &ExactRatio) -> Option<u64> {
        let mut next = self.clone();
        let count = next.infection.take(expected, next.susceptible)?;
        next.susceptible -= count;
        next.infected = next.infected.checked_add(count)?;
        *self = next;
        Some(count)
    }

    /// Commit surviving recoveries against the live infected pool.
    pub fn commit_recoveries(&mut self, expected: &ExactRatio, immunity: bool) -> Option<u64> {
        let mut next = self.clone();
        let count = next.reserve_recoveries(expected)?;
        if !next.recover_fixed(count, immunity) {
            return None;
        }
        *self = next;
        Some(count)
    }

    /// Commit the recovery carry and return its live-capped whole survivors,
    /// leaving them infected until disability selection is complete.
    pub fn reserve_recoveries(&mut self, expected: &ExactRatio) -> Option<u64> {
        self.recovery.take(expected, self.infected)
    }

    /// Move a previously selected number of infected survivors to their recovered state.
    pub fn recover_fixed(&mut self, count: u64, immunity: bool) -> bool {
        let Some(infected) = self.infected.checked_sub(count) else {
            return false;
        };
        let target = if immunity {
            &mut self.immune
        } else {
            &mut self.susceptible
        };
        let Some(value) = target.checked_add(count) else {
            return false;
        };
        *target = value;
        self.infected = infected;
        true
    }

    /// Commit waning against the live immune pool.
    pub fn commit_waning(&mut self, expected: &ExactRatio) -> Option<u64> {
        let mut next = self.clone();
        let count = next.waning.take(expected, next.immune)?;
        next.immune -= count;
        next.susceptible = next.susceptible.checked_add(count)?;
        *self = next;
        Some(count)
    }

    /// Allocate disability among this day's surviving recoveries, limited to
    /// those still available to move. Whole blocked events are dropped.
    pub fn survivor_disabilities(
        &mut self,
        survivors: u64,
        available: u64,
        share_pm: u16,
    ) -> Option<u64> {
        if share_pm > 1000 {
            return None;
        }
        let expected = ExactRatio::new(BigInt::from(survivors) * share_pm, 1000.into());
        self.disability.take(&expected, survivors.min(available))
    }

    /// Apply snapshot expectations in infection, recovery, waning order against live counts.
    /// Returns false with no mutation on negative values or arithmetic overflow.
    pub fn apply(&mut self, flows: &DailyFlows) -> bool {
        let mut next = self.clone();
        if next.commit_infections(&flows.infections).is_none()
            || next
                .commit_recoveries(&flows.recoveries, flows.immunity)
                .is_none()
            || next.commit_waning(&flows.waning).is_none()
        {
            return false;
        }
        *self = next;
        true
    }
}

impl Canonical for DiseaseCell {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.susceptible.encode(out)?;
        self.infected.encode(out)?;
        self.immune.encode(out)?;
        self.infection.encode(out)?;
        self.recovery.encode(out)?;
        self.waning.encode(out)?;
        self.disability.encode(out)?;
        self.allocation.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let cell = Self {
            susceptible: u64::decode(input)?,
            infected: u64::decode(input)?,
            immune: u64::decode(input)?,
            infection: FlowCarry::decode(input)?,
            recovery: FlowCarry::decode(input)?,
            waning: FlowCarry::decode(input)?,
            disability: FlowCarry::decode(input)?,
            allocation: crate::population::Allocation::decode(input)?,
        };
        if cell.allocation.state_count() != 3 {
            return Err(CanonicalError::BadTag {
                ty: "disease allocation",
                tag: 0,
            });
        }
        Ok(cell)
    }
}

mod factors;
mod opening;
pub use factors::{
    DailyFactors, daily_factors, daily_factors_precise, expectations, work_share_ppm,
};
#[cfg(test)]
use factors::{exact_fatal_share, one_plus_scaled};
pub use opening::{OpeningCell, OpeningDisease, opening_allocation, seed_opening, seed_place};

#[cfg(test)]
mod tests;
