//! Move selected anonymous primaries and their households between local pops.

use crate::{
    DataError, PlaceState, Rules, SexCounts, missing_data,
    population::{EmploymentChoice, Population, Sex, Stage},
};
use std::collections::BTreeMap;
/// Read-only observations of successful household settlements, enabled only by tests.
#[cfg(feature = "test-fixtures")]
pub mod test_trace {
    use std::cell::RefCell;

    /// The source before and after primary selection and the household actually committed.
    #[derive(Clone, Debug)]
    pub struct Household {
        /// Anonymous able men and women at home before any primary moves.
        pub original_adults: [u64; 2],
        /// The denominator used for this source.
        pub denominator: u64,
        /// The primary hires who bring households.
        pub primaries: u64,
        /// Free non-working source cells after the primaries, in death-plan order.
        pub free: [u64; 10],
        /// Household members committed from each cell.
        pub moved: [u64; 10],
    }
    thread_local! {
        static TRACE: RefCell<Option<Vec<Household>>> = const { RefCell::new(None) };
    }
    /// Start collecting observations for the current test thread.
    pub fn start() {
        TRACE.with(|trace| *trace.borrow_mut() = Some(Vec::new()));
    }
    /// Finish collection and return the observations.
    #[must_use]
    pub fn finish() -> Vec<Household> {
        TRACE.with(|trace| trace.borrow_mut().take().unwrap_or_default())
    }
    pub(super) fn record(rows: Vec<Household>) {
        TRACE.with(|trace| {
            if let Some(output) = trace.borrow_mut().as_mut() {
                output.extend(rows);
            }
        });
    }
}

fn fail() -> DataError {
    missing_data(
        "movement.people".into(),
        "invalid primary, home census, or destination job",
    )
}

/// One primary mover and its fixed employment state at the source.
#[derive(Clone, Debug)]
pub struct Primary {
    /// The mover's sex.
    pub sex: Sex,
    /// The fixed job or unemployment selected for the mover.
    pub employment: EmploymentChoice,
}

/// A source-to-destination household, settled after the month's primary hires.
pub struct HouseholdMove<'a> {
    /// Source place and population slots.
    pub source_place: usize,
    /// Source population slot.
    pub source_pop: usize,
    /// Destination place and population slots.
    pub destination_place: usize,
    /// Destination population slot.
    pub destination_pop: usize,
    /// Named census left at the source.
    pub named: &'a Population,
    /// Number of primaries in this source and destination pair.
    pub primaries: u64,
    /// Source-wide anonymous able adults at home before the move, employed and unemployed.
    pub earners: u64,
}

#[derive(Clone, Debug)]
struct StagedSource {
    snapshot: crate::staged_assets::Snapshot,
    able_adults: u64,
    #[cfg(feature = "test-fixtures")]
    original_adults: [u64; 2],
}

#[derive(Clone, Debug, Default)]
struct StagedPair {
    primaries: [u64; 10],
    household_primaries: u64,
    created: bool,
    degree_hours: u64,
    memberships: Option<crate::population_transfer::MembershipStage>,
}

/// Monthly primary arrivals and the original source snapshots awaiting settlement.
#[derive(Clone, Debug, Default)]
pub struct StagedLedger {
    sources: BTreeMap<(usize, usize), StagedSource>,
    pairs: BTreeMap<(usize, usize, usize, usize), StagedPair>,
    incoming_jobs: BTreeMap<(usize, usize, u32, String, u8), u64>,
}

impl StagedLedger {
    /// Mark a newly created destination for cold-cover initialization after all arrivals.
    ///
    /// # Errors
    /// Rejects a destination with no staged primary arrival.
    pub fn mark_new_destination(
        &mut self,
        place: usize,
        pop: usize,
        degree_hours: u64,
    ) -> Result<(), DataError> {
        let pair = self
            .pairs
            .iter_mut()
            .find(|((p, i, _, _), _)| *p == place && *i == pop)
            .map(|(_, pair)| pair)
            .ok_or_else(fail)?;
        pair.created = true;
        pair.degree_hours = degree_hours;
        Ok(())
    }
    fn check_original_primaries(
        &self,
        rules: &Rules,
        place: &PlaceState,
        place_index: usize,
        pop: usize,
        primaries: &[Primary],
    ) -> Result<(), DataError> {
        let rosters = crate::place_ageing::rosters(rules, place, pop).ok_or_else(fail)?;
        let mut selected = BTreeMap::<(u32, String, u8), u64>::new();
        for primary in primaries {
            let EmploymentChoice::Job { building, job } = &primary.employment else {
                continue;
            };
            let sex = u8::from(primary.sex == Sex::Woman);
            let key = (*building, job.clone(), sex);
            let count = selected.entry(key).or_default();
            *count = count.checked_add(1).ok_or_else(fail)?;
            let held = self
                .incoming_jobs
                .get(&(place_index, pop, *building, job.clone(), sex))
                .copied()
                .unwrap_or(0);
            let live = rosters[usize::from(sex)]
                .iter()
                .find(|row| row.building == *building && row.job == *job)
                .map_or(0, |row| row.count);
            if *count > live.checked_sub(held).ok_or_else(fail)? {
                return Err(fail());
            }
        }
        Ok(())
    }

    fn record_incoming_job(
        &mut self,
        place: usize,
        pop: usize,
        building: usize,
        job: &str,
        sex: Sex,
    ) -> Result<(), DataError> {
        let key = (
            place,
            pop,
            u32::try_from(building).map_err(|_| fail())?,
            job.to_owned(),
            u8::from(sex == Sex::Woman),
        );
        let count = self.incoming_jobs.entry(key).or_default();
        *count = count.checked_add(1).ok_or_else(fail)?;
        Ok(())
    }

    /// Move one local quitter, taking an original resident before a staged arrival.
    /// A staged arrival's job marker follows it, while its memberships remain staged.
    ///
    /// # Errors
    /// Rejects an inconsistent roster or unavailable hire without mutation.
    #[expect(
        clippy::too_many_arguments,
        reason = "The local quitter retains its census, source and destination job and leave budget."
    )]
    pub fn move_local_quitter(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        place_index: usize,
        named: &Population,
        quitter: &crate::place_hiring::Quitter,
        destination: usize,
        job: &str,
        leave: &mut u64,
    ) -> Result<(), DataError> {
        let mut next_place = place.clone();
        let mut next_ledger = self.clone();
        let mut next_leave = *leave;
        let sex_index = usize::from(quitter.sex == Sex::Woman);
        let source_building = u32::try_from(quitter.building).map_err(|_| fail())?;
        let key = (
            place_index,
            quitter.pop,
            source_building,
            quitter.job.clone(),
            u8::try_from(sex_index).map_err(|_| fail())?,
        );
        let arrived = next_ledger.incoming_jobs.get(&key).copied().unwrap_or(0);
        let rosters =
            crate::place_ageing::rosters(rules, &next_place, quitter.pop).ok_or_else(fail)?;
        let live = rosters[sex_index]
            .iter()
            .find(|row| row.building == source_building && row.job == quitter.job)
            .map_or(0, |row| row.count);
        if live < arrived || live == 0 {
            return Err(fail());
        }
        let moving_arrival = live == arrived;
        crate::place_hiring::move_quitter(
            rules,
            &mut next_place,
            named,
            quitter,
            destination,
            job,
            &mut next_leave,
        )?;
        if moving_arrival {
            if arrived == 1 {
                next_ledger.incoming_jobs.remove(&key);
            } else {
                next_ledger.incoming_jobs.insert(key, arrived - 1);
            }
            next_ledger.record_incoming_job(
                place_index,
                quitter.pop,
                destination,
                job,
                quitter.sex,
            )?;
        }
        *place = next_place;
        *self = next_ledger;
        *leave = next_leave;
        Ok(())
    }
    /// Capture every existing nonempty pop after rent and before monthly hiring begins.
    ///
    /// # Errors
    /// Rejects an inconsistent source population or employment roster.
    pub fn snapshot_world(rules: &Rules, economy: &crate::EconomyState) -> Result<Self, DataError> {
        let named = economy
            .places
            .iter()
            .map(|place| vec![Population::default(); place.pops.len()])
            .collect::<Vec<_>>();
        Self::snapshot_world_with_named(rules, economy, &named)
    }

    /// Capture each source's anonymous able adults at home before any hiring.
    ///
    /// # Errors
    /// Rejects a missing or inconsistent named census.
    pub fn snapshot_world_with_named(
        rules: &Rules,
        economy: &crate::EconomyState,
        named: &[Vec<Population>],
    ) -> Result<Self, DataError> {
        let mut ledger = Self::default();
        for (place, state) in economy.places.iter().enumerate() {
            for (pop, value) in state.pops.iter().enumerate() {
                if value
                    .workers
                    .checked_add(value.dependents)
                    .ok_or_else(fail)?
                    > 0
                {
                    ledger
                        .begin_source_with_named(
                            rules,
                            economy,
                            (place, pop),
                            named
                                .get(place)
                                .and_then(|row| row.get(pop))
                                .ok_or_else(fail)?,
                        )
                        .map_err(|mut error| {
                            error.problem =
                                format!("{}; source {} pop {}", error.problem, state.id, pop);
                            error
                        })?;
                }
            }
        }
        Ok(ledger)
    }

    /// Capture a source after rent and before hiring or movement changes any pop.
    ///
    /// # Errors
    /// Rejects an invalid source census or roster.
    pub fn begin_source(
        &mut self,
        rules: &Rules,
        economy: &crate::EconomyState,
        source: (usize, usize),
    ) -> Result<(), DataError> {
        self.begin_source_with_named(rules, economy, source, &Population::default())
    }

    fn begin_source_with_named(
        &mut self,
        rules: &Rules,
        economy: &crate::EconomyState,
        source: (usize, usize),
        named: &Population,
    ) -> Result<(), DataError> {
        if self.sources.contains_key(&source) {
            return Ok(());
        }
        let place = economy.places.get(source.0).ok_or_else(fail)?;
        crate::place_ageing::rosters(rules, place, source.1).ok_or_else(fail)?;
        let snapshot = crate::staged_assets::Snapshot::capture(place, source.1)?;
        let pop = place.pops.get(source.1).ok_or_else(fail)?;
        let home = place
            .trade
            .anonymous_at_home(source.1, &pop.cells, named)
            .ok_or_else(fail)?;
        let able_adults = home.workers();
        self.sources.insert(
            source,
            StagedSource {
                snapshot,
                able_adults,
                #[cfg(feature = "test-fixtures")]
                original_adults: [home.men.adults, home.women.adults],
            },
        );
        Ok(())
    }

    fn stage_for(
        &mut self,
        source: (usize, usize),
        destination: (usize, usize),
        template: &crate::PopState,
    ) -> Result<&mut crate::population_transfer::MembershipStage, DataError> {
        if !self.sources.contains_key(&source) || source == destination {
            return Err(fail());
        }
        let pair = self
            .pairs
            .entry((destination.0, destination.1, source.0, source.1))
            .or_default();
        Ok(pair
            .memberships
            .get_or_insert_with(|| crate::population_transfer::MembershipStage::new(template)))
    }

    /// Record a primary after its immediate person and job transfer.
    ///
    /// # Errors
    /// Rejects a missing source snapshot, identical pops or overflowing counts.
    #[expect(
        clippy::too_many_arguments,
        reason = "A primary records both pop slots, sex, employment, household and destination cover."
    )]
    pub fn note(
        &mut self,
        source: (usize, usize),
        destination: (usize, usize),
        sex: Sex,
        _unemployed: bool,
        alone: bool,
        created: bool,
        degree_hours: u64,
    ) -> Result<(), DataError> {
        if source == destination {
            return Err(fail());
        }
        let mut next = self.clone();
        next.sources.get(&source).ok_or_else(fail)?;
        let pair = next
            .pairs
            .entry((destination.0, destination.1, source.0, source.1))
            .or_default();
        let cell = crate::deaths::DeathPlans::index(sex, Stage::Adult);
        pair.primaries[cell] = pair.primaries[cell].checked_add(1).ok_or_else(fail)?;
        pair.household_primaries = pair
            .household_primaries
            .checked_add(u64::from(!alone))
            .ok_or_else(fail)?;
        if created {
            pair.created = true;
            pair.degree_hours = degree_hours;
        }
        *self = next;
        Ok(())
    }

    /// Settle all monthly pairs in destination and source order, atomically.
    ///
    /// # Errors
    /// Rejects missing censuses or inconsistent people, memberships, weights or assets.
    pub fn settle(
        &mut self,
        rules: &Rules,
        economy: &mut crate::EconomyState,
        named: &[Vec<Population>],
    ) -> Result<u64, DataError> {
        self.settle_detailed(rules, economy, named)
            .map(|(household, _)| household)
    }

    /// Settle all pairs and return total movement by destination place and pop.
    ///
    /// # Errors
    /// Rejects missing censuses or inconsistent people, memberships, weights or assets.
    pub fn settle_with_movement(
        &mut self,
        rules: &Rules,
        economy: &mut crate::EconomyState,
        named: &[Vec<Population>],
    ) -> Result<Vec<Vec<u64>>, DataError> {
        self.settle_detailed(rules, economy, named)
            .map(|(_, movement)| movement)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The pair commits people, averages, assets and new-pop cover together."
    )]
    fn settle_detailed(
        &mut self,
        rules: &Rules,
        economy: &mut crate::EconomyState,
        named: &[Vec<Population>],
    ) -> Result<(u64, Vec<Vec<u64>>), DataError> {
        let mut next = economy.clone();
        let mut movement = next
            .places
            .iter()
            .map(|place| vec![0_u64; place.pops.len()])
            .collect::<Vec<_>>();
        let mut sources = self.sources.clone();
        let mut pending = BTreeMap::<(usize, usize), [u64; 10]>::new();
        let mut new_destinations = BTreeMap::<(usize, usize), u64>::new();
        // Keep the individual source-to-destination totals: an extinct source's
        // contracts follow the destination receiving the most of its people.
        let mut arrivals_by_source = BTreeMap::<(usize, usize), Vec<((usize, usize), u64)>>::new();
        let mut staged_households = BTreeMap::<(usize, usize), [u64; 10]>::new();
        let mut stages = BTreeMap::new();
        for (&(place, pop, _, _), pair) in &self.pairs {
            if pair.created {
                new_destinations.insert((place, pop), pair.degree_hours);
            }
            let row = pending.entry((place, pop)).or_default();
            for (value, add) in row.iter_mut().zip(pair.primaries) {
                *value = value.checked_add(add).ok_or_else(fail)?;
            }
        }
        // A freshly formed pop inherits the credit of the people who formed it.
        // Older fixture worlds without a contract ledger retain their old behavior.
        if !next.contracts.credit.is_empty() {
            for (&(dp, di, sp, si), pair) in &self.pairs {
                if pair.created {
                    let source = next.places[sp].pops[si].id;
                    let destination = next.places[dp].pops[di].id;
                    next.contracts
                        .form_arrival(source, destination)
                        .ok_or_else(fail)?;
                }
            }
        }
        let mut total_household = 0_u64;
        #[cfg(feature = "test-fixtures")]
        let mut observations = Vec::new();
        for (&(dp, di, sp, si), pair) in &self.pairs {
            let source_state = sources.get_mut(&(sp, si)).ok_or_else(fail)?;
            let census = named
                .get(sp)
                .and_then(|pops| pops.get(si))
                .ok_or_else(fail)?;
            let source_place = next.places.get(sp).ok_or_else(fail)?;
            let source_pop = source_place.pops.get(si).ok_or_else(fail)?;
            let home = source_place
                .trade
                .anonymous_at_home(si, &source_pop.cells, census)
                .ok_or_else(fail)?;
            let rosters = crate::place_ageing::rosters(rules, source_place, si).ok_or_else(fail)?;
            let mut free = [0_u64; 10];
            for (sex_index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
                let employed = rosters[sex_index]
                    .iter()
                    .try_fold(0_u64, |n, row| n.checked_add(row.count))
                    .ok_or_else(fail)?;
                for stage in [
                    Stage::Infant,
                    Stage::Child,
                    Stage::Adult,
                    Stage::Disabled,
                    Stage::Elder,
                ] {
                    let mut count = home.cell_count(sex, stage);
                    if stage == Stage::Adult {
                        count = count.checked_sub(employed).ok_or_else(fail)?;
                    }
                    free[crate::deaths::DeathPlans::index(sex, stage)] = count;
                }
            }
            if let Some(arrived) = staged_households.get(&(sp, si)) {
                for (free, &count) in free.iter_mut().zip(arrived) {
                    *free = free.checked_sub(count).ok_or_else(fail)?;
                }
            }
            let earners = source_state.able_adults;
            let requested =
                crate::population_transfer::household(free, pair.household_primaries, earners)
                    .ok_or_else(fail)?;
            let household = crate::population_transfer::cap_household(requested, free);
            #[cfg(feature = "test-fixtures")]
            if pair.household_primaries > 0 {
                observations.push(test_trace::Household {
                    original_adults: source_state.original_adults,
                    denominator: earners,
                    primaries: pair.household_primaries,
                    free,
                    moved: household,
                });
            }
            let waiting = pending.get_mut(&(dp, di)).ok_or_else(fail)?;
            let target = next
                .places
                .get(dp)
                .and_then(|p| p.pops.get(di))
                .ok_or_else(fail)?;
            let mut residents = [0_u64; 10];
            let mut arrivals = pair.primaries;
            let mut moved_household = 0_u64;
            for stage in [
                Stage::Infant,
                Stage::Child,
                Stage::Adult,
                Stage::Disabled,
                Stage::Elder,
            ] {
                for sex in [Sex::Man, Sex::Woman] {
                    let cell = crate::deaths::DeathPlans::index(sex, stage);
                    residents[cell] = target
                        .cells
                        .cell_count(sex, stage)
                        .checked_sub(waiting[cell])
                        .ok_or_else(fail)?;
                    waiting[cell] = waiting[cell]
                        .checked_sub(pair.primaries[cell])
                        .ok_or_else(fail)?;
                    arrivals[cell] = arrivals[cell]
                        .checked_add(household[cell])
                        .ok_or_else(fail)?;
                    moved_household = moved_household
                        .checked_add(household[cell])
                        .ok_or_else(fail)?;
                }
            }
            let mut memberships = pair.memberships.clone().ok_or_else(fail)?;
            let (from, to) = pop_pair_mut(&mut next.places, (sp, si), (dp, di))?;
            for stage in [
                Stage::Infant,
                Stage::Child,
                Stage::Adult,
                Stage::Disabled,
                Stage::Elder,
            ] {
                for sex in [Sex::Man, Sex::Woman] {
                    let cell = crate::deaths::DeathPlans::index(sex, stage);
                    for _ in 0..household[cell] {
                        if !memberships.move_person(from, to, sex, stage) {
                            return Err(fail());
                        }
                    }
                }
            }
            if !crate::population_transfer::blend_pair(
                &source_state.snapshot.pop,
                to,
                residents,
                arrivals,
            ) {
                return Err(fail());
            }
            let incoming = staged_households.entry((dp, di)).or_default();
            for (value, count) in incoming.iter_mut().zip(household) {
                *value = value.checked_add(count).ok_or_else(fail)?;
            }
            stages.insert((dp, di, sp, si), memberships);
            let people = arrivals
                .iter()
                .try_fold(0_u64, |n, &count| n.checked_add(count))
                .ok_or_else(fail)?;
            movement[dp][di] = movement[dp][di].checked_add(people).ok_or_else(fail)?;
            arrivals_by_source
                .entry((sp, si))
                .or_default()
                .push(((dp, di), people));
            crate::staged_assets::transfer(
                rules,
                &mut next,
                (sp, si),
                (dp, di),
                &mut source_state.snapshot,
                people,
            )?;
            let source_place = &mut next.places[sp];
            if source_place.pops[si].workers == 0 && source_place.pops[si].dependents == 0 {
                for building in &mut source_place.buildings {
                    if building.heir.and_then(|slot| usize::try_from(slot).ok()) == Some(si) {
                        building.heir = None;
                    }
                    if building
                        .opening_owner
                        .and_then(|slot| usize::try_from(slot).ok())
                        == Some(si)
                    {
                        building.opening_owner = None;
                    }
                }
            }
            total_household = total_household
                .checked_add(moved_household)
                .ok_or_else(fail)?;
        }
        for ((place, pop, _, _), mut memberships) in stages {
            let destination = next
                .places
                .get_mut(place)
                .and_then(|p| p.pops.get_mut(pop))
                .ok_or_else(fail)?;
            if !memberships.merge(destination) {
                return Err(fail());
            }
        }
        for ((place, pop), degree_hours) in new_destinations {
            let destination = next
                .places
                .get_mut(place)
                .and_then(|p| p.pops.get_mut(pop))
                .ok_or_else(fail)?;
            destination.cold_state.cover_pm =
                crate::fuel::initial_cold_coverage(rules, destination, degree_hours)?;
        }
        if !next.contracts.credit.is_empty() {
            let locations: BTreeMap<_, _> = next
                .places
                .iter()
                .flat_map(|place| place.pops.iter().map(|pop| (pop.id, place.id.clone())))
                .collect();
            for (source, arrivals) in arrivals_by_source {
                let source_pop = &next.places[source.0].pops[source.1];
                if source_pop.workers != 0 || source_pop.dependents != 0 {
                    continue;
                }
                let source_id = source_pop.id;
                let original = &sources.get(&source).ok_or_else(fail)?.snapshot.pop;
                let source_people = original
                    .workers
                    .checked_add(original.dependents)
                    .ok_or_else(fail)?;
                let &(destination, moved) = arrivals
                    .iter()
                    .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                    .ok_or_else(fail)?;
                let destination_pop = &next.places[destination.0].pops[destination.1];
                let destination_people = destination_pop
                    .workers
                    .checked_add(destination_pop.dependents)
                    .and_then(|total| total.checked_sub(moved))
                    .ok_or_else(fail)?;
                if source.0 != destination.0 {
                    next.contracts
                        .note_movement(
                            source_id,
                            destination_pop.id,
                            &next.places[destination.0].id,
                            &locations,
                        )
                        .ok_or_else(fail)?;
                }
                next.contracts
                    .merge_full(
                        source_id,
                        destination_pop.id,
                        source_people,
                        destination_people,
                    )
                    .ok_or_else(fail)?;
            }
        }
        *economy = next;
        #[cfg(feature = "test-fixtures")]
        test_trace::record(observations);
        self.sources.clear();
        self.pairs.clear();
        self.incoming_jobs.clear();
        Ok((total_household, movement))
    }
}

fn pop_pair_mut(
    places: &mut [PlaceState],
    source: (usize, usize),
    destination: (usize, usize),
) -> Result<(&mut crate::PopState, &mut crate::PopState), DataError> {
    if source == destination
        || source.0 >= places.len()
        || destination.0 >= places.len()
        || source.1 >= places[source.0].pops.len()
        || destination.1 >= places[destination.0].pops.len()
    {
        return Err(fail());
    }
    match source.0.cmp(&destination.0) {
        std::cmp::Ordering::Equal => {
            let pops = &mut places[source.0].pops;
            if source.1 < destination.1 {
                let (left, right) = pops.split_at_mut(destination.1);
                Ok((&mut left[source.1], &mut right[0]))
            } else {
                let (left, right) = pops.split_at_mut(source.1);
                Ok((&mut right[0], &mut left[destination.1]))
            }
        }
        std::cmp::Ordering::Less => {
            let (left, right) = places.split_at_mut(destination.0);
            Ok((
                &mut left[source.0].pops[source.1],
                &mut right[0].pops[destination.1],
            ))
        }
        std::cmp::Ordering::Greater => {
            let (left, right) = places.split_at_mut(source.0);
            Ok((
                &mut right[0].pops[source.1],
                &mut left[destination.0].pops[destination.1],
            ))
        }
    }
}

/// Move the remaining nonworking household members for a completed hiring group.
/// The caller settles groups in destination-pop then source-pop order.
///
/// # Errors
/// Rejects inconsistent censuses, memberships, or movement arithmetic without mutation.
#[expect(
    clippy::too_many_lines,
    reason = "The atomic transfer validates and moves a household across both local and remote pops."
)]
pub fn move_household(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    request: &HouseholdMove<'_>,
) -> Result<u64, DataError> {
    if request.source_place >= economy.places.len()
        || request.destination_place >= economy.places.len()
        || request.source_pop >= economy.places[request.source_place].pops.len()
        || request.destination_pop >= economy.places[request.destination_place].pops.len()
        || (request.source_place == request.destination_place
            && request.source_pop == request.destination_pop)
    {
        return Err(fail());
    }
    let source_place = &economy.places[request.source_place];
    let source = &source_place.pops[request.source_pop];
    let home = source_place
        .trade
        .anonymous_at_home(request.source_pop, &source.cells, request.named)
        .ok_or_else(fail)?;
    let rosters =
        crate::place_ageing::rosters(rules, source_place, request.source_pop).ok_or_else(fail)?;
    let mut nonworking = [0_u64; 10];
    for (sex_index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
        let employed = rosters[sex_index]
            .iter()
            .try_fold(0_u64, |n, row| n.checked_add(row.count))
            .ok_or_else(fail)?;
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            let mut count = home.cell_count(sex, stage);
            if stage == Stage::Adult {
                count = count.checked_sub(employed).ok_or_else(fail)?;
            }
            nonworking[crate::deaths::DeathPlans::index(sex, stage)] = count;
        }
    }
    let counts =
        crate::population_transfer::household(nonworking, request.primaries, request.earners)
            .ok_or_else(fail)?;
    let moved = counts
        .iter()
        .try_fold(0_u64, |sum, &count| sum.checked_add(count))
        .ok_or_else(fail)?;
    if moved == 0 {
        return Ok(0);
    }
    let source_snapshot = source.clone();
    let source_size = source
        .workers
        .checked_add(source.dependents)
        .ok_or_else(fail)?;
    let mut next = economy.clone();
    let (from, to) = match request.source_place.cmp(&request.destination_place) {
        std::cmp::Ordering::Equal => {
            let pops = &mut next.places[request.source_place].pops;
            if request.source_pop < request.destination_pop {
                let (left, right) = pops.split_at_mut(request.destination_pop);
                (&mut left[request.source_pop], &mut right[0])
            } else {
                let (left, right) = pops.split_at_mut(request.source_pop);
                (&mut right[0], &mut left[request.destination_pop])
            }
        }
        std::cmp::Ordering::Less => {
            let (left, right) = next.places.split_at_mut(request.destination_place);
            (
                &mut left[request.source_place].pops[request.source_pop],
                &mut right[0].pops[request.destination_pop],
            )
        }
        std::cmp::Ordering::Greater => {
            let (left, right) = next.places.split_at_mut(request.source_place);
            (
                &mut right[0].pops[request.source_pop],
                &mut left[request.destination_place].pops[request.destination_pop],
            )
        }
    };
    if !crate::population_transfer::move_group(from, to, counts) {
        return Err(fail());
    }
    let source = &mut next.places[request.source_place];
    if source.pops[request.source_pop].workers == 0
        && source.pops[request.source_pop].dependents == 0
    {
        for building in &mut source.buildings {
            if building.heir.and_then(|slot| usize::try_from(slot).ok()) == Some(request.source_pop)
            {
                building.heir = None;
            }
            if building
                .opening_owner
                .and_then(|slot| usize::try_from(slot).ok())
                == Some(request.source_pop)
            {
                building.opening_owner = None;
            }
        }
    }
    crate::transfer_movement_assets(
        rules,
        &mut next.places,
        request.source_place,
        request.source_pop,
        request.destination_place,
        request.destination_pop,
        &source_snapshot,
        moved,
        moved,
        source_size,
    )?;
    *economy = next;
    Ok(moved)
}

/// Select an anonymous at-home adult of the called sex for movement.
/// Unemployed people go first; otherwise ordinary workers leave the largest
/// employing building first, with the lowest offer within that building.
/// Managers are available only after ordinary workers of both sexes are gone.
///
/// # Errors
/// Rejects a census or employment roster that cannot describe the home pool.
pub fn select_primary(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    named: &Population,
    sex: Sex,
) -> Result<Option<EmploymentChoice>, DataError> {
    select_primary_impl(rules, place, pop, named, sex, None)
}

/// Select a primary while excluding people who arrived during this month.
///
/// # Errors
/// Rejects an inconsistent home or employment roster.
pub fn select_primary_for_month(
    rules: &Rules,
    place: &PlaceState,
    place_index: usize,
    pop: usize,
    named: &Population,
    sex: Sex,
    ledger: &StagedLedger,
) -> Result<Option<EmploymentChoice>, DataError> {
    select_primary_impl(rules, place, pop, named, sex, Some((place_index, ledger)))
}

/// Count original anonymous adults who can be selected for the next movement hire.
/// All eligible workers count while a shared leave slot remains; the caller applies
/// leave, range, offer and destination sex-capacity eligibility.
///
/// # Errors
/// Rejects an inconsistent home or employment roster.
pub fn movement_pool(
    rules: &Rules,
    place: &PlaceState,
    place_index: usize,
    pop: usize,
    named: &Population,
    ledger: &StagedLedger,
) -> Result<SexCounts, DataError> {
    let population = place.pops.get(pop).ok_or_else(fail)?;
    let home = place
        .trade
        .anonymous_at_home(pop, &population.cells, named)
        .ok_or_else(fail)?;
    let rosters = crate::place_ageing::rosters(rules, place, pop).ok_or_else(fail)?;
    let mut unemployed = [0_u64; 2];
    for (index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
        let employed = rosters[index]
            .iter()
            .try_fold(0_u64, |n, job| n.checked_add(job.count))
            .ok_or_else(fail)?;
        unemployed[index] = home
            .cell_count(sex, Stage::Adult)
            .checked_sub(employed)
            .ok_or_else(fail)?;
    }
    let mut original_ordinary = [0_u64; 2];
    let mut original_managers = [0_u64; 2];
    let mut all_ordinary = 0_u64;
    for (index, building) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(fail)?;
        let levels = if definition.methods.is_empty() {
            vec![building.levels]
        } else {
            crate::working_method_levels(building)?
        };
        let id = u32::try_from(index).map_err(|_| fail())?;
        for pool in crate::building_job_pools(definition, &levels)? {
            for sex_index in 0..2 {
                let live = rosters[sex_index]
                    .iter()
                    .find(|row| row.building == id && row.job == pool.job.id)
                    .map_or(0, |row| row.count);
                if !pool.job.manager {
                    all_ordinary = all_ordinary.checked_add(live).ok_or_else(fail)?;
                }
                let staged = ledger
                    .incoming_jobs
                    .get(&(
                        place_index,
                        pop,
                        id,
                        pool.job.id.clone(),
                        u8::try_from(sex_index).map_err(|_| fail())?,
                    ))
                    .copied()
                    .unwrap_or(0);
                let available = live.checked_sub(staged).ok_or_else(fail)?;
                let total = if pool.job.manager {
                    &mut original_managers[sex_index]
                } else {
                    &mut original_ordinary[sex_index]
                };
                *total = total.checked_add(available).ok_or_else(fail)?;
            }
        }
    }
    let mut total = [0_u64; 2];
    for index in 0..2 {
        total[index] = unemployed[index]
            .checked_add(original_ordinary[index])
            .and_then(|n| {
                n.checked_add(if all_ordinary == 0 {
                    original_managers[index]
                } else {
                    0
                })
            })
            .ok_or_else(fail)?;
    }
    Ok(SexCounts {
        men: total[0],
        women: total[1],
    })
}

fn select_primary_impl(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    named: &Population,
    sex: Sex,
    month: Option<(usize, &StagedLedger)>,
) -> Result<Option<EmploymentChoice>, DataError> {
    let population = place.pops.get(pop).ok_or_else(fail)?;
    let home = place
        .trade
        .anonymous_at_home(pop, &population.cells, named)
        .ok_or_else(fail)?;
    let rosters = crate::place_ageing::rosters(rules, place, pop).ok_or_else(fail)?;
    let sex_index = usize::from(sex == Sex::Woman);
    let employed = rosters[sex_index]
        .iter()
        .try_fold(0_u64, |n, row| n.checked_add(row.count))
        .ok_or_else(fail)?;
    let free = home
        .cell_count(sex, Stage::Adult)
        .checked_sub(employed)
        .ok_or_else(fail)?;
    if free > 0 {
        return Ok(Some(EmploymentChoice::Unemployed));
    }
    let mut candidates = Vec::new();
    let mut ordinary_total = 0_u64;
    for (index, building) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(fail)?;
        let levels = if definition.methods.is_empty() {
            vec![building.levels]
        } else {
            crate::working_method_levels(building)?
        };
        let pools = crate::building_job_pools(definition, &levels)?;
        let id = u32::try_from(index).map_err(|_| fail())?;
        let count = |s: usize, job: &str| {
            rosters[s]
                .iter()
                .find(|row| row.building == id && row.job == job)
                .map_or(0, |row| row.count)
        };
        let mut building_ordinary = 0_u64;
        for pool in pools.iter().filter(|p| !p.job.manager) {
            building_ordinary = building_ordinary
                .checked_add(count(0, &pool.job.id))
                .and_then(|n| n.checked_add(count(1, &pool.job.id)))
                .ok_or_else(fail)?;
        }
        ordinary_total = ordinary_total
            .checked_add(building_ordinary)
            .ok_or_else(fail)?;
        for (order, pool) in pools.iter().enumerate() {
            let incoming = month
                .and_then(|(place, ledger)| {
                    ledger
                        .incoming_jobs
                        .get(&(
                            place,
                            pop,
                            id,
                            pool.job.id.clone(),
                            u8::from(sex == Sex::Woman),
                        ))
                        .copied()
                })
                .unwrap_or(0);
            if count(sex_index, &pool.job.id)
                .checked_sub(incoming)
                .ok_or_else(fail)?
                > 0
            {
                candidates.push((
                    pool.job.manager,
                    std::cmp::Reverse(building_ordinary),
                    index,
                    building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
                    order,
                    pool.job.id.clone(),
                ));
            }
        }
    }
    candidates.retain(|candidate| !candidate.0 || ordinary_total == 0);
    candidates.sort();
    candidates
        .into_iter()
        .next()
        .map(|(_, _, building, _, _, job)| {
            Ok(EmploymentChoice::Job {
                building: u32::try_from(building).map_err(|_| fail())?,
                job,
            })
        })
        .transpose()
}

/// One local class-change movement and the job receiving its primaries.
pub struct LocalMove<'a> {
    /// Source population slot.
    pub source_pop: usize,
    /// Existing destination population slot.
    pub destination_pop: usize,
    /// Destination building.
    pub destination_building: usize,
    /// Destination job identifier.
    pub destination_job: &'a str,
    /// Named-character census in the source pop.
    pub named: &'a Population,
    /// Primaries, each with fixed employment membership.
    pub primaries: &'a [Primary],
    /// Religious primary movers go alone.
    pub alone: bool,
}

/// Move local primaries and their memberships now, deferring their assets and averages.
/// The ledger records the group and settles it after monthly hiring.
///
/// # Errors
/// Rejects invalid selected states or job capacity without mutation.
pub fn move_local_primary_deferred(
    rules: &Rules,
    place: &mut PlaceState,
    place_index: usize,
    request: &LocalMove<'_>,
    ledger: &mut StagedLedger,
) -> Result<u64, DataError> {
    if request.source_pop == request.destination_pop
        || request.source_pop >= place.pops.len()
        || request.destination_pop >= place.pops.len()
        || request.destination_building >= place.buildings.len()
        || request.primaries.is_empty()
    {
        return Err(fail());
    }
    let mut next = place.clone();
    let mut next_ledger = ledger.clone();
    next_ledger.check_original_primaries(
        rules,
        &next,
        place_index,
        request.source_pop,
        request.primaries,
    )?;
    let primary_request = LocalMove {
        alone: true,
        ..*request
    };
    let Prepared {
        counts,
        selected,
        moved,
        ..
    } = prepare_source(rules, &mut next, &primary_request)?;
    let template = next.pops[request.destination_pop].clone();
    let staged = next_ledger.stage_for(
        (place_index, request.source_pop),
        (place_index, request.destination_pop),
        &template,
    )?;
    let (source, destination) = if request.source_pop < request.destination_pop {
        let (left, right) = next.pops.split_at_mut(request.destination_pop);
        (&mut left[request.source_pop], &mut right[0])
    } else {
        let (left, right) = next.pops.split_at_mut(request.source_pop);
        (&mut right[0], &mut left[request.destination_pop])
    };
    for sex in [Sex::Man, Sex::Woman] {
        let count = counts[crate::deaths::DeathPlans::index(sex, Stage::Adult)];
        for _ in 0..count {
            if !staged.move_person(source, destination, sex, Stage::Adult) {
                return Err(fail());
            }
        }
    }
    assign_destination(rules, &mut next, request, &selected)?;
    for primary in request.primaries {
        next_ledger.note(
            (place_index, request.source_pop),
            (place_index, request.destination_pop),
            primary.sex,
            primary.employment == EmploymentChoice::Unemployed,
            request.alone,
            false,
            0,
        )?;
        next_ledger.record_incoming_job(
            place_index,
            request.destination_pop,
            request.destination_building,
            request.destination_job,
            primary.sex,
        )?;
    }
    *place = next;
    *ledger = next_ledger;
    Ok(moved)
}

/// Move selected people and assign the primary workers atomically.
/// Goods, balances and claims move with the group. The caller consumes hiring and leave budgets.
///
/// # Errors
/// Rejects invalid selected states, condition memberships or job capacity without mutation.
pub fn move_local(
    rules: &Rules,
    place: &mut PlaceState,
    request: &LocalMove<'_>,
) -> Result<u64, DataError> {
    if request.source_pop == request.destination_pop
        || request.source_pop >= place.pops.len()
        || request.destination_pop >= place.pops.len()
        || request.destination_building >= place.buildings.len()
        || request.primaries.is_empty()
    {
        return Err(fail());
    }
    let mut next = place.clone();
    let Prepared {
        source_snapshot,
        source_size,
        counts,
        selected,
        moved,
    } = prepare_source(rules, &mut next, request)?;
    let (source, destination) = if request.source_pop < request.destination_pop {
        let (left, right) = next.pops.split_at_mut(request.destination_pop);
        (&mut left[request.source_pop], &mut right[0])
    } else {
        let (left, right) = next.pops.split_at_mut(request.source_pop);
        (&mut right[0], &mut left[request.destination_pop])
    };
    if !crate::population_transfer::move_group(source, destination, counts) {
        return Err(fail());
    }
    assign_destination(rules, &mut next, request, &selected)?;
    if next.pops[request.source_pop].workers == 0 && next.pops[request.source_pop].dependents == 0 {
        for building in &mut next.buildings {
            if building.heir.and_then(|slot| usize::try_from(slot).ok()) == Some(request.source_pop)
            {
                building.heir = None;
            }
            if building
                .opening_owner
                .and_then(|slot| usize::try_from(slot).ok())
                == Some(request.source_pop)
            {
                building.opening_owner = None;
            }
        }
    }
    crate::transfer_movement_assets(
        rules,
        std::slice::from_mut(&mut next),
        0,
        request.source_pop,
        0,
        request.destination_pop,
        &source_snapshot,
        moved,
        moved,
        source_size,
    )?;
    *place = next;
    Ok(moved)
}

struct Prepared {
    source_snapshot: crate::PopState,
    source_size: u64,
    counts: [u64; 10],
    selected: SexCounts,
    moved: u64,
}

fn prepare_source(
    rules: &Rules,
    next: &mut PlaceState,
    request: &LocalMove<'_>,
) -> Result<Prepared, DataError> {
    let source_snapshot = next.pops[request.source_pop].clone();
    let source_size = source_snapshot
        .workers
        .checked_add(source_snapshot.dependents)
        .ok_or_else(fail)?;
    let home = next
        .trade
        .anonymous_at_home(
            request.source_pop,
            &next.pops[request.source_pop].cells,
            request.named,
        )
        .ok_or_else(fail)?;
    let original_rosters =
        crate::place_ageing::rosters(rules, next, request.source_pop).ok_or_else(fail)?;
    let total = |sex: usize| {
        original_rosters[sex]
            .iter()
            .try_fold(0_u64, |sum, row| sum.checked_add(row.count))
    };
    let employed = SexCounts {
        men: total(0).ok_or_else(fail)?,
        women: total(1).ok_or_else(fail)?,
    };
    let mut selected = SexCounts::default();
    let mut selected_unemployed = SexCounts::default();
    for primary in request.primaries {
        let sex_index = usize::from(primary.sex == Sex::Woman);
        let rosters =
            crate::place_ageing::rosters(rules, next, request.source_pop).ok_or_else(fail)?;
        let employed_now = rosters[sex_index]
            .iter()
            .try_fold(0_u64, |sum, row| sum.checked_add(row.count))
            .ok_or_else(fail)?;
        let reserved = if primary.sex == Sex::Man {
            selected.men
        } else {
            selected.women
        };
        let unemployed = home
            .cell_count(primary.sex, Stage::Adult)
            .checked_sub(employed_now)
            .and_then(|n| n.checked_sub(reserved))
            .ok_or_else(fail)?;
        if !next.pops[request.source_pop].employment_allocations[sex_index].take_fixed(
            unemployed,
            &rosters[sex_index],
            &primary.employment,
        ) {
            return Err(fail());
        }
        let n = if primary.sex == Sex::Man {
            &mut selected.men
        } else {
            &mut selected.women
        };
        *n = n.checked_add(1).ok_or_else(fail)?;
        if let EmploymentChoice::Job { building, job } = &primary.employment {
            let index = usize::try_from(*building).map_err(|_| fail())?;
            let entry = next
                .buildings
                .get_mut(index)
                .and_then(|b| b.employment.get_mut(request.source_pop))
                .ok_or_else(fail)?;
            if !entry.remove_sex_job(job, primary.sex, 1) {
                return Err(fail());
            }
            next.pops[request.source_pop].employment[index] = entry.clone();
        } else {
            let n = if primary.sex == Sex::Man {
                &mut selected_unemployed.men
            } else {
                &mut selected_unemployed.women
            };
            *n = n.checked_add(1).ok_or_else(fail)?;
        }
    }
    let mut counts = if request.alone {
        [0; 10]
    } else {
        crate::population_transfer::plan_group(&home, &employed, &selected, &selected_unemployed)
            .ok_or_else(fail)?
    };
    if request.alone {
        counts[crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult)] = selected.men;
        counts[crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult)] = selected.women;
    }
    let moved = counts
        .into_iter()
        .try_fold(0_u64, u64::checked_add)
        .ok_or_else(fail)?;
    Ok(Prepared {
        source_snapshot,
        source_size,
        counts,
        selected,
        moved,
    })
}

fn assign_destination(
    rules: &Rules,
    next: &mut PlaceState,
    request: &LocalMove<'_>,
    selected: &SexCounts,
) -> Result<(), DataError> {
    let building = &next.buildings[request.destination_building];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    let levels = if definition.methods.is_empty() {
        vec![building.levels]
    } else {
        crate::working_method_levels(building)?
    };
    let pool = crate::building_job_pools(definition, &levels)?
        .into_iter()
        .find(|pool| pool.job.id == request.destination_job)
        .ok_or_else(fail)?;
    let mut occupied = SexCounts::default();
    for entry in &building.employment {
        let counts = entry
            .sex_jobs
            .get(request.destination_job)
            .cloned()
            .unwrap_or_default();
        occupied.men = occupied.men.checked_add(counts.men).ok_or_else(fail)?;
        occupied.women = occupied.women.checked_add(counts.women).ok_or_else(fail)?;
    }
    let after_men = occupied.men.checked_add(selected.men).ok_or_else(fail)?;
    let after_women = occupied
        .women
        .checked_add(selected.women)
        .ok_or_else(fail)?;
    let max = pool.job.sex_max.as_ref();
    if after_men.checked_add(after_women).ok_or_else(fail)? > pool.places
        || after_men
            > crate::population::sex_capacity(pool.places, max.map_or(1000, |v| v.men))
                .ok_or_else(fail)?
        || after_women
            > crate::population::sex_capacity(pool.places, max.map_or(1000, |v| v.women))
                .ok_or_else(fail)?
    {
        return Err(fail());
    }
    let entry =
        &mut next.buildings[request.destination_building].employment[request.destination_pop];
    if (selected.men > 0 && !entry.add_sex_job(request.destination_job, Sex::Man, selected.men))
        || (selected.women > 0
            && !entry.add_sex_job(request.destination_job, Sex::Woman, selected.women))
    {
        return Err(fail());
    }
    next.pops[request.destination_pop].employment[request.destination_building] = entry.clone();
    next.buildings[request.destination_building].abandoned = false;
    crate::resolve_owner_shares(next, request.destination_building)?;
    Ok(())
}

/// One cross-place movement, creating a destination pop when none matches.
pub struct RemoteMove<'a> {
    /// Source place index.
    pub source_place: usize,
    /// Source pop slot.
    pub source_pop: usize,
    /// Destination place index.
    pub destination_place: usize,
    /// Destination pop kind.
    pub destination_kind: &'a str,
    /// Destination building index.
    pub destination_building: usize,
    /// Destination job identifier.
    pub destination_job: &'a str,
    /// Named census in the source pop.
    pub named: &'a Population,
    /// Primaries with fixed source employment.
    pub primaries: &'a [Primary],
    /// Religious primary movers go alone.
    pub alone: bool,
    /// Destination's full-day heating degree-hours.
    pub degree_hours: u64,
}

/// Move cross-place primaries and memberships, deferring assets, averages and new-pop cold cover.
/// Returns the number of primaries, destination pop slot, and whether that pop was created.
///
/// # Errors
/// Rejects invalid selected states, destination capacity, or arithmetic without mutation.
#[expect(
    clippy::too_many_lines,
    reason = "The deferred move validates and stages both sides together."
)]
pub fn move_remote_primary_deferred(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    request: &RemoteMove<'_>,
    ledger: &mut StagedLedger,
) -> Result<(u64, usize, bool), DataError> {
    if request.source_place == request.destination_place
        || request.source_place >= economy.places.len()
        || request.destination_place >= economy.places.len()
        || request.source_pop >= economy.places[request.source_place].pops.len()
        || request.destination_building >= economy.places[request.destination_place].buildings.len()
        || request.primaries.is_empty()
    {
        return Err(fail());
    }
    let mut next = economy.clone();
    let mut next_ledger = ledger.clone();
    next_ledger.check_original_primaries(
        rules,
        &next.places[request.source_place],
        request.source_place,
        request.source_pop,
        request.primaries,
    )?;
    let source = &next.places[request.source_place].pops[request.source_pop];
    let culture = source.culture.clone();
    let religion = source.religion.clone();
    let previous_len = next.places[request.destination_place].pops.len();
    let destination_pop = crate::ensure_pop_with_estates(
        &mut next.places[request.destination_place],
        request.destination_kind,
        &culture,
        &religion,
        &mut next.next_pop_serial,
        &next.contracts,
    )?;
    let formed = destination_pop == previous_len
        || (next.places[request.destination_place].pops[destination_pop].workers == 0
            && next.places[request.destination_place].pops[destination_pop].dependents == 0);
    let local = LocalMove {
        source_pop: request.source_pop,
        destination_pop,
        destination_building: request.destination_building,
        destination_job: request.destination_job,
        named: request.named,
        primaries: request.primaries,
        alone: true,
    };
    let Prepared {
        counts,
        selected,
        moved,
        ..
    } = prepare_source(rules, &mut next.places[request.source_place], &local)?;
    let template = next.places[request.destination_place].pops[destination_pop].clone();
    let staged = next_ledger.stage_for(
        (request.source_place, request.source_pop),
        (request.destination_place, destination_pop),
        &template,
    )?;
    let (source, destination) = if request.source_place < request.destination_place {
        let (left, right) = next.places.split_at_mut(request.destination_place);
        (
            &mut left[request.source_place].pops[request.source_pop],
            &mut right[0].pops[destination_pop],
        )
    } else {
        let (left, right) = next.places.split_at_mut(request.source_place);
        (
            &mut right[0].pops[request.source_pop],
            &mut left[request.destination_place].pops[destination_pop],
        )
    };
    for sex in [Sex::Man, Sex::Woman] {
        let count = counts[crate::deaths::DeathPlans::index(sex, Stage::Adult)];
        for _ in 0..count {
            if !staged.move_person(source, destination, sex, Stage::Adult) {
                return Err(fail());
            }
        }
    }
    assign_destination(
        rules,
        &mut next.places[request.destination_place],
        &local,
        &selected,
    )?;
    for (index, primary) in request.primaries.iter().enumerate() {
        next_ledger.note(
            (request.source_place, request.source_pop),
            (request.destination_place, destination_pop),
            primary.sex,
            primary.employment == EmploymentChoice::Unemployed,
            request.alone,
            formed && index == 0,
            request.degree_hours,
        )?;
        next_ledger.record_incoming_job(
            request.destination_place,
            destination_pop,
            request.destination_building,
            request.destination_job,
            primary.sex,
        )?;
    }
    *economy = next;
    *ledger = next_ledger;
    Ok((moved, destination_pop, destination_pop == previous_len))
}

/// Move a selected group across places and return people moved and destination slot.
/// A new pop starts with empty carries and cold cover based on its transferred fuel.
/// The noon planner then creates its death and delivery plans along with the other pops.
///
/// # Errors
/// Rejects invalid inputs, selected states, job capacity, or arithmetic without mutation.
pub fn move_remote(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    request: &RemoteMove<'_>,
) -> Result<(u64, usize), DataError> {
    if request.source_place == request.destination_place
        || request.source_place >= economy.places.len()
        || request.destination_place >= economy.places.len()
        || request.source_pop >= economy.places[request.source_place].pops.len()
        || request.destination_building >= economy.places[request.destination_place].buildings.len()
        || request.primaries.is_empty()
    {
        return Err(fail());
    }
    let mut next = economy.clone();
    let source = &next.places[request.source_place].pops[request.source_pop];
    let culture = source.culture.clone();
    let religion = source.religion.clone();
    let previous_len = next.places[request.destination_place].pops.len();
    let destination_pop = crate::ensure_pop_with_estates(
        &mut next.places[request.destination_place],
        request.destination_kind,
        &culture,
        &religion,
        &mut next.next_pop_serial,
        &next.contracts,
    )?;
    let created = destination_pop == previous_len;
    let local = LocalMove {
        source_pop: request.source_pop,
        destination_pop,
        destination_building: request.destination_building,
        destination_job: request.destination_job,
        named: request.named,
        primaries: request.primaries,
        alone: request.alone,
    };
    let Prepared {
        source_snapshot,
        source_size,
        counts,
        selected,
        moved,
    } = prepare_source(rules, &mut next.places[request.source_place], &local)?;
    let (source, destination) = if request.source_place < request.destination_place {
        let (left, right) = next.places.split_at_mut(request.destination_place);
        (
            &mut left[request.source_place].pops[request.source_pop],
            &mut right[0].pops[destination_pop],
        )
    } else {
        let (left, right) = next.places.split_at_mut(request.source_place);
        (
            &mut right[0].pops[request.source_pop],
            &mut left[request.destination_place].pops[destination_pop],
        )
    };
    if !crate::population_transfer::move_group(source, destination, counts) {
        return Err(fail());
    }
    assign_destination(
        rules,
        &mut next.places[request.destination_place],
        &local,
        &selected,
    )?;
    let source = &mut next.places[request.source_place];
    if source.pops[request.source_pop].workers == 0
        && source.pops[request.source_pop].dependents == 0
    {
        for building in &mut source.buildings {
            if building.heir.and_then(|slot| usize::try_from(slot).ok()) == Some(request.source_pop)
            {
                building.heir = None;
            }
            if building
                .opening_owner
                .and_then(|slot| usize::try_from(slot).ok())
                == Some(request.source_pop)
            {
                building.opening_owner = None;
            }
        }
    }
    crate::transfer_movement_assets(
        rules,
        &mut next.places,
        request.source_place,
        request.source_pop,
        request.destination_place,
        destination_pop,
        &source_snapshot,
        moved,
        moved,
        source_size,
    )?;
    if created {
        let pop = &mut next.places[request.destination_place].pops[destination_pop];
        pop.cold_state.cover_pm =
            crate::fuel::initial_cold_coverage(rules, pop, request.degree_hours)?;
    }
    *economy = next;
    Ok((moved, destination_pop))
}
