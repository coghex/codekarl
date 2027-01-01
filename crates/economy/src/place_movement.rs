//! Move selected anonymous primaries and their households between local pops.

use crate::{
    DataError, PlaceState, Rules, SexCounts, missing_data,
    population::{EmploymentChoice, Population, Sex, Stage},
};
use std::collections::{BTreeMap, BTreeSet};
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

type PlacedJobs = BTreeMap<(usize, usize, u32, String, u8), u64>;

fn marked(
    jobs: &PlacedJobs,
    place: usize,
    pop: usize,
    building: usize,
    job: &str,
    sex: Sex,
) -> u64 {
    let Ok(building) = u32::try_from(building) else {
        return 0;
    };
    let key = (
        place,
        pop,
        building,
        job.to_owned(),
        u8::from(sex == Sex::Woman),
    );
    jobs.get(&key).copied().unwrap_or(0)
}

/// Who took which job in a month's hiring.
pub(crate) struct Placements(PlacedJobs);

impl Placements {
    /// How many of a pop's workers in a job took their place there.
    pub(crate) fn placed(
        &self,
        place: usize,
        pop: usize,
        building: usize,
        job: &str,
        sex: Sex,
    ) -> u64 {
        marked(&self.0, place, pop, building, job, sex)
    }
}

/// Monthly primary arrivals and the original source snapshots awaiting settlement.
#[derive(Clone, Default)]
pub struct StagedLedger {
    sources: BTreeMap<(usize, usize), StagedSource>,
    pairs: BTreeMap<(usize, usize, usize, usize), StagedPair>,
    /// Workers by place, pop, building, job and sex who took that job this month, arrivals or not. Nobody recruits them again
    /// before the next month (CK-873).
    incoming_jobs: PlacedJobs,
    stock_flows: Vec<(Vec<u64>, Vec<u64>)>,
    /// Night soil that the parts of loads people brought made up in the last settlement, and what of it found no room, by place and
    /// good (CK-875). Nobody carried it, so it is no flow of the movers' goods.
    night_soil: BTreeMap<usize, [Vec<u64>; 2]>,
    /// Places where a primary was the last to leave a pop. A later arrival can fill the slot
    /// before the settlement, which then cannot see it from the head counts.
    emptied_places: BTreeSet<usize>,
}

impl std::fmt::Debug for StagedLedger {
    /// As derived, but `night_soil` and `emptied_places` are shown only when there are any: a test pins the text by digest.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            sources,
            pairs,
            incoming_jobs,
            stock_flows,
            night_soil,
            emptied_places,
        } = self;
        let mut out = f.debug_struct("StagedLedger");
        out.field("sources", sources)
            .field("pairs", pairs)
            .field("incoming_jobs", incoming_jobs)
            .field("stock_flows", stock_flows);
        if !night_soil.is_empty() {
            out.field("night_soil", night_soil);
        }
        if !emptied_places.is_empty() {
            out.field("emptied_places", emptied_places);
        }
        out.finish()
    }
}

impl StagedLedger {
    /// The goods that entered each place's stores in the last settlement, and those that left them: carried by movers to and from
    /// other places, returned by the ended jobs of an emptied pop, and lost when nothing took what it left.
    pub(crate) fn stock_flows(&self) -> &[(Vec<u64>, Vec<u64>)] {
        &self.stock_flows
    }

    /// The night soil that each place's new people completed in the last settlement, and what of it was lost.
    pub(crate) fn night_soil(&self) -> &BTreeMap<usize, [Vec<u64>; 2]> {
        &self.night_soil
    }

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
                .map_or(0, |row| row.count)
                .saturating_sub(
                    place
                        .buildings
                        .get(*building as usize)
                        .and_then(|b| b.employment.get(pop))
                        .map_or(0, |entry| entry.labour_count(job, primary.sex)),
                );
            if *count > live.checked_sub(held).ok_or_else(fail)? {
                return Err(fail());
            }
        }
        Ok(())
    }

    /// Mark one worker as placed in a job this month: a hire, an arrival, or a move from another job.
    pub(crate) fn record_placed(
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

    /// Take back the mark of one worker in a job: who came home to their own building may still take a better job (CK-713).
    ///
    /// # Errors
    /// Rejects a job without a marked worker.
    pub(crate) fn unmark(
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
        let count = self.incoming_jobs.get_mut(&key).ok_or_else(fail)?;
        *count = count.checked_sub(1).ok_or_else(fail)?;
        if *count == 0 {
            self.incoming_jobs.remove(&key);
        }
        Ok(())
    }

    /// How many of a pop's workers in a job took their place there this month.
    pub(crate) fn placed(
        &self,
        place: usize,
        pop: usize,
        building: usize,
        job: &str,
        sex: Sex,
    ) -> u64 {
        marked(&self.incoming_jobs, place, pop, building, job, sex)
    }

    /// Everybody's marks of this month, to outlast the settlement of the households.
    pub(crate) fn placements(&self) -> Placements {
        Placements(self.incoming_jobs.clone())
    }

    /// Record the moves within one building before the month's hiring turns. Who moves on from a job where nobody else is left to
    /// move takes their mark along.
    ///
    /// # Errors
    /// Rejects an overflowing count.
    pub(crate) fn record_internal(
        &mut self,
        place: usize,
        building: usize,
        moves: &[crate::switching::InternalMove],
    ) -> Result<(), DataError> {
        for step in moves {
            if self.placed(place, step.pop, building, &step.source, step.sex) > step.left {
                self.unmark(place, step.pop, building, &step.source, step.sex)?;
            }
            self.record_placed(place, step.pop, building, &step.destination, step.sex)?;
        }
        Ok(())
    }

    /// Move one local quitter who has held their job since before the month's hiring, and protect them in the new one.
    ///
    /// # Errors
    /// Rejects an inconsistent roster, a source with only this month's arrivals or an unavailable hire without mutation.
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
        let sex_index = usize::from(quitter.sex == Sex::Woman);
        let source_building = u32::try_from(quitter.building).map_err(|_| fail())?;
        let placed = self.placed(
            place_index,
            quitter.pop,
            quitter.building,
            &quitter.job,
            quitter.sex,
        );
        let rosters = crate::place_ageing::rosters(rules, place, quitter.pop).ok_or_else(fail)?;
        let labour = place
            .buildings
            .get(quitter.building)
            .and_then(|building| building.employment.get(quitter.pop))
            .map_or(0, |entry| entry.labour_count(&quitter.job, quitter.sex));
        let live = rosters[sex_index]
            .iter()
            .find(|row| row.building == source_building && row.job == quitter.job)
            .map_or(0, |row| row.count)
            .saturating_sub(labour);
        if live <= placed {
            return Err(fail());
        }
        let mut next_place = place.clone();
        let mut next_ledger = self.clone();
        let mut next_leave = *leave;
        crate::place_hiring::move_quitter(
            rules,
            &mut next_place,
            named,
            quitter,
            destination,
            job,
            &mut next_leave,
        )?;
        next_ledger.record_placed(place_index, quitter.pop, destination, job, quitter.sex)?;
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

    /// Keep the place of a pop that a primary's move left with nobody, for the settlement.
    fn note_emptied(&mut self, place: usize, source: &crate::PopState) {
        if source.workers == 0 && source.dependents == 0 {
            self.emptied_places.insert(place);
        }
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
        self.sources.get(&source).ok_or_else(fail)?;
        let key = (destination.0, destination.1, source.0, source.1);
        let cell = crate::deaths::DeathPlans::index(sex, Stage::Adult);
        let (primaries, household_primaries) = self.pairs.get(&key).map_or((0, 0), |pair| {
            (pair.primaries[cell], pair.household_primaries)
        });
        let primaries = primaries.checked_add(1).ok_or_else(fail)?;
        let household_primaries = household_primaries
            .checked_add(u64::from(!alone))
            .ok_or_else(fail)?;
        let pair = self.pairs.entry(key).or_default();
        pair.primaries[cell] = primaries;
        pair.household_primaries = household_primaries;
        if created {
            pair.created = true;
            pair.degree_hours = degree_hours;
        }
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
        let mut emptied_places = self.emptied_places.clone();
        let mut stock_flows = vec![
            (
                vec![0_u64; rules.goods.len()],
                vec![0_u64; rules.goods.len()]
            );
            next.places.len()
        ];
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
            let away =
                crate::population_transfer::away_counts(&next.places[dp], di).ok_or_else(fail)?;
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
                rules,
                &source_state.snapshot.pop,
                to,
                residents,
                arrivals,
                away,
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
            let goods = crate::staged_assets::transfer_in_transaction(
                rules,
                &mut next,
                (sp, si),
                (dp, di),
                &mut source_state.snapshot,
                people,
            )?;
            if sp != dp {
                for (good, amount) in goods.into_iter().enumerate() {
                    stock_flows[sp].1[good] = stock_flows[sp].1[good]
                        .checked_add(amount)
                        .ok_or_else(fail)?;
                    stock_flows[dp].0[good] = stock_flows[dp].0[good]
                        .checked_add(amount)
                        .ok_or_else(fail)?;
                }
            }
            crate::ForgottenOwner::clear(&mut next.places[sp], si);
            let left = &next.places[sp].pops[si];
            if left.workers == 0 && left.dependents == 0 {
                emptied_places.insert(sp);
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
            crate::security::sample_new_pop(rules, &mut next.places[place], pop)?;
        }
        if !next.contracts.credit.is_empty() {
            let locations: BTreeMap<_, _> = next
                .places
                .iter()
                .flat_map(|place| place.pops.iter().map(|pop| (pop.id, place.id.clone())))
                .collect();
            for (&source, arrivals) in &arrivals_by_source {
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
        // Only now: an heir is chosen from who works in a building after every arrival of the step.
        for place in emptied_places {
            crate::resolve_place_ownership(&mut next.places[place])?;
        }
        // Each source's part of a load of night soil is shared once, and only then joined to what the others brought (CK-875).
        let mut brought = crate::night_soil::Brought::default();
        for (&source, arrivals) in &arrivals_by_source {
            let original = &sources.get(&source).ok_or_else(fail)?.snapshot.pop;
            brought.share(&mut next.places, source, original, arrivals)?;
        }
        let mut night_soil = BTreeMap::<usize, [Vec<u64>; 2]>::new();
        for ((place, pop), kcal) in brought.0 {
            let rows = crate::night_soil::arrive(rules, &mut next.places[place], pop, kcal)?;
            if rows[0].iter().all(|&units| units == 0) {
                continue;
            }
            let totals = night_soil
                .entry(place)
                .or_insert_with(|| [vec![0; rules.goods.len()], vec![0; rules.goods.len()]]);
            for (total, units) in totals.iter_mut().flatten().zip(rows.iter().flatten()) {
                *total = total.checked_add(*units).ok_or_else(fail)?;
            }
        }
        // What the last movers of a pop could not take passes on once every arrival is in and the owners are settled.
        let left_by = self.pairs.keys().map(|&(_, _, place, pop)| (place, pop));
        for (place, pop) in left_by.collect::<BTreeSet<_>>() {
            let source = next.places.get_mut(place).ok_or_else(fail)?;
            let [returned, lost] =
                crate::last_person_assets::pass_on_after_move(rules, source, pop)?;
            let (entered, left) = stock_flows.get_mut(place).ok_or_else(fail)?;
            for (total, units) in entered
                .iter_mut()
                .chain(left)
                .zip(returned.iter().chain(&lost))
            {
                *total = total.checked_add(*units).ok_or_else(fail)?;
            }
        }
        *economy = next;
        #[cfg(feature = "test-fixtures")]
        test_trace::record(observations);
        self.sources.clear();
        self.pairs.clear();
        self.incoming_jobs.clear();
        self.emptied_places.clear();
        self.stock_flows = stock_flows;
        self.night_soil = night_soil;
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
    let refilled = next.places[request.destination_place].pops[request.destination_pop].workers
        == 0
        && next.places[request.destination_place].pops[request.destination_pop].dependents == 0;
    let away = crate::population_transfer::away_counts(
        &next.places[request.destination_place],
        request.destination_pop,
    )
    .ok_or_else(fail)?;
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
    if !crate::population_transfer::move_group(rules, from, to, counts, away) {
        return Err(fail());
    }
    crate::ForgottenOwner::clear(&mut next.places[request.source_place], request.source_pop);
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
    if refilled {
        crate::security::sample_new_pop(
            rules,
            &mut next.places[request.destination_place],
            request.destination_pop,
        )?;
    }
    crate::resolve_emptied_pop(&mut next.places[request.source_place], request.source_pop)?;
    *economy = next;
    Ok(moved)
}

mod selection;
mod transfer;
pub use selection::{movement_pool, select_primary, select_primary_for_month};
pub use transfer::{
    LocalMove, RemoteMove, move_local, move_local_primary_deferred, move_remote,
    move_remote_primary_deferred,
};

#[cfg(test)]
mod pair_tests;

pub(crate) use transfer::{move_local_primary_in_transaction, move_remote_primary_in_transaction};
