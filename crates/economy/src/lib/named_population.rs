//! Named character births, deaths, moves and their undo records.

use super::{
    BTreeMap, BuildingState, DataError, EconomyState, PlaceState, PopGenetics, PopState, Rules,
    births, building_condition, building_job_pools, contracts, deaths, food_energy,
    last_person_assets::AssetUndo, missing_data, place_deaths, population, population_transfer,
    resolve_place_ownership, security, staged_assets, transfer_last_work, transfer_wage_claims,
    weight,
};

/// How the goods of a named person go along when they join another pop. The meals decide where goods that find no room go, so the crate of
/// the meals does this.
pub trait MovedAssets: std::fmt::Debug {
    /// Carries what the last person of `from` owns to `to`, and passes on what stays behind. An error can leave the economy half changed:
    /// the caller puts it back.
    ///
    /// # Errors
    /// Refuses holdings that do not match the rules, or do not fit.
    fn carry_last_person_assets(
        &self,
        economy: &mut EconomyState,
        rules: &Rules,
        from: (&str, usize),
        to: (&str, usize),
        snapshot: staged_assets::Snapshot,
    ) -> Result<(), DataError>;

    /// Once one person of `from` has joined `to` and `staying` people are left: divides the unfinished load of night soil by heads. An error
    /// can leave the economy half changed: the caller puts it back.
    ///
    /// # Errors
    /// Refuses a load that does not fit.
    fn carry_unfinished_load(
        &self,
        economy: &mut EconomyState,
        rules: &Rules,
        from: (&str, usize),
        to: (&str, usize),
        staying: u64,
    ) -> Result<(), DataError>;
}

/// The rules that settle a move, with who carries the goods.
type Settling<'a> = (&'a Rules, &'a dyn MovedAssets);

/// What a removed character head took from a pop, so that it can be put back if the death it belongs to does not commit (CK-364).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeadUndo {
    staged: Option<StagedHead>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StagedHead {
    place: String,
    slot: usize,
    worker: bool,
    /// Exact cell removed for a named in-play person; absent in the provisional opening.
    person: Option<population::PersonCell>,
    named_death: Option<(String, population::Sex)>,
    /// The building and job whose position was released.
    release: Option<(usize, String, Option<population::Sex>)>,
    /// What the buildings recorded of the pop as an owner, restored if the removal is undone.
    forgotten_owner: crate::ForgottenOwner,
    /// Wage claims and worked days cleared by an extinction death, restored if the death is undone.
    lapsed_work: place_deaths::LapsedWork,
    /// A hold created for this death, removed again if the staged death is undone.
    estate: Option<u64>,
    /// The place's buildings before their owners were settled, whole so that no field is missed; kept only when the removal emptied
    /// the pop.
    buildings: Option<Vec<BuildingState>>,
    /// Whether the removal was counted as a pending death (a death), not a move between pops (CK-366).
    counted: bool,
    /// The places and the supper ledger before, whole; kept only when a death ended unstarted trade jobs or a last person moved assets.
    before_assets: Option<AssetUndo>,
}

/// What a head moved between two pops took from them, so that the move can be put back (CK-366): the source's head and released
/// position, and the destination's head and genetic state as they were.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoveUndo {
    staged: Option<StagedMove>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StagedMove {
    head: HeadUndo,
    destination: (String, usize),
    worker: bool,
    genetics: PopGenetics,
    sick_share_millionths: u32,
    /// Each building's arrears, current claims and worth drawn, before the move.
    claims: Vec<[BTreeMap<u32, u64>; 3]>,
    /// The days worked at the source's place, before a last-person move.
    worked_days: Option<BTreeMap<(u32, u32, String), u64>>,
    /// Contract state before a last-person move, for transactional rollback.
    contracts: Option<contracts::ContractBook>,
    /// Destination security state before refilling a zero-person pop, for transactional rollback.
    security: Option<(u16, Option<security::Snapshot>)>,
    /// The destination's body and stores before the head joined them (CK-538 rule 11), for transactional rollback.
    body: Option<(weight::CellWeights, food_energy::NutrientStatus)>,
}

impl EconomyState {
    /// Enter the opening builder's unsplit population phase.
    pub fn begin_provisional_opening(&mut self) {
        self.provisional_opening = true;
    }

    /// End the opening phase once every population has been split into cells.
    ///
    /// # Errors
    /// Refuses unsplit or inconsistent population totals.
    pub fn finish_provisional_opening(&mut self) -> Result<(), DataError> {
        if self.places.iter().flat_map(|place| &place.pops).any(|pop| {
            let workers = u128::from(pop.cells.men.adults) + u128::from(pop.cells.women.adults);
            let dependents = [&pop.cells.men, &pop.cells.women]
                .iter()
                .map(|s| {
                    u128::from(s.infants)
                        + u128::from(s.children)
                        + u128::from(s.disabled)
                        + u128::from(s.elders)
                })
                .sum::<u128>();
            u128::from(pop.workers) != workers || u128::from(pop.dependents) != dependents
        }) {
            return Err(missing_data(
                "population.provisional_opening".into(),
                "population cells do not match the totals",
            ));
        }
        self.provisional_opening = false;
        Ok(())
    }

    fn require_provisional_opening(&self) -> Result<(), DataError> {
        if self.provisional_opening {
            Ok(())
        } else {
            Err(missing_data(
                "population.provisional_opening".into(),
                "aggregate operation requires the provisional opening",
            ))
        }
    }

    fn pop_mut(&mut self, place: &str, slot: usize) -> Result<&mut PopState, DataError> {
        let place = self
            .places
            .iter_mut()
            .find(|candidate| candidate.id == place)
            .ok_or_else(|| missing_data(format!("places.{place}"), "no such place"))?;
        place
            .pops
            .get_mut(slot)
            .ok_or_else(|| missing_data(format!("places.{}.pops", place.id), "no such pop slot"))
    }

    /// Add `count` dependents to a pop for `count` character births, and count them as pending (CK-364). Nothing changes on an error.
    ///
    /// # Errors
    /// A missing place or pop slot, or a count that overflows.
    pub fn add_character_births(
        &mut self,
        place: &str,
        slot: usize,
        count: u64,
    ) -> Result<(), DataError> {
        self.require_provisional_opening()?;
        let pop = self.pop_mut(place, slot)?;
        let overflow = || missing_data("demography.births".to_owned(), "dependent count overflow");
        let dependents = pop.dependents.checked_add(count).ok_or_else(overflow)?;
        let pending = pop.pending_births.checked_add(count).ok_or_else(overflow)?;
        pop.dependents = dependents;
        pop.pending_births = pending;
        Ok(())
    }

    /// Add and count named newborns without charging anonymous delivery carries.
    ///
    /// # Errors
    /// Refuses invalid cells, missing populations or counter overflow.
    pub fn add_character_births_named(
        &mut self,
        place: &str,
        slot: usize,
        people: &[population::PersonCell],
    ) -> Result<(), DataError> {
        let state = self
            .places
            .iter_mut()
            .find(|p| p.id == place)
            .ok_or_else(|| missing_data("population".into(), "place missing"))?;
        let pop = state
            .pops
            .get_mut(slot)
            .ok_or_else(|| missing_data("population".into(), "pop missing"))?;
        let mut cells = pop.cells.clone();
        let mut demography = pop.demography.clone();
        for &person in people {
            if person.stage != population::Stage::Infant || !cells.add_person(person) {
                return Err(missing_data("population.cell".into(), "invalid newborn"));
            }
            let value = match person.sex {
                population::Sex::Woman => &mut demography.current.births.women,
                population::Sex::Man => &mut demography.current.births.men,
            };
            *value = value
                .checked_add(1)
                .ok_or_else(|| missing_data("counters".into(), "birth count overflow"))?;
        }
        let count = u64::try_from(people.len())
            .map_err(|_| missing_data("population".into(), "birth count overflow"))?;
        let dependents = pop
            .dependents
            .checked_add(count)
            .ok_or_else(|| missing_data("population".into(), "birth count overflow"))?;
        let pop_births = pop
            .counters
            .current
            .births
            .checked_add(count)
            .ok_or_else(|| missing_data("counters".into(), "birth count overflow"))?;
        let place_births = state
            .counters
            .current
            .births
            .checked_add(count)
            .ok_or_else(|| missing_data("counters".into(), "birth count overflow"))?;
        pop.cells = cells;
        pop.demography = demography;
        pop.dependents = dependents;
        pop.counters.current.births = pop_births;
        state.counters.current.births = place_births;
        Ok(())
    }

    /// Add live named newborns and count stillbirths as one atomic delivery.
    ///
    /// # Errors
    /// Refuses invalid populations, newborn cells, or counter overflow without mutation.
    pub fn add_character_delivery_named(
        &mut self,
        place: &str,
        slot: usize,
        people: &[population::PersonCell],
        stillborn: &[population::Sex],
    ) -> Result<(), DataError> {
        let mut next = self.clone();
        next.add_character_births_named(place, slot, people)?;
        let pop = next.pop_mut(place, slot)?;
        for &sex in stillborn {
            if !births::commit_stillbirth(pop, sex) {
                return Err(missing_data("counters".into(), "stillbirth count overflow"));
            }
        }
        *self = next;
        Ok(())
    }

    /// Add one dependent to a pop at the start of a game (CK-370 §3 step 1, the start-only safety net): the pop would otherwise have fewer
    /// heads than characters. It is **not** a birth: nothing is counted as pending. Nothing changes on an error.
    ///
    /// # Errors
    /// A missing place or pop slot, or a dependent count that overflows.
    pub fn add_start_dependent(&mut self, place: &str, slot: usize) -> Result<(), DataError> {
        self.require_provisional_opening()?;
        let pop = self.pop_mut(place, slot)?;
        pop.dependents = pop.dependents.checked_add(1).ok_or_else(|| {
            missing_data("start.dependents".to_owned(), "dependent count overflow")
        })?;
        Ok(())
    }

    /// Move a named person between life stages without drawing anonymous people or employment.
    ///
    /// # Errors
    /// Refuses a missing pop, invalid cells or an overflowing aggregate.
    pub fn age_character_head(
        &mut self,
        place: &str,
        slot: usize,
        from: population::PersonCell,
        to: population::PersonCell,
    ) -> Result<(), DataError> {
        if from.sex != to.sex {
            return Err(missing_data("population.cell".into(), "ageing changes sex"));
        }
        let pop = self.pop_mut(place, slot)?;
        let mut cells = pop.cells.clone();
        if !cells.move_person(from, to) {
            return Err(missing_data(
                "population.cell".into(),
                "invalid named crossing",
            ));
        }
        let (workers, dependents) = match (
            from.stage == population::Stage::Adult,
            to.stage == population::Stage::Adult,
        ) {
            (false, true) => (pop.workers.checked_add(1), pop.dependents.checked_sub(1)),
            (true, false) => (pop.workers.checked_sub(1), pop.dependents.checked_add(1)),
            _ => (Some(pop.workers), Some(pop.dependents)),
        };
        let (Some(workers), Some(dependents)) = (workers, dependents) else {
            return Err(missing_data(
                "population.cell".into(),
                "invalid aggregate crossing",
            ));
        };
        pop.cells = cells;
        pop.workers = workers;
        pop.dependents = dependents;
        Ok(())
    }

    /// Remove the head of a dying character from its pop and count the death as pending (CK-364). A character under majority is a
    /// dependent if the pop has one, else a worker; an adult is a worker if the pop has one, else a dependent. A removed worker is
    /// an unemployed one if the pop has any; otherwise an employed one is removed and one position is released at once, in the
    /// building that employs the most of that pop's workers (ties by building order), so no job
    /// is left for a head that has died. Nothing changes on an error.
    ///
    /// # Errors
    /// A missing place or pop slot, or a pop with no head to remove.
    pub fn remove_character_head(
        &mut self,
        place: &str,
        slot: usize,
        minor: bool,
    ) -> Result<HeadUndo, DataError> {
        self.require_provisional_opening()?;
        self.take_character_head(place, slot, minor, true, None, None)
    }

    /// Remove a provisional opening character and preserve the sex of any released job.
    ///
    /// # Errors
    /// Refuses invalid populations, employment or arithmetic.
    pub fn remove_character_head_provisional(
        &mut self,
        place: &str,
        slot: usize,
        minor: bool,
        person: population::PersonCell,
        rules: &Rules,
    ) -> Result<HeadUndo, DataError> {
        self.require_provisional_opening()?;
        self.take_character_head(place, slot, minor, true, Some((rules, person)), None)
    }

    /// Remove and count a named death without touching anonymous death credit or employment.
    ///
    /// # Errors
    /// Refuses invalid cells, missing populations or counter overflow.
    pub fn remove_character_head_named(
        &mut self,
        place: &str,
        slot: usize,
        person: population::PersonCell,
        cause: &str,
    ) -> Result<HeadUndo, DataError> {
        let state = self
            .places
            .iter()
            .find(|p| p.id == place)
            .ok_or_else(|| missing_data("population".into(), "place missing"))?;
        let pop = state
            .pops
            .get(slot)
            .ok_or_else(|| missing_data("population".into(), "pop missing"))?;
        let mut next_demography = pop.demography.clone();
        if !next_demography.death(cause, person.sex) {
            return Err(missing_data("counters".into(), "death count overflow"));
        }
        if cause == "childbirth" {
            next_demography.current.mothers_lost = next_demography
                .current
                .mothers_lost
                .checked_add(1)
                .ok_or_else(|| missing_data("counters".into(), "mother count overflow"))?;
        }
        let next_pop = pop
            .counters
            .current
            .deaths
            .checked_add(1)
            .ok_or_else(|| missing_data("counters".into(), "death count overflow"))?;
        let next_place = state
            .counters
            .current
            .deaths
            .checked_add(1)
            .ok_or_else(|| missing_data("counters".into(), "death count overflow"))?;
        let next_homicides = if cause == "homicide" {
            Some(
                state
                    .security
                    .violence
                    .current
                    .checked_add(1)
                    .ok_or_else(|| missing_data("counters".into(), "homicide count overflow"))?,
            )
        } else {
            None
        };
        let mut undo = self.take_character_head(
            place,
            slot,
            person.stage != population::Stage::Adult,
            true,
            None,
            Some(person),
        )?;
        let state = self
            .places
            .iter_mut()
            .find(|p| p.id == place)
            .ok_or_else(|| missing_data("population".into(), "place missing"))?;
        let pop = &mut state.pops[slot];
        pop.demography = next_demography;
        pop.counters.current.deaths = next_pop;
        state.counters.current.deaths = next_place;
        if let Some(homicides) = next_homicides {
            state.security.violence.current = homicides;
        }
        if let Some(staged) = &mut undo.staged {
            staged.named_death = Some((cause.to_owned(), person.sex));
        }
        Ok(undo)
    }

    /// [`remove_character_head_named`](Self::remove_character_head_named), with the pop's unstarted trade jobs ended into its estate
    /// when its last person dies.
    ///
    /// # Errors
    /// Refuses what the removal without rules refuses, and malformed trade jobs or stores. Nothing changes on an error.
    pub fn remove_character_head_named_with_rules(
        &mut self,
        place: &str,
        slot: usize,
        person: population::PersonCell,
        cause: &str,
        rules: &Rules,
    ) -> Result<HeadUndo, DataError> {
        let before = self.end_jobs_of_last_person(rules, place, slot)?;
        match self.remove_character_head_named(place, slot, person, cause) {
            Ok(mut undo) => {
                if let Some(staged) = &mut undo.staged {
                    staged.before_assets = before;
                }
                Ok(undo)
            }
            Err(error) => {
                if let Some(before) = &before {
                    self.restore_assets(before);
                }
                Err(error)
            }
        }
    }

    /// End the unstarted trade jobs of a pop with one person left. Returns the place and the supper ledger as they were, or none if
    /// nothing changed.
    pub(super) fn end_jobs_of_last_person(
        &mut self,
        rules: &Rules,
        place: &str,
        slot: usize,
    ) -> Result<Option<AssetUndo>, DataError> {
        let Some(state) = self.places.iter_mut().find(|state| state.id == place) else {
            return Ok(None);
        };
        let last_person = state
            .pops
            .get(slot)
            .is_some_and(|pop| pop.workers.checked_add(pop.dependents) == Some(1));
        let mut jobs = state.trade.jobs.iter();
        if !last_person || !jobs.any(|job| job.pop as usize == slot && job.hands.is_none()) {
            return Ok(None);
        }
        let mut next = state.clone();
        let Some(joined) = crate::trade_data::end_unstarted_jobs(rules, &mut next, slot)? else {
            return Ok(None);
        };
        let mut supper = self.supper.clone();
        supper.interval_flow(place, "given-up job goods returned", &joined, true)?;
        Ok(Some(Box::new((
            vec![std::mem::replace(state, next)],
            std::mem::replace(&mut self.supper, supper),
        ))))
    }

    fn restore_assets(&mut self, before: &AssetUndo) {
        for place in &before.0 {
            if let Some(state) = self.places.iter_mut().find(|state| state.id == place.id) {
                state.clone_from(place);
            }
        }
        self.supper.clone_from(&before.1);
    }

    /// Take the head of a character from a pop by the cohort rule of [`remove_character_head`](Self::remove_character_head),
    /// counting it as a pending death only when `death` is set (a move between pops is not a death).
    #[expect(
        clippy::too_many_lines,
        reason = "The staged head removal keeps its reversible employment and inheritance updates together."
    )]
    fn take_character_head(
        &mut self,
        place: &str,
        slot: usize,
        minor: bool,
        death: bool,
        provisional: Option<(&Rules, population::PersonCell)>,
        named: Option<population::PersonCell>,
    ) -> Result<HeadUndo, DataError> {
        let place_state = self
            .places
            .iter_mut()
            .find(|candidate| candidate.id == place)
            .ok_or_else(|| missing_data(format!("places.{place}"), "no such place"))?;
        let pop = place_state
            .pops
            .get(slot)
            .ok_or_else(|| missing_data(format!("places.{place}.pops"), "no such pop slot"))?;
        let worker = if let Some(person) = named {
            person.stage == population::Stage::Adult
        } else if minor {
            pop.dependents == 0
        } else {
            pop.workers > 0
        };
        let removable = if worker { pop.workers } else { pop.dependents };
        if removable == 0 {
            return Err(missing_data(
                format!("places.{place}.pops"),
                "the pop has no head to remove",
            ));
        }
        let estate = if death && pop.workers.checked_add(pop.dependents) == Some(1) {
            let mut book = self.contracts.clone();
            book.capture_estate(place_state, slot)
                .map_err(|problem| missing_data("contracts.estate".into(), problem))?;
            Some((pop.id, book))
        } else {
            None
        };
        let staged_maintenance = if let Some((id, book)) = &estate {
            let mut staged = place_state.clone();
            building_condition::apply_estate_capture(&mut staged, book, *id)
                .map_err(|problem| missing_data("contracts.estate".into(), problem))?;
            Some(staged)
        } else {
            None
        };
        let mut cells = pop.cells.clone();
        if named.is_some_and(|person| !cells.remove_person(person)) {
            return Err(missing_data(
                "population.cell".into(),
                "named person is missing",
            ));
        }
        let pending = if death && named.is_none() {
            pop.pending_deaths.checked_add(1).ok_or_else(|| {
                missing_data("demography.deaths".to_owned(), "death count overflow")
            })?
        } else {
            pop.pending_deaths
        };
        // A head leaves the building where the pop holds the most jobs, then its largest job.
        let mut release = None;
        if worker && named.is_none() {
            let employed = place_state
                .buildings
                .iter()
                .map(|building| {
                    building
                        .employment
                        .get(slot)
                        .map_or(0, |entry| entry.workers)
                })
                .sum::<u64>();
            if employed >= pop.workers {
                if let Some((rules, person)) = provisional {
                    release = select_provisional_release(rules, place_state, slot, person.sex)?
                        .map(|(building, id, sex)| (building, id, Some(sex)));
                    if release.is_none() {
                        return Err(missing_data(
                            "employment".into(),
                            "no sex-specific job to release",
                        ));
                    }
                } else {
                    let selected = place_state
                        .buildings
                        .iter()
                        .enumerate()
                        .filter_map(|(index, building)| {
                            building
                                .employment
                                .get(slot)
                                .filter(|entry| entry.workers > 0)
                                .map(|entry| (index, entry))
                        })
                        .max_by(|(a, left), (b, right)| {
                            left.workers.cmp(&right.workers).then_with(|| b.cmp(a))
                        });
                    if let Some((index, entry)) = selected
                        && let Some((id, _)) =
                            entry.jobs.iter().filter(|(_, count)| **count > 0).max_by(
                                |(a, left), (b, right)| left.cmp(right).then_with(|| b.cmp(a)),
                            )
                    {
                        release = Some((index, id.clone(), None));
                    }
                }
            }
        }
        if let Some((building, id, sex)) = &release {
            let job = place_state.buildings[*building]
                .employment
                .get_mut(slot)
                .ok_or_else(|| {
                    missing_data(
                        "employment".to_owned(),
                        "employment dimensions do not match",
                    )
                })?;
            if let Some(sex) = sex {
                if !job.remove_sex_job(id, *sex, 1) {
                    return Err(missing_data(
                        "employment.jobs".into(),
                        "sex-specific release failed",
                    ));
                }
            } else {
                let held = job
                    .jobs
                    .get_mut(id)
                    .ok_or_else(|| missing_data("employment.jobs".to_owned(), "job is missing"))?;
                *held -= 1;
                if *held == 0 {
                    job.jobs.remove(id);
                }
                job.workers -= 1;
            }
            place_state.pops[slot].employment[*building] = job.clone();
        }
        let pop = &mut place_state.pops[slot];
        if named.is_some() {
            pop.cells = cells;
        }
        if worker {
            pop.workers -= 1;
        } else {
            pop.dependents -= 1;
        }
        pop.pending_deaths = pending;
        let empty = pop.workers == 0 && pop.dependents == 0;
        let buildings = empty.then(|| place_state.buildings.clone());
        let mut lapsed_work = place_deaths::LapsedWork::default();
        let forgotten_owner = crate::ForgottenOwner::clear(place_state, slot);
        if empty && death {
            lapsed_work = place_deaths::LapsedWork::clear(place_state, slot);
        }
        if let Some(staged) = staged_maintenance {
            for (building, staged_building) in
                place_state.buildings.iter_mut().zip(staged.buildings)
            {
                building.condition.repair_reserve = staged_building.condition.repair_reserve;
            }
        }
        // After the reserves, which an abandoned building gives up. A move settles the owners once the head has arrived.
        let settled = if empty && death {
            resolve_place_ownership(place_state)
        } else {
            Ok(())
        };
        let estate_id = estate.as_ref().map(|(id, _)| *id);
        if let Some((_, book)) = estate {
            self.contracts = book;
        }
        let undo = HeadUndo {
            staged: Some(StagedHead {
                place: place.to_owned(),
                slot,
                worker,
                person: named,
                release,
                forgotten_owner,
                lapsed_work,
                estate: estate_id,
                buildings,
                counted: death && named.is_none(),
                named_death: None,
                before_assets: None,
            }),
        };
        if let Err(error) = settled {
            self.restore_character_head(&undo);
            return Err(error);
        }
        Ok(undo)
    }

    /// Put back what [`remove_character_head`](Self::remove_character_head) took: the head, the released position and the pending
    /// death. It undoes only the most recent removal that has not been undone, and does nothing for an empty [`HeadUndo`].
    ///
    /// # Panics
    /// Panics if the previously released sex-specific job cannot be restored.
    pub fn restore_character_head(&mut self, undo: &HeadUndo) {
        let Some(staged) = &undo.staged else {
            return;
        };
        let Some(place) = self
            .places
            .iter_mut()
            .find(|place| place.id == staged.place)
        else {
            return;
        };
        if let Some(buildings) = &staged.buildings {
            place.buildings.clone_from(buildings);
        }
        if let Some((building, id, sex)) = &staged.release
            && let Some(job) = place.buildings[*building].employment.get_mut(staged.slot)
        {
            if let Some(sex) = sex {
                assert!(
                    job.add_sex_job(id, *sex, 1),
                    "undo restores previously held employment"
                );
            } else {
                job.workers += 1;
                *job.jobs.entry(id.clone()).or_default() += 1;
            }
            place.pops[staged.slot].employment[*building] = job.clone();
        }
        staged.forgotten_owner.restore(place, staged.slot);
        staged.lapsed_work.restore(place, staged.slot);
        let Some(pop) = place.pops.get_mut(staged.slot) else {
            return;
        };
        if let Some((cause, sex)) = &staged.named_death {
            assert!(
                pop.demography.undo_death(cause, *sex),
                "undo restores the named death counter"
            );
            if cause == "childbirth" {
                pop.demography.current.mothers_lost -= 1;
            }
            if cause == "homicide" {
                assert!(
                    place.security.violence.undo_homicide(),
                    "undo restores the place homicide record"
                );
            }
            pop.counters.current.deaths -= 1;
            place.counters.current.deaths -= 1;
        }
        if let Some(person) = staged.person {
            assert!(
                pop.cells.add_person(person),
                "undo restores a previously removed person"
            );
        }
        if staged.worker {
            pop.workers += 1;
        } else {
            pop.dependents += 1;
        }
        if staged.counted {
            pop.pending_deaths = pop.pending_deaths.saturating_sub(1);
        }
        if let Some(id) = staged.estate {
            self.contracts.cancel_estate(id);
        }
        if let Some(before) = &staged.before_assets {
            self.restore_assets(before);
        }
    }

    /// Move the head of a married character from one pop to another (CK-366, marriage): the head leaves the source by the cohort rule
    /// of [`remove_character_head`](Self::remove_character_head) (a minor is a dependent if the pop has one, else a worker; an adult
    /// a worker if the pop has one, else a dependent; an employed worker's position is released at once) but is **not** counted as a
    /// death, and arrives in the destination in the same cohort (a worker arrives unemployed). The destination's genetic state
    /// blends with one head of the source's (the people-weighted rule of [`PopGenetics::blend`]); wage claims follow the head
    /// within the debtor's place and are written off across places. With rules, a pop's last person takes a load of its goods along,
    /// and anybody else their part of its unfinished load of night soil (`lib/last_person_assets.rs`). Nothing changes on an error.
    ///
    /// # Errors
    /// A missing place or pop slot, the same pop on both sides, a source with no head to take, a head count that overflows or a
    /// genetic blend that does not fit.
    pub fn move_character_head(
        &mut self,
        from: (&str, usize),
        to: (&str, usize),
        minor: bool,
    ) -> Result<MoveUndo, DataError> {
        self.require_provisional_opening()?;
        self.move_character_head_inner(from, to, minor, None, None, None)
    }

    /// Move a character's head with the pop's body and stores settled by the rules (CK-538 rule 11).
    ///
    /// # Errors
    /// Refuses invalid cells, populations, a body blend that does not fit, or arithmetic.
    pub fn move_character_head_with_rules(
        &mut self,
        from: (&str, usize),
        to: (&str, usize),
        minor: bool,
        rules: &Rules,
        assets: &dyn MovedAssets,
    ) -> Result<MoveUndo, DataError> {
        self.require_provisional_opening()?;
        self.move_character_head_inner(from, to, minor, None, None, Some((rules, assets)))
    }

    /// Move a provisional opening character while preserving the sex of any released job.
    ///
    /// # Errors
    /// Refuses invalid populations, employment or arithmetic.
    pub fn move_character_head_provisional(
        &mut self,
        from: (&str, usize),
        to: (&str, usize),
        minor: bool,
        person: population::PersonCell,
        rules: &Rules,
        assets: &dyn MovedAssets,
    ) -> Result<MoveUndo, DataError> {
        self.require_provisional_opening()?;
        self.move_character_head_inner(from, to, minor, Some(((rules, assets), person)), None, None)
    }

    /// Move a named character in its exact cell, outside anonymous employment.
    ///
    /// # Errors
    /// Refuses invalid cells, populations or arithmetic.
    pub fn move_character_head_named(
        &mut self,
        from: (&str, usize),
        to: (&str, usize),
        person: population::PersonCell,
    ) -> Result<MoveUndo, DataError> {
        self.move_character_head_inner(
            from,
            to,
            person.stage != population::Stage::Adult,
            None,
            Some(person),
            None,
        )
    }

    /// Move a named character and initialize security when refilling a zero-person destination pop.
    ///
    /// # Errors
    /// Refuses invalid cells, populations, security rules or arithmetic.
    pub fn move_character_head_named_with_rules(
        &mut self,
        from: (&str, usize),
        to: (&str, usize),
        person: population::PersonCell,
        rules: &Rules,
        assets: &dyn MovedAssets,
    ) -> Result<MoveUndo, DataError> {
        self.move_character_head_inner(
            from,
            to,
            person.stage != population::Stage::Adult,
            None,
            Some(person),
            Some((rules, assets)),
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The move and its undo cover the head, claims, genetics, security and contracts together."
    )]
    fn move_character_head_inner(
        &mut self,
        from: (&str, usize),
        to: (&str, usize),
        minor: bool,
        provisional: Option<(Settling<'_>, population::PersonCell)>,
        named: Option<population::PersonCell>,
        security_rules: Option<Settling<'_>>,
    ) -> Result<MoveUndo, DataError> {
        let settling = security_rules.or(provisional.map(|(settling, _)| settling));
        let security_rules = security_rules.map(|(rules, _)| rules);
        let provisional = provisional.map(|((rules, _), person)| (rules, person));
        let find = |places: &[PlaceState], (place, slot): (&str, usize)| {
            places
                .iter()
                .find(|candidate| candidate.id == place)
                .and_then(|candidate| candidate.pops.get(slot))
                .cloned()
                .ok_or_else(|| missing_data(format!("places.{place}.pops"), "no such pop slot"))
        };
        if from == to {
            return Err(missing_data(
                "marriage.move".to_owned(),
                "the head would move within one pop",
            ));
        }
        let source = find(&self.places, from)?;
        let destination = find(&self.places, to)?;
        let overflow = || missing_data("marriage.move".to_owned(), "head count overflow");
        let source_size = source
            .workers
            .checked_add(source.dependents)
            .ok_or_else(overflow)?;
        let source_place = self
            .places
            .iter()
            .find(|place| place.id == from.0)
            .ok_or_else(|| missing_data("marriage.move".into(), "source place is missing"))?;
        let worked_days =
            (source_size == 1).then(|| source_place.trade.worked_days_millionths.clone());
        let claims = source_place
            .buildings
            .iter()
            .map(|building| {
                [
                    building.wage_arrears.clone(),
                    building.wage_current.clone(),
                    building.workers_part.drawn.clone(),
                ]
            })
            .collect();
        let size = destination
            .workers
            .checked_add(destination.dependents)
            .ok_or_else(overflow)?;
        if self.contracts.estates.contains_key(&destination.id) {
            return Err(missing_data(
                "contracts.move".into(),
                "destination estate is unsettled",
            ));
        }
        let contract_move = if (source_size == 1 || size == 0) && !self.contracts.credit.is_empty()
        {
            let mut after = self.contracts.clone();
            if size == 0 {
                after
                    .form_arrival(source.id, destination.id)
                    .ok_or_else(|| missing_data("contracts.move".into(), "invalid new pop"))?;
            }
            if source_size == 1 {
                if from.0 != to.0 {
                    let locations: BTreeMap<_, _> = self
                        .places
                        .iter()
                        .flat_map(|place| place.pops.iter().map(|pop| (pop.id, place.id.clone())))
                        .collect();
                    after
                        .note_movement(source.id, destination.id, to.0, &locations)
                        .ok_or_else(|| {
                            missing_data("contracts.move".into(), "counterparty place is missing")
                        })?;
                }
                after
                    .merge_full(source.id, destination.id, 1, size)
                    .ok_or_else(|| missing_data("contracts.move".into(), "invalid pop merge"))?;
            }
            Some(after)
        } else {
            None
        };
        // The arrival must leave the destination's *total* representable, whichever cohort it joins.
        size.checked_add(1).ok_or_else(overflow)?;
        let sick_share = u32::try_from(
            (u128::from(destination.consumption.sick_share_millionths) * u128::from(size)
                + u128::from(source.consumption.sick_share_millionths))
                / (u128::from(size) + 1),
        )
        .map_err(|_| missing_data("marriage.sick_share".into(), "average exceeds u32"))?;
        let mut genetics = destination.genetics.clone();
        genetics
            .blend(size, &source.genetics, 1)
            .map_err(|error| missing_data("marriage.genetics".to_owned(), &error.to_string()))?;
        // The head joins the pop's body and stores as any arrival does, among the people at home (CK-538 rule 11).
        let rules = security_rules.or(provisional.map(|(rules, _)| rules));
        let settled = if let Some(rules) = rules {
            let place = self
                .places
                .iter()
                .find(|place| place.id == to.0)
                .ok_or_else(|| missing_data("marriage.move".into(), "destination place missing"))?;
            let away = population_transfer::away_counts(place, to.1)
                .ok_or_else(|| missing_data("marriage.body".into(), "away count overflow"))?;
            // While the opening is unsplit the pops' cells are not built: the aggregate counts are the people at home.
            let aggregate = self.provisional_opening;
            let cell = named
                .or(provisional.map(|(_, person)| person))
                .map_or(if minor { 2 } else { 4 }, |person| {
                    deaths::DeathPlans::index(person.sex, person.stage)
                });
            Some(
                population_transfer::settle_head(
                    rules,
                    &source,
                    &destination,
                    &genetics,
                    away,
                    cell,
                    aggregate,
                )
                .ok_or_else(|| missing_data("marriage.body".into(), "body blend does not fit"))?,
            )
        } else {
            None
        };
        let mut destination_cells = destination.cells.clone();
        if named.is_some_and(|person| !destination_cells.add_person(person)) {
            return Err(missing_data(
                "population.cell".into(),
                "destination cell overflow or invalid mark",
            ));
        }
        let (snapshot, before_assets) = match rules.filter(|_| source_size == 1) {
            Some(rules) => self.prepare_last_person(rules, from, to)?.unzip(),
            None if rules.is_some() => (None, self.prepare_unfinished_load(from, to)?),
            None => (None, None),
        };
        let taken = self.take_character_head(from.0, from.1, minor, false, provisional, named);
        if let (Err(_), Some(before)) = (&taken, &before_assets) {
            self.restore_assets(before);
        }
        let mut head = taken?;
        let shares_load = source_size > 1 && before_assets.is_some();
        if let Some(staged) = &mut head.staged {
            staged.before_assets = before_assets;
        }
        let worker = head.staged.as_ref().is_some_and(|staged| staged.worker);
        let previous_contracts = contract_move.as_ref().map(|_| self.contracts.clone());
        let previous_security = if size == 0 && security_rules.is_some() {
            let current = self.pop_mut(to.0, to.1)?;
            Some((
                current.consumption.security_pm,
                current.consumption.security.clone(),
            ))
        } else {
            None
        };
        let arrived = self.pop_mut(to.0, to.1)?;
        if named.is_some() {
            arrived.cells = destination_cells;
        }
        let previous_body = settled.map(|(body, stores)| {
            (
                std::mem::replace(&mut arrived.cell_weights, body),
                std::mem::replace(&mut arrived.consumption.nutrients, stores),
            )
        });
        let undo = MoveUndo {
            staged: Some(StagedMove {
                head,
                destination: (to.0.to_owned(), to.1),
                worker,
                genetics: std::mem::replace(&mut arrived.genetics, genetics),
                sick_share_millionths: std::mem::replace(
                    &mut arrived.consumption.sick_share_millionths,
                    sick_share,
                ),
                claims,
                worked_days,
                contracts: previous_contracts,
                security: previous_security,
                body: previous_body,
            }),
        };
        if worker {
            arrived.workers += 1;
        } else {
            arrived.dependents += 1;
        }
        if size == 0
            && let Some(rules) = security_rules
        {
            let destination_place = self
                .places
                .iter_mut()
                .find(|place| place.id == to.0)
                .ok_or_else(|| missing_data("marriage.move".into(), "destination place missing"))?;
            if let Err(error) = security::sample_new_pop(rules, destination_place, to.1) {
                self.restore_character_move(&undo);
                return Err(error);
            }
        }
        let source_place = self
            .places
            .iter_mut()
            .find(|place| place.id == from.0)
            .ok_or_else(|| missing_data("marriage.move".into(), "source place is missing"))?;
        let destination = (from.0 == to.0).then_some(to.1);
        let work = if source_size == 1 {
            transfer_last_work(source_place, from.1, destination)
        } else {
            Ok(())
        };
        let moved = work
            .and_then(|()| transfer_wage_claims(source_place, from.1, destination, 1, source_size));
        if let Err(error) = moved {
            self.restore_character_move(&undo);
            return Err(error);
        }
        // Only now: the head may have joined an owner, and its claims may have followed it to a building it inherits.
        if source_size == 1
            && let Err(error) = resolve_place_ownership(source_place)
        {
            self.restore_character_move(&undo);
            return Err(error);
        }
        if let (Some((rules, assets)), Some(snapshot)) = (settling, snapshot)
            && let Err(error) = assets.carry_last_person_assets(self, rules, from, to, snapshot)
        {
            self.restore_character_move(&undo);
            return Err(error);
        }
        if let Some((rules, assets)) = settling.filter(|_| shares_load)
            && let Err(error) = assets.carry_unfinished_load(self, rules, from, to, source_size - 1)
        {
            self.restore_character_move(&undo);
            return Err(error);
        }
        if let Some(book) = contract_move {
            self.contracts = book;
        }
        Ok(undo)
    }

    /// Put back what [`move_character_head`](Self::move_character_head) did: the destination's head and genetic state and the
    /// source's head and released position. It undoes only the most recent move that has not been undone, and does nothing for an
    /// empty [`MoveUndo`].
    ///
    /// # Panics
    /// Panics if the previously released sex-specific job cannot be restored.
    pub fn restore_character_move(&mut self, undo: &MoveUndo) {
        let Some(staged) = &undo.staged else {
            return;
        };
        if let Some(book) = &staged.contracts {
            self.contracts.clone_from(book);
        }
        let (place, slot) = (&staged.destination.0, staged.destination.1);
        if let Some(pop) = self
            .places
            .iter_mut()
            .find(|candidate| candidate.id == *place)
            .and_then(|candidate| candidate.pops.get_mut(slot))
        {
            if let Some(person) = staged.head.staged.as_ref().and_then(|head| head.person) {
                assert!(
                    pop.cells.remove_person(person),
                    "undo removes the person just added"
                );
            }
            pop.genetics = staged.genetics.clone();
            if let Some((body, stores)) = &staged.body {
                pop.cell_weights.clone_from(body);
                pop.consumption.nutrients = *stores;
            }
            pop.consumption.sick_share_millionths = staged.sick_share_millionths;
            if let Some((security_pm, snapshot)) = &staged.security {
                pop.consumption.security_pm = *security_pm;
                pop.consumption.security.clone_from(snapshot);
            }
            if staged.worker {
                pop.workers = pop.workers.saturating_sub(1);
            } else {
                pop.dependents = pop.dependents.saturating_sub(1);
            }
        }
        if let Some(place) = self.places.iter_mut().find(|place| {
            place.id
                == staged
                    .head
                    .staged
                    .as_ref()
                    .map_or("", |head| head.place.as_str())
        }) {
            for (building, [arrears, current, drawn]) in
                place.buildings.iter_mut().zip(&staged.claims)
            {
                building.wage_arrears.clone_from(arrears);
                building.wage_current.clone_from(current);
                building.workers_part.drawn.clone_from(drawn);
            }
            if let Some(worked) = &staged.worked_days {
                place.trade.worked_days_millionths.clone_from(worked);
            }
        }
        self.restore_character_head(&staged.head);
    }
}

/// Which of a pop's people leave a job first, in a start that is not settled.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn select_provisional_release(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    preferred: population::Sex,
) -> Result<Option<(usize, String, population::Sex)>, DataError> {
    let other = if preferred == population::Sex::Woman {
        population::Sex::Man
    } else {
        population::Sex::Woman
    };
    for sex in [preferred, other] {
        let mut choices = Vec::new();
        for (index, building) in place.buildings.iter().enumerate() {
            let entry = building
                .employment
                .get(pop_index)
                .ok_or_else(|| missing_data("employment".into(), "pop dimension missing"))?;
            let definition = rules
                .buildings
                .iter()
                .find(|d| d.id == building.kind)
                .ok_or_else(|| missing_data("employment".into(), "building missing"))?;
            for (order, pool) in building_job_pools(definition, building)?
                .into_iter()
                .enumerate()
            {
                let count = entry.sex_jobs.get(&pool.job.id).map_or(0, |s| match sex {
                    population::Sex::Woman => s.women,
                    population::Sex::Man => s.men,
                });
                let held =
                    crate::trade_data::held_job_counts(place, index, pop_index, &pool.job.id)?;
                let reserved = match sex {
                    population::Sex::Woman => held.women,
                    population::Sex::Man => held.men,
                };
                if count.checked_sub(reserved).ok_or_else(|| {
                    missing_data("employment".into(), "held workers exceed job sex count")
                })? > 0
                {
                    choices.push((
                        building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
                        index,
                        order,
                        pool.job.id,
                    ));
                }
            }
        }
        if let Some((_, building, _, job)) = choices.into_iter().min() {
            return Ok(Some((building, job, sex)));
        }
    }
    Ok(None)
}
