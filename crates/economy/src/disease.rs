//! Exact daily infectious-disease state transitions.

use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::BigInt;
use num_rational::BigRational;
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

/// Allocate a place-wide opening share to its ordered cells by largest remainder.
///
/// `shares_ppm` are per-cell millionths; `caps` are the remaining eligible people
/// after earlier opening states. `draw_ppm` is a seeded draw in 0..1,000,000.
/// Returns none without mutation for invalid dimensions or arithmetic overflow.
#[must_use]
pub fn opening_allocation(
    people: &[u64],
    shares_ppm: &[u32],
    caps: &[u64],
    draw_ppm: u32,
) -> Option<Vec<u64>> {
    const MILLION: u128 = 1_000_000;
    if people.len() != shares_ppm.len()
        || people.len() != caps.len()
        || draw_ppm >= 1_000_000
        || shares_ppm.iter().any(|share| *share > 1_000_000)
        || people.iter().zip(caps).any(|(n, cap)| cap > n)
    {
        return None;
    }
    let quotas = people
        .iter()
        .zip(shares_ppm)
        .map(|(&n, &share)| u128::from(n) * u128::from(share))
        .collect::<Vec<_>>();
    let sum = quotas
        .iter()
        .try_fold(0_u128, |total, value| total.checked_add(*value))?;
    let target = sum / MILLION + u128::from(u128::from(draw_ppm) < sum % MILLION);
    let capacity = caps
        .iter()
        .try_fold(0_u128, |total, &cap| total.checked_add(u128::from(cap)))?;
    let target = target.min(capacity);
    let mut counts = quotas
        .iter()
        .zip(caps)
        .map(|(&quota, &cap)| u64::try_from((quota / MILLION).min(u128::from(cap))).ok())
        .collect::<Option<Vec<_>>>()?;
    let allocated = counts.iter().map(|&n| u128::from(n)).sum::<u128>();
    let mut left = target.checked_sub(allocated)?;
    let mut order = (0..people.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| {
        (quotas[b] % MILLION)
            .cmp(&(quotas[a] % MILLION))
            .then_with(|| a.cmp(&b))
    });
    while left > 0 {
        let active = order
            .iter()
            .copied()
            .filter(|&index| counts[index] < caps[index])
            .collect::<Vec<_>>();
        if active.is_empty() {
            return None;
        }
        let rounds = left / u128::try_from(active.len()).ok()?;
        if rounds > 0 {
            let max_rounds = active
                .iter()
                .map(|&index| caps[index] - counts[index])
                .min()?;
            let step = u64::try_from(rounds.min(u128::from(max_rounds))).ok()?;
            for &index in &active {
                counts[index] += step;
            }
            left -= u128::from(step) * u128::try_from(active.len()).ok()?;
        } else {
            for &index in &active {
                if left == 0 {
                    break;
                }
                counts[index] += 1;
                left -= 1;
            }
        }
    }
    Some(counts)
}

/// One anonymous opening cell, in stage, sex, then pop order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpeningCell {
    /// Anonymous people in this cell, before anyone leaves.
    pub people: u64,
    /// Life stage of the cell.
    pub stage: crate::population::Stage,
}

/// Opening disease state for one row and all ordered cells of a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpeningDisease {
    /// Stable disease id.
    pub id: String,
    /// Local introduction after seeded noise and place-size or port bonus.
    pub introduction_pm: u16,
    /// Exclusive at-home counts, in the input cell order.
    pub cells: Vec<DiseaseCell>,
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
    pub diseases: BTreeMap<String, DiseaseTrack>,
    /// Plague introduction for bubonic and pneumonic forms.
    pub plague_introduction_ppm: [u32; 2],
    /// The ten shared plague cells.
    pub plague: [PlagueCell; 10],
}

impl Default for DiseaseStates {
    fn default() -> Self {
        Self {
            diseases: BTreeMap::new(),
            plague_introduction_ppm: [0; 2],
            plague: std::array::from_fn(|_| PlagueCell::default()),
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
            diseases,
            plague_introduction_ppm,
            plague,
        })
    }
}

/// Seed a place's disease rows, rounding each state's total across its cells.
/// The caller orders cells by stage, sex, then pop and uses the same returned
/// stream for noise and fractional draws. Away people must leave afterwards.
///
/// # Errors
/// Refuses invalid rules or arithmetic that cannot be represented.
pub fn seed_opening(
    rows: &[crate::disease_data::Disease],
    cells: &[OpeningCell],
    stream: &mut ck_sim::Stream,
    large_or_port: bool,
) -> Result<Vec<OpeningDisease>, String> {
    let people: Vec<u64> = cells.iter().map(|cell| cell.people).collect();
    let stage_index = |stage| match stage {
        crate::population::Stage::Infant => 0,
        crate::population::Stage::Child => 1,
        crate::population::Stage::Adult | crate::population::Stage::Disabled => 2,
        crate::population::Stage::Elder => 3,
    };
    let mut result = Vec::with_capacity(rows.len());
    for row in rows {
        let noise = i64::try_from(stream.below(201).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
            - 100;
        let introduction =
            (i64::from(row.ireland_introduction_pm) + noise + if large_or_port { 50 } else { 0 })
                .clamp(0, 1000);
        let infection_shares = cells
            .iter()
            .map(|cell| row.start_infected_ppm[stage_index(cell.stage)])
            .collect::<Vec<_>>();
        let infection_draw = u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let infected = opening_allocation(&people, &infection_shares, &people, infection_draw)
            .ok_or("invalid opening infection allocation")?;
        let immune_shares = cells
            .iter()
            .map(|cell| u32::from(row.start_immune_pm[stage_index(cell.stage)]) * 1000)
            .collect::<Vec<_>>();
        let remaining = people
            .iter()
            .zip(&infected)
            .map(|(n, infected)| n - infected)
            .collect::<Vec<_>>();
        let immune_draw = u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let immune = opening_allocation(&people, &immune_shares, &remaining, immune_draw)
            .ok_or("invalid opening immunity allocation")?;
        let seeded = people
            .iter()
            .zip(infected)
            .zip(immune)
            .map(|((&n, infected), immune)| {
                DiseaseCell::new(n - infected - immune, infected, immune)
            })
            .collect();
        result.push(OpeningDisease {
            id: row.id.clone(),
            introduction_pm: u16::try_from(introduction).map_err(|e| e.to_string())?,
            cells: seeded,
        });
    }
    Ok(result)
}

/// Seed every pop in one place from its anonymous cells, before away people leave.
///
/// # Errors
/// Refuses inconsistent plague starts or invalid seeding arithmetic.
pub fn seed_place(
    rows: &[crate::disease_data::Disease],
    anonymous: &[crate::population::Population],
    stream: &mut ck_sim::Stream,
    large_or_port: bool,
) -> Result<Vec<DiseaseStates>, String> {
    use crate::population::{Sex, Stage};
    let stages = [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ];
    let mut positions = Vec::new();
    let mut cells = Vec::new();
    for stage in stages {
        for sex in [Sex::Man, Sex::Woman] {
            for (pop, population) in anonymous.iter().enumerate() {
                positions.push((pop, crate::deaths::DeathPlans::index(sex, stage)));
                cells.push(OpeningCell {
                    people: population.cell_count(sex, stage),
                    stage,
                });
            }
        }
    }
    let seeded = seed_opening(rows, &cells, stream, large_or_port)?;
    let mut pop_results = vec![DiseaseStates::default(); anonymous.len()];
    for row in seeded {
        if row.id == "plague_bubonic" || row.id == "plague_pneumonic" {
            let form = usize::from(row.id == "plague_pneumonic");
            for (position, cell) in positions.iter().zip(row.cells) {
                if cell.infected != 0 || cell.immune != 0 {
                    return Err("opening plague must be absent".into());
                }
                let state = &mut pop_results[position.0];
                state.plague_introduction_ppm[form] = u32::from(row.introduction_pm) * 1000;
                state.plague[position.1].susceptible = cell.susceptible;
            }
        } else {
            for (position, cell) in positions.iter().zip(row.cells) {
                let track = pop_results[position.0]
                    .diseases
                    .entry(row.id.clone())
                    .or_insert_with(|| DiseaseTrack {
                        introduction_ppm: u32::from(row.introduction_pm) * 1000,
                        cells: std::array::from_fn(|_| DiseaseCell::default()),
                    });
                track.cells[position.1] = cell;
            }
        }
    }
    Ok(pop_results)
}

/// A saved fractional person owed by one disease flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowCarry(BigRational);

impl Default for FlowCarry {
    fn default() -> Self {
        Self(BigRational::from_integer(0.into()))
    }
}

impl FlowCarry {
    /// Commit an expected count against the current source, dropping blocked whole people.
    /// Returns none without mutation for a negative expectation.
    pub fn take(&mut self, expectation: &BigRational, source: u64) -> Option<u64> {
        if expectation < &BigRational::from_integer(0.into()) {
            return None;
        }
        let total = &self.0 + expectation;
        let whole = total.to_integer();
        let taken = u64::try_from(whole.clone()).unwrap_or(u64::MAX).min(source);
        self.0 = total - BigRational::from_integer(whole);
        Some(taken)
    }
}

impl Canonical for FlowCarry {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        crate::population::encode_signed(&self.0, out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let value = crate::population::decode_signed(input)?;
        if value < BigRational::from_integer(0.into())
            || value >= BigRational::from_integer(1.into())
        {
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
    pub infections: BigRational,
    /// Survivors recovering from infection.
    pub recoveries: BigRational,
    /// Immune people whose immunity wanes.
    pub waning: BigRational,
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
    pub fn reserve_bubonic_survivors(&mut self, expected: &BigRational) -> Option<u64> {
        self.carries[2].take(expected, self.bubonic)
    }

    /// Allocate pneumonic turnings from whole committed bubonic survivors.
    pub fn survivor_turnings(&mut self, survivors: u64, share_pm: u16) -> Option<u64> {
        if share_pm > 1000 {
            return None;
        }
        let expected = BigRational::new(BigInt::from(survivors) * share_pm, 1000.into());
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
    pub fn commit(&mut self, transition: PlagueTransition, expected: &BigRational) -> Option<u64> {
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

/// Working share in millionths from independently distributed sick conditions.
/// Each factor and successive product is rounded to the nearest millionth, halves up.
/// Returns none for an impossible affected count or a penalty above 1000 per-mille.
#[must_use]
pub fn work_share_ppm(adults: u64, conditions: &[(u64, u16)]) -> Option<u32> {
    let mut share = 1_000_000_u128;
    for &(affected, penalty_pm) in conditions {
        if affected > adults || penalty_pm > 1000 {
            return None;
        }
        if adults != 0 {
            let denominator = u128::from(adults);
            let loss = u128::from(affected) * u128::from(penalty_pm) * 1000;
            let numerator = denominator * 1_000_000 - loss;
            let factor = (numerator + denominator / 2) / denominator;
            share = (share * factor + 500_000) / 1_000_000;
        }
    }
    u32::try_from(share).ok()
}

/// Factors used to compute one cell's start-of-day disease expectations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyFactors {
    /// Reproduction number divided by infection duration in days.
    pub beta: BigRational,
    /// This cell's susceptibility multiplier.
    pub susceptibility: BigRational,
    /// Combined season, crowding and cold multipliers.
    pub exposure: BigRational,
    /// Mean infection duration in days.
    pub duration: BigRational,
    /// Fatal share of those leaving infection, already including modifiers.
    pub fatal_share: BigRational,
    /// Immunity duration in days; none means no waning.
    pub wane_days: Option<BigRational>,
    /// Whether recovery confers immunity.
    pub immunity: bool,
}

/// Form one disease cell's exact daily factors from the authored row and snapshot.
/// Returns none for an invalid month, introduction, cold pressure or disease row.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The place and cell snapshot determine these factors."
)]
pub fn daily_factors(
    rules: &crate::disease_data::Diseases,
    row: &crate::disease_data::Disease,
    month: u8,
    sex: crate::population::Sex,
    stage: crate::population::Stage,
    weight_millionths: i64,
    introduction_ppm: u32,
    crowding_pm: u64,
    cold_day: &BigRational,
) -> Option<DailyFactors> {
    daily_factors_precise(
        rules,
        row,
        month,
        sex,
        stage,
        weight_millionths.saturating_mul(1000),
        introduction_ppm,
        crowding_pm,
        cold_day,
    )
}

/// Calculate factors with weight at the full billionth precision used by CK-458.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The place and cell snapshot determine these factors."
)]
pub fn daily_factors_precise(
    rules: &crate::disease_data::Diseases,
    row: &crate::disease_data::Disease,
    month: u8,
    sex: crate::population::Sex,
    stage: crate::population::Stage,
    weight_billionths: i64,
    introduction_ppm: u32,
    crowding_pm: u64,
    cold_day: &BigRational,
) -> Option<DailyFactors> {
    use crate::population::{Sex, Stage};
    let index = match stage {
        Stage::Infant => 0,
        Stage::Child => 1,
        Stage::Adult | Stage::Disabled => 2,
        Stage::Elder => 3,
    };
    if !(1..=12).contains(&month)
        || introduction_ppm > 1_000_000
        || cold_day < &BigRational::from_integer(0.into())
        || row.duration_days_milli == 0
        || row.r0_milli == 0
        || row.introduction_max_pm > 1000
        || row.fatal_pm.iter().any(|&share| share > 1000)
        || !matches!(
            row.immunity.as_str(),
            "lifelong" | "none" | "waning" | "plague"
        )
        || (matches!(row.immunity.as_str(), "waning" | "plague") != (row.wane_days > 0))
    {
        return None;
    }
    let season = *rules
        .seasons
        .get(&row.season)?
        .months
        .get(usize::from(month - 1))?;
    let unit = BigRational::from_integer(1.into());
    let crowding = (unit.clone()
        + BigRational::new(
            BigInt::from(row.crowding_level_pm) * (BigInt::from(crowding_pm) - 1000),
            1_000_000.into(),
        ))
    .max(BigRational::new(1.into(), 2.into()));
    let cold = one_plus_scaled(cold_day, row.cold_level_pm);
    let shortfall =
        (BigInt::from(1_000_000_000) - BigInt::from(weight_billionths)).max(BigInt::from(0));
    let hunger = unit.clone()
        + BigRational::new(
            BigInt::from(row.hunger_level_pm) * shortfall,
            100_000_000_000_u64.into(),
        );
    let protection = unit.clone()
        - BigRational::new(
            (u64::from(introduction_ppm) * u64::from(row.introduction_max_pm)).into(),
            1_000_000_000.into(),
        );
    let sex_factor = if sex == Sex::Woman {
        BigRational::new(row.women_factor_pm.into(), 1000.into())
    } else {
        unit.clone()
    };
    let fatal_share = exact_fatal_share(row.fatal_pm[index], &hunger, &protection, &sex_factor);
    Some(DailyFactors {
        beta: BigRational::new(row.r0_milli.into(), row.duration_days_milli.into()),
        susceptibility: BigRational::new(row.susceptibility_pm[index].into(), 1000.into()),
        exposure: BigRational::new(season.into(), 1000.into()) * crowding * cold,
        duration: BigRational::new(row.duration_days_milli.into(), 1000.into()),
        fatal_share,
        wane_days: (row.wane_days != 0).then(|| BigRational::from_integer(row.wane_days.into())),
        immunity: row.immunity != "none",
    })
}

// Form the sum before reduction; arbitrary-precision integers keep the full input range.
fn one_plus_scaled(value: &BigRational, factor_pm: u16) -> BigRational {
    if let Some(result) = small_one_plus_scaled(value, factor_pm) {
        return result;
    }
    let denominator = value.denom() * BigInt::from(1000);
    BigRational::new(&denominator + value.numer() * factor_pm, denominator)
}

fn small_one_plus_scaled(value: &BigRational, factor_pm: u16) -> Option<BigRational> {
    let denominator = u128::try_from(value.denom()).ok()?.checked_mul(1000)?;
    if denominator == 0 {
        return None;
    }
    let numerator = u128::try_from(value.numer())
        .ok()?
        .checked_mul(u128::from(factor_pm))?
        .checked_add(denominator)?;
    let (mut left, mut right) = (numerator, denominator);
    while right != 0 {
        (left, right) = (right, left % right);
    }
    Some(BigRational::new_raw(
        (numerator / left).into(),
        (denominator / left).into(),
    ))
}

// Combining the factors before reduction keeps the result exact while avoiding intermediate gcds.
fn exact_fatal_share(
    fatal_pm: u16,
    hunger: &BigRational,
    protection: &BigRational,
    sex_factor: &BigRational,
) -> BigRational {
    BigRational::new(
        BigInt::from(fatal_pm) * hunger.numer() * protection.numer() * sex_factor.numer(),
        BigInt::from(1000) * hunger.denom() * protection.denom() * sex_factor.denom(),
    )
    .min(BigRational::from_integer(1.into()))
}

/// Compute flows and expected disease deaths from one start-of-day snapshot.
/// Returns none for negative factors, an invalid fatal share or zero duration.
#[must_use]
pub fn expectations(
    cell: &DiseaseCell,
    factors: &DailyFactors,
    effective_infected: &BigRational,
    place_people: u64,
) -> Option<(DailyFlows, BigRational)> {
    let zero = BigRational::from_integer(0.into());
    let one = BigRational::from_integer(1.into());
    if factors.beta < zero
        || factors.susceptibility < zero
        || factors.exposure < zero
        || factors.duration <= zero
        || factors.fatal_share < zero
        || factors.fatal_share > one
        || effective_infected < &zero
        || factors.wane_days.as_ref().is_some_and(|days| days <= &zero)
    {
        return None;
    }
    let infection = if place_people == 0
        || cell.susceptible == 0
        || effective_infected.numer() == &BigInt::from(0)
    {
        zero.clone()
    } else {
        BigRational::from_integer(cell.susceptible.into())
            * &factors.susceptibility
            * &factors.beta
            * &factors.exposure
            * effective_infected
            / BigInt::from(place_people)
    };
    let (deaths, recoveries) = if cell.infected == 0 {
        (zero.clone(), zero.clone())
    } else {
        let exits = BigRational::from_integer(cell.infected.into()) / &factors.duration;
        (
            &exits * &factors.fatal_share,
            exits * (&one - &factors.fatal_share),
        )
    };
    let waning = if cell.immune == 0 {
        zero
    } else {
        factors.wane_days.as_ref().map_or(zero, |days| {
            BigRational::from_integer(cell.immune.into()) / days
        })
    };
    Some((
        DailyFlows {
            infections: infection,
            recoveries,
            waning,
            immunity: factors.immunity,
        },
        deaths,
    ))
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
    pub fn commit_infections(&mut self, expected: &BigRational) -> Option<u64> {
        let mut next = self.clone();
        let count = next.infection.take(expected, next.susceptible)?;
        next.susceptible -= count;
        next.infected = next.infected.checked_add(count)?;
        *self = next;
        Some(count)
    }

    /// Commit surviving recoveries against the live infected pool.
    pub fn commit_recoveries(&mut self, expected: &BigRational, immunity: bool) -> Option<u64> {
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
    pub fn reserve_recoveries(&mut self, expected: &BigRational) -> Option<u64> {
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
    pub fn commit_waning(&mut self, expected: &BigRational) -> Option<u64> {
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
        let expected = BigRational::new(BigInt::from(survivors) * share_pm, 1000.into());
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

#[cfg(test)]
mod tests {
    #[test]
    fn plague_turning_splits_whole_survivors_and_keeps_its_carry() {
        let mut cell = PlagueCell::new(0, 20, 0, 0);
        let survivors = cell.reserve_bubonic_survivors(&q(9, 1)).unwrap();
        assert_eq!(cell.survivor_turnings(survivors, 100), Some(0));
        assert!(cell.recover_bubonic_fixed(survivors));
        let mut bytes = Vec::new();
        cell.encode(&mut bytes).unwrap();
        let mut cell = PlagueCell::decode(&mut Reader::new(&bytes)).unwrap();
        let survivors = cell.reserve_bubonic_survivors(&q(1, 1)).unwrap();
        assert_eq!(cell.survivor_turnings(survivors, 100), Some(1));
        assert!(cell.turn_fixed(1));
        assert_eq!((cell.bubonic, cell.pneumonic, cell.immune), (10, 1, 9));
    }
    #[test]
    fn survivor_split_takes_disabled_people_from_infected_before_recovery() {
        let mut adult = DiseaseCell::new(0, 2, 4);
        let mut disabled = DiseaseCell::new(0, 0, 0);
        let survivors = adult.reserve_recoveries(&q(2, 1)).unwrap();
        let moved = adult
            .survivor_disabilities(survivors, survivors, 500)
            .unwrap();
        assert_eq!((survivors, moved), (2, 1));
        assert_eq!(adult.take_membership(Some(1)), Some(1));
        assert!(disabled.put_membership(1));
        assert!(disabled.recover_fixed(1, true));
        assert!(adult.recover_fixed(survivors - moved, true));
        assert_eq!((adult.infected, adult.immune), (0, 5));
        assert_eq!((disabled.infected, disabled.immune), (0, 1));
        let before = adult.clone();
        assert!(!adult.recover_fixed(1, true));
        assert_eq!(adult, before);
    }
    #[test]
    fn survivor_disability_carry_is_saved_and_respects_the_live_limit() {
        let mut cell = DiseaseCell::new(0, 0, 0);
        assert_eq!(cell.survivor_disabilities(49, 49, 20), Some(0));
        let mut bytes = Vec::new();
        cell.encode(&mut bytes).unwrap();
        let mut restored = DiseaseCell::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(restored.survivor_disabilities(1, 1, 20), Some(1));
        assert_eq!(restored.survivor_disabilities(100, 0, 20), Some(0));
        assert_eq!(restored.survivor_disabilities(1, 1, 20), Some(0));
        let before = restored.clone();
        assert_eq!(restored.survivor_disabilities(1, 1, 1001), None);
        assert_eq!(restored, before);
    }
    #[test]
    fn disability_move_fixes_the_recovered_disease_and_preserves_other_states() {
        let mut states = DiseaseStates::default();
        let mut cells = std::array::from_fn(|_| DiseaseCell::default());
        cells[0] = DiseaseCell::new(1, 1, 0);
        states.diseases.insert(
            "smallpox".into(),
            DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
        states.plague[0] = PlagueCell::new(0, 0, 0, 2);
        assert!(states.move_person_fixed(0, 2, Some(("smallpox", 1))));
        assert_eq!(states.diseases["smallpox"].cells[0].susceptible, 1);
        assert_eq!(states.diseases["smallpox"].cells[2].infected, 1);
        assert_eq!(states.plague[2].immune, 1);
        let before = states.clone();
        assert!(!states.move_person_fixed(0, 2, Some(("smallpox", 1))));
        assert_eq!(states, before);
    }

    #[test]
    fn staged_plague_flows_report_each_form_and_keep_one_susceptible_pool() {
        let mut cell = PlagueCell::new(2, 1, 1, 0);
        assert_eq!(
            cell.commit(PlagueTransition::BubonicInfection, &q(2, 1)),
            Some(2)
        );
        assert_eq!(
            cell.commit(PlagueTransition::PneumonicInfection, &q(2, 1)),
            Some(0)
        );
        let survivors = cell.reserve_bubonic_survivors(&q(2, 1)).unwrap();
        let turn = cell.survivor_turnings(survivors, 500).unwrap();
        assert_eq!(turn, 1);
        assert!(cell.turn_fixed(turn));
        assert!(cell.recover_bubonic_fixed(survivors - turn));
        assert_eq!(
            (cell.susceptible, cell.bubonic, cell.pneumonic, cell.immune),
            (0, 1, 2, 1)
        );
        let before = cell.clone();
        assert_eq!(cell.commit(PlagueTransition::Waning, &q(-1, 1)), None);
        assert_eq!(cell, before);
    }
    #[test]
    fn r8_food_adjusted_flow_carry_stays_bounded_with_changing_daily_ratios() {
        let mut carry = FlowCarry::default();
        for day in 1..=1000 {
            let raw = BigRational::new((day * 71).into(), (day * 73 + 101).into());
            let rounded = crate::food_energy::saved_millionths(&raw).unwrap();
            carry.take(&rounded, 2).unwrap();
            assert!((carry.0.clone() * BigInt::from(1_000_000)).is_integer());
            assert!(carry.0 >= BigRational::from_integer(0.into()));
            assert!(carry.0 < BigRational::from_integer(1.into()));
        }
        let mut bytes = Vec::new();
        carry.encode(&mut bytes).unwrap();
        assert_eq!(FlowCarry::decode(&mut Reader::new(&bytes)).unwrap(), carry);
    }

    #[test]
    fn staged_disease_flows_report_live_counts_and_allow_intervening_moves() {
        let mut cell = DiseaseCell::new(1, 2, 1);
        assert_eq!(cell.commit_infections(&q(9, 4)), Some(1));
        assert_eq!(cell.commit_recoveries(&q(3, 2), true), Some(1));
        assert_eq!((cell.susceptible, cell.infected, cell.immune), (0, 2, 2));
        assert_eq!(cell.take_membership(Some(2)), Some(2));
        assert_eq!(cell.commit_waning(&q(2, 1)), Some(1));
        assert_eq!((cell.susceptible, cell.infected, cell.immune), (1, 2, 0));
        let before = cell.clone();
        assert_eq!(cell.commit_infections(&q(-1, 1)), None);
        assert_eq!(cell, before);
    }
    #[test]
    fn introduction_uses_millionths_without_a_carry_and_blends_movers() {
        assert_eq!(introduction_after_infections(0, 1, 10_000), Some(200));
        assert_eq!(introduction_after_infections(0, 2, 2), Some(1_000_000));
        assert_eq!(introduction_after_infections(123, 0, 0), Some(123));
        assert_eq!(blend_introduction(100, 1, 201, 1), Some(151));
        assert_eq!(blend_introduction(100, 0, 201, 2), Some(201));
        assert_eq!(blend_introduction(1_000_001, 1, 0, 1), None);
        let mut states = DiseaseStates::default();
        states.diseases.insert(
            "smallpox".into(),
            DiseaseTrack {
                introduction_ppm: 900_123,
                cells: std::array::from_fn(|_| DiseaseCell::default()),
            },
        );
        states.plague_introduction_ppm = [123_456, 999_999];
        let mut bytes = Vec::new();
        states.encode(&mut bytes).unwrap();
        let restored = DiseaseStates::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(restored, states);
    }
    #[test]
    fn daily_disease_factors_follow_weight_introduction_season_crowding_and_cold() {
        use crate::population::{Sex, Stage};
        let rules = crate::disease_data::Diseases::parse(include_str!(
            "../../../assets/game/diseases.toml"
        ))
        .unwrap();
        let pneumonia = rules
            .disease
            .iter()
            .find(|row| row.id == "pneumonia")
            .unwrap();
        let factors = daily_factors(
            &rules,
            pneumonia,
            1,
            Sex::Woman,
            Stage::Adult,
            800_000,
            1_000_000,
            1500,
            &q(1, 2),
        )
        .unwrap();
        assert_eq!(factors.beta, q(1, 15));
        assert_eq!(factors.exposure, q(27, 8));
        assert_eq!(factors.fatal_share, q(81, 200));
        assert_eq!(factors.duration, q(15, 1));
        assert!(!factors.immunity);
        let severe = daily_factors(
            &rules,
            pneumonia,
            1,
            Sex::Man,
            Stage::Elder,
            0,
            0,
            0,
            &q(0, 1),
        )
        .unwrap();
        assert_eq!(severe.exposure, q(9, 10));
        assert_eq!(severe.fatal_share, q(1, 1));
        let fractional = daily_factors(
            &rules,
            pneumonia,
            1,
            Sex::Man,
            Stage::Adult,
            1_000_000,
            500_001,
            1000,
            &q(0, 1),
        )
        .unwrap();
        assert_eq!(fractional.fatal_share, q(28_499_997, 200_000_000));
        let sub_millionth_weight = daily_factors_precise(
            &rules,
            pneumonia,
            1,
            Sex::Man,
            Stage::Adult,
            999_999_999,
            500_001,
            1000,
            &q(0, 1),
        )
        .unwrap();
        assert!(sub_millionth_weight.fatal_share > fractional.fatal_share);
        assert!(
            daily_factors(
                &rules,
                pneumonia,
                0,
                Sex::Woman,
                Stage::Adult,
                800_000,
                1_000_000,
                1500,
                &q(1, 2)
            )
            .is_none()
        );
    }
    #[test]
    fn death_fixes_its_infected_pool_and_allocates_other_diseases_atomically() {
        use super::{DiseaseCell, DiseaseStates, DiseaseTrack, PlagueCell};
        let mut states = DiseaseStates::default();
        for (name, counts) in [("smallpox", (1, 1, 0)), ("influenza", (0, 0, 2))] {
            let mut cells = std::array::from_fn(|_| DiseaseCell::default());
            cells[0] = DiseaseCell::new(counts.0, counts.1, counts.2);
            states.diseases.insert(
                name.into(),
                DiseaseTrack {
                    introduction_ppm: 0,
                    cells,
                },
            );
        }
        states.plague[0] = PlagueCell::new(2, 0, 0, 0);
        assert!(states.remove_person(0, Some(("smallpox", 1))));
        assert_eq!(states.diseases["smallpox"].cells[0].infected, 0);
        assert_eq!(states.diseases["smallpox"].cells[0].susceptible, 1);
        assert_eq!(states.diseases["influenza"].cells[0].immune, 1);
        assert_eq!(states.plague[0].susceptible, 1);
        let before = states.clone();
        assert!(!states.remove_person(0, Some(("smallpox", 1))));
        assert_eq!(states, before);
        assert!(!states.remove_person(0, Some(("unknown", 1))));
        assert_eq!(states, before);
        states.plague[0] = PlagueCell::new(0, 0, 1, 0);
        assert!(states.remove_person(0, Some(("plague", 2))));
        assert_eq!(states.plague[0].pneumonic, 0);
        assert_eq!(states.diseases["smallpox"].cells[0].susceptible, 0);
    }
    #[test]
    fn live_newborn_enters_each_infectious_condition_as_susceptible_atomically() {
        use super::{DiseaseCell, DiseaseStates, DiseaseTrack, PlagueCell};
        use crate::population::{Sex, Stage};
        let boy = crate::deaths::DeathPlans::index(Sex::Man, Stage::Infant);
        let girl = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Infant);
        let mut states = DiseaseStates::default();
        for id in ["smallpox", "measles"] {
            states.diseases.insert(
                id.into(),
                DiseaseTrack {
                    introduction_ppm: 0,
                    cells: std::array::from_fn(|_| DiseaseCell::default()),
                },
            );
        }
        assert!(states.add_newborn(Sex::Woman));
        for track in states.diseases.values() {
            assert_eq!(track.cells[girl].susceptible, 1);
            assert_eq!(track.cells[boy].susceptible, 0);
        }
        assert_eq!(states.plague[girl].susceptible, 1);
        states.plague[girl] = PlagueCell::new(u64::MAX, 0, 0, 0);
        let before = states.clone();
        assert!(!states.add_newborn(Sex::Woman));
        assert_eq!(states, before);
    }

    #[test]
    fn movement_transfers_disease_memberships_and_keeps_carries_at_the_source() {
        let mut source = DiseaseStates::default();
        let mut cells = std::array::from_fn(|_| DiseaseCell::default());
        cells[4] = DiseaseCell::new(0, 1, 0);
        source.diseases.insert(
            "smallpox".into(),
            DiseaseTrack {
                introduction_ppm: 200_000,
                cells,
            },
        );
        source.plague[4] = PlagueCell::new(0, 1, 0, 0);
        let mut destination = DiseaseStates::default();
        destination.diseases.insert(
            "smallpox".into(),
            DiseaseTrack {
                introduction_ppm: 800_000,
                cells: std::array::from_fn(|_| DiseaseCell::default()),
            },
        );
        assert!(source.transfer_person_to(&mut destination, 4));
        assert_eq!(source.diseases["smallpox"].cells[4].infected, 0);
        assert_eq!(destination.diseases["smallpox"].cells[4].infected, 1);
        assert_eq!(destination.plague[4].bubonic, 1);
        assert_eq!(source.diseases["smallpox"].introduction_ppm, 200_000);
        assert_eq!(destination.diseases["smallpox"].introduction_ppm, 800_000);
        let (before_source, before_destination) = (source.clone(), destination.clone());
        assert!(!source.transfer_person_to(&mut destination, 4));
        assert_eq!((source, destination), (before_source, before_destination));
        let mut mixed = DiseaseStates::default();
        let mut cells = std::array::from_fn(|_| DiseaseCell::default());
        cells[4] = DiseaseCell::new(1, 1, 0);
        mixed.diseases.insert(
            "smallpox".into(),
            DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
        mixed.plague[4] = PlagueCell::new(2, 0, 0, 0);
        let mut empty = DiseaseStates::default();
        empty.diseases.insert(
            "smallpox".into(),
            DiseaseTrack {
                introduction_ppm: 0,
                cells: std::array::from_fn(|_| DiseaseCell::default()),
            },
        );
        assert!(mixed.transfer_person_to(&mut empty, 4));
        assert_ne!(
            mixed.diseases["smallpox"].cells[4].allocation,
            DiseaseCell::default().allocation
        );
        assert_eq!(
            empty.diseases["smallpox"].cells[4].allocation,
            DiseaseCell::default().allocation
        );
    }

    #[test]
    fn ageing_moves_every_disease_membership_and_rolls_back_a_failed_move() {
        use super::{DiseaseCell, DiseaseStates, DiseaseTrack, PlagueCell};
        let mut states = DiseaseStates::default();
        let mut cells = std::array::from_fn(|_| DiseaseCell::default());
        cells[0] = DiseaseCell::new(0, 1, 0);
        states.diseases.insert(
            "smallpox".into(),
            DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
        states.plague[0] = PlagueCell::new(0, 0, 0, 1);
        assert!(states.move_person(0, 2));
        assert_eq!(states.diseases["smallpox"].cells[2].infected, 1);
        assert_eq!(states.plague[2].immune, 1);
        let after = states.clone();
        assert!(!states.move_person(0, 2));
        assert_eq!(states, after);
        let mut bytes = Vec::new();
        Canonical::encode(&states, &mut bytes).unwrap();
        assert_eq!(
            <DiseaseStates as Canonical>::decode(&mut Reader::new(&bytes)).unwrap(),
            states
        );
    }

    use super::*;
    use num_bigint::BigInt;
    fn q(n: i64, d: i64) -> BigRational {
        BigRational::new(BigInt::from(n), BigInt::from(d))
    }

    #[test]
    fn opening_shares_round_once_per_place_then_follow_cell_order_and_caps() {
        let people = [600, 600, 600, 600];
        assert_eq!(
            opening_allocation(&people, &[500; 4], &people, 100_000).unwrap(),
            [1, 1, 0, 0]
        );
        assert_eq!(
            opening_allocation(&people, &[500; 4], &people, 200_000).unwrap(),
            [1, 0, 0, 0]
        );
        assert_eq!(
            opening_allocation(&people, &[500; 4], &[0, 600, 600, 600], 100_000).unwrap(),
            [0, 1, 1, 0]
        );
        assert!(opening_allocation(&people, &[500; 4], &people, 1_000_000).is_none());
    }

    #[test]
    fn opening_seeds_place_totals_repeatably_and_keeps_states_exclusive() {
        let rules = crate::disease_data::Diseases::parse(include_str!(
            "../../../assets/game/diseases.toml"
        ))
        .unwrap();
        let cells = vec![
            OpeningCell {
                people: 600,
                stage: crate::population::Stage::Child
            };
            4
        ];
        let make = || {
            seed_opening(
                &rules.disease,
                &cells,
                &mut ck_sim::Stream::new(768, "disease.test", ck_sim::GameTime::from_hours(0)),
                true,
            )
            .unwrap()
        };
        let first = make();
        assert_eq!(first, make());
        let smallpox = first.iter().find(|row| row.id == "smallpox").unwrap();
        assert_eq!(smallpox.cells.iter().map(|c| c.immune).sum::<u64>(), 960);
        assert!((1..=2).contains(&smallpox.cells.iter().map(|c| c.infected).sum::<u64>()));
        assert!(
            smallpox
                .cells
                .iter()
                .all(|c| c.susceptible + c.infected + c.immune == 600)
        );
        let tb = first.iter().find(|row| row.id == "tuberculosis").unwrap();
        assert!(tb.cells.iter().all(|c| c.infected == 0));
    }

    #[test]
    fn seeded_pop_states_save_plague_as_one_condition() {
        use crate::population::{Population, Sex, Stage, Stages};
        let rules = crate::disease_data::Diseases::parse(include_str!(
            "../../../assets/game/diseases.toml"
        ))
        .unwrap();
        let people = vec![
            Population {
                women: Stages {
                    adults: 1000,
                    ..Stages::default()
                },
                men: Stages {
                    children: 300,
                    ..Stages::default()
                },
            },
            Population {
                men: Stages {
                    adults: 700,
                    ..Stages::default()
                },
                ..Population::default()
            },
        ];
        let states = seed_place(
            &rules.disease,
            &people,
            &mut ck_sim::Stream::new(768, "disease.place", ck_sim::GameTime::from_hours(0)),
            false,
        )
        .unwrap();
        assert_eq!(states.len(), 2);
        assert_eq!(states[0].diseases.len(), 7);
        let woman = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
        let cell = &states[0].diseases["smallpox"].cells[woman];
        assert_eq!(cell.susceptible + cell.infected + cell.immune, 1000);
        assert_eq!(states[0].plague[woman].susceptible, 1000);
        let mut bytes = Vec::new();
        states[0].encode(&mut bytes).unwrap();
        assert_eq!(
            DiseaseStates::decode(&mut Reader::new(&bytes)).unwrap(),
            states[0]
        );
    }

    #[test]
    fn scaled_cold_factor_matches_the_original_exact_sum() {
        let values = [
            q(0, 1),
            q(1, 1),
            q(1, 24),
            q(999, 1000),
            q(3_000_000, 1),
            q(-1, 3),
            BigRational::new_raw(2.into(), 4.into()),
            BigRational::new_raw(0.into(), 7.into()),
            BigRational::new(BigInt::from(1_u8) << 200, 3.into()),
            BigRational::new(1.into(), BigInt::from(1_u8) << 200),
        ];
        for value in &values {
            for factor in [0, 1, 500, 1000, u16::MAX] {
                let reference = BigRational::from_integer(1.into())
                    + value * BigRational::new(factor.into(), 1000.into());
                let actual = one_plus_scaled(value, factor);
                assert_eq!(actual, reference, "value={value} factor={factor}");
                assert_eq!(
                    (actual.numer(), actual.denom()),
                    (reference.numer(), reference.denom())
                );
            }
        }
    }

    #[test]
    fn fatal_share_matches_the_original_exact_product() {
        let factors = [q(0, 1), q(1, 1), q(1, 2), q(3, 2), q(999, 1000)];
        for fatal in [0, 1, 500, 999, 1000] {
            for hunger in &factors {
                for protection in &factors {
                    for sex_factor in &factors {
                        let reference = (BigRational::new(fatal.into(), 1000.into())
                            * hunger
                            * protection
                            * sex_factor)
                            .min(BigRational::from_integer(1.into()));
                        assert_eq!(
                            exact_fatal_share(fatal, hunger, protection, sex_factor),
                            reference
                        );
                    }
                }
            }
        }
    }

    fn reference_disease_expectations(
        cell: &DiseaseCell,
        factors: &DailyFactors,
        effective_infected: &BigRational,
        place_people: u64,
    ) -> Option<(DailyFlows, BigRational)> {
        let zero = BigRational::from_integer(0.into());
        let one = BigRational::from_integer(1.into());
        if factors.beta < zero
            || factors.susceptibility < zero
            || factors.exposure < zero
            || factors.duration <= zero
            || factors.fatal_share < zero
            || factors.fatal_share > one
            || effective_infected < &zero
            || factors.wane_days.as_ref().is_some_and(|days| days <= &zero)
        {
            return None;
        }
        let infection = if place_people == 0 {
            zero.clone()
        } else {
            BigRational::from_integer(cell.susceptible.into())
                * &factors.susceptibility
                * &factors.beta
                * &factors.exposure
                * effective_infected
                / BigInt::from(place_people)
        };
        let exits = BigRational::from_integer(cell.infected.into()) / &factors.duration;
        let deaths = &exits * &factors.fatal_share;
        let recoveries = exits * (&one - &factors.fatal_share);
        let waning = factors.wane_days.as_ref().map_or(zero, |days| {
            BigRational::from_integer(cell.immune.into()) / days
        });
        Some((
            DailyFlows {
                infections: infection,
                recoveries,
                waning,
                immunity: factors.immunity,
            },
            deaths,
        ))
    }

    #[test]
    fn disease_flows_match_the_original_exact_calculation() {
        let factors = DailyFactors {
            beta: q(1, 15),
            susceptibility: q(1, 1),
            exposure: q(3, 2),
            duration: q(30, 1),
            fatal_share: q(1, 5),
            wane_days: Some(q(90, 1)),
            immunity: true,
        };
        let mut bad_duration = factors.clone();
        bad_duration.duration = q(0, 1);
        let mut bad_fatal = factors.clone();
        bad_fatal.fatal_share = q(2, 1);
        let mut without_waning = factors.clone();
        without_waning.wane_days = None;
        for susceptible in [0, 1, 100, u64::MAX] {
            for infected in [0, 1, 10, u64::MAX] {
                for immune in [0, 1, 10, u64::MAX] {
                    let cell = DiseaseCell {
                        susceptible,
                        infected,
                        immune,
                        ..DiseaseCell::default()
                    };
                    for selected in [&factors, &bad_duration, &bad_fatal, &without_waning] {
                        for pressure in [
                            q(-1, 1),
                            q(0, 1),
                            q(1, 7),
                            q(30, 1),
                            BigRational::new_raw(0.into(), 7.into()),
                            BigRational::new_raw(2.into(), 4.into()),
                        ] {
                            for people in [0, 1, u64::MAX] {
                                let actual = expectations(&cell, selected, &pressure, people);
                                let reference = reference_disease_expectations(
                                    &cell, selected, &pressure, people,
                                );
                                assert_eq!(actual, reference);
                                if let (Some((a, ad)), Some((b, bd))) = (actual, reference) {
                                    for (left, right) in [
                                        (&a.infections, &b.infections),
                                        (&a.recoveries, &b.recoveries),
                                        (&a.waning, &b.waning),
                                        (&ad, &bd),
                                    ] {
                                        assert_eq!(
                                            (left.numer(), left.denom()),
                                            (right.numer(), right.denom())
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn expectations_use_snapshot_pressure_and_split_fatal_exits_exactly() {
        let cell = DiseaseCell {
            susceptible: 100,
            infected: 15,
            immune: 9,
            ..DiseaseCell::default()
        };
        let factors = DailyFactors {
            beta: q(1, 15),
            susceptibility: q(1, 1),
            exposure: q(1, 1),
            duration: q(30, 1),
            fatal_share: q(1, 5),
            wane_days: Some(q(90, 1)),
            immunity: true,
        };
        let (flows, deaths) = expectations(&cell, &factors, &q(30, 1), 300).unwrap();
        assert_eq!(flows.infections, q(2, 3));
        assert_eq!(flows.recoveries, q(2, 5));
        assert_eq!(flows.waning, q(1, 10));
        assert_eq!(deaths, q(1, 10));
        assert_eq!(
            expectations(&cell, &factors, &q(30, 1), 0)
                .unwrap()
                .0
                .infections,
            q(0, 1)
        );
    }

    #[test]
    fn plague_forms_share_one_susceptible_pool_and_turn_within_it() {
        let mut cell = PlagueCell {
            susceptible: 1,
            bubonic: 1,
            ..PlagueCell::default()
        };
        assert_eq!(
            cell.commit(PlagueTransition::BubonicInfection, &q(1, 1)),
            Some(1)
        );
        assert_eq!(
            cell.commit(PlagueTransition::PneumonicInfection, &q(1, 1)),
            Some(0)
        );
        let survivors = cell.reserve_bubonic_survivors(&q(1, 1)).unwrap();
        let turn = cell.survivor_turnings(survivors, 1000).unwrap();
        assert!(cell.turn_fixed(turn));
        assert!(cell.recover_bubonic_fixed(survivors - turn));
        assert_eq!(
            (cell.susceptible, cell.bubonic, cell.pneumonic, cell.immune),
            (0, 1, 1, 0)
        );
        let mut bytes = Vec::new();
        cell.encode(&mut bytes).unwrap();
        assert_eq!(PlagueCell::decode(&mut Reader::new(&bytes)).unwrap(), cell);
    }

    #[test]
    fn fixed_membership_does_not_advance_allocation_and_restores_exact_state() {
        let mut cell = DiseaseCell {
            susceptible: 1,
            infected: 1,
            ..DiseaseCell::default()
        };
        let original = cell.clone();
        assert_eq!(cell.take_membership(Some(1)), Some(1));
        assert!(cell.put_membership(1));
        assert_eq!(cell, original);
        assert_eq!(cell.take_membership(None), Some(0));
        let mut bytes = Vec::new();
        cell.encode(&mut bytes).unwrap();
        let mut restored = DiseaseCell::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(restored.take_membership(Some(1)), Some(1));
        assert!(restored.put_membership(1));
        assert_eq!(restored, cell);
        let mut plague = PlagueCell {
            pneumonic: 1,
            immune: 1,
            ..PlagueCell::default()
        };
        assert_eq!(plague.take_membership(Some(2)), Some(2));
        assert!(plague.put_membership(2));
        assert_eq!(plague.take_membership(None), Some(2));
    }

    #[test]
    fn sick_work_uses_rounded_independent_factors_in_table_order() {
        assert_eq!(work_share_ppm(100, &[(50, 500), (20, 500)]), Some(675_000));
        assert_eq!(work_share_ppm(3, &[(1, 500), (1, 500)]), Some(694_444));
        assert_eq!(work_share_ppm(100, &[]), Some(1_000_000));
        assert_eq!(work_share_ppm(0, &[(0, 1000)]), Some(1_000_000));
        assert_eq!(work_share_ppm(100, &[(101, 500)]), None);
        assert_eq!(work_share_ppm(100, &[(50, 1001)]), None);
    }

    #[test]
    fn flows_use_live_limits_and_drop_blocked_whole_people() {
        let mut cell = DiseaseCell {
            susceptible: 1,
            infected: 0,
            immune: 0,
            ..DiseaseCell::default()
        };
        let flows = DailyFlows {
            infections: q(5, 2),
            recoveries: q(1, 1),
            waning: q(0, 1),
            immunity: true,
        };
        assert!(cell.apply(&flows));
        assert_eq!((cell.susceptible, cell.infected, cell.immune), (0, 0, 1));
        assert_eq!(cell.infection.0, q(1, 2));
        let before = cell.clone();
        let bad = DailyFlows {
            infections: q(-1, 1),
            ..flows
        };
        assert!(!cell.apply(&bad));
        assert_eq!(cell, before);
    }

    #[test]
    fn fractional_recovery_survives_save_and_does_not_reserve_the_infected() {
        let mut cell = DiseaseCell {
            infected: 2,
            ..DiseaseCell::default()
        };
        let flows = DailyFlows {
            infections: q(0, 1),
            recoveries: q(1, 2),
            waning: q(0, 1),
            immunity: true,
        };
        assert!(cell.apply(&flows));
        assert_eq!(cell.infected, 2);
        let mut bytes = Vec::new();
        cell.encode(&mut bytes).unwrap();
        let mut loaded = DiseaseCell::decode(&mut Reader::new(&bytes)).unwrap();
        assert!(loaded.apply(&flows));
        assert_eq!((loaded.infected, loaded.immune), (1, 1));
    }
}
