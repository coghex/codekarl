//! Held workers, released jobs and placement across sex-specific pools.

use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

use crate::{
    BuildingState, BuildingType, DataError, PlaceState, PopState, Rules, building_job_pools, give,
    job_ranking::{
        had_as_later_kind, ranked_jobs, ranking_owners, resolve_alone, resolve_alone_in_place,
    },
    lost_jobs::occupied,
    missing_data,
    staffed_production::definition,
    vacated_jobs::{Emptied, Kept, could_fill},
};

#[derive(Clone, Copy)]
enum HeldPosition {
    Build(usize, usize),
    Expedition(usize, usize, usize),
}

#[derive(Clone)]
struct HeldPlace {
    started: u64,
    pop: usize,
    position: HeldPosition,
    row: crate::away::AwayRow,
}

fn held_places(
    trade: &crate::trade_data::PlaceTrade,
    building: usize,
    job: &str,
) -> Vec<HeldPlace> {
    let mut rows = Vec::new();
    for (index, task) in trade.jobs.iter().enumerate() {
        if let Some(hands) = &task.hands {
            for (row_index, row) in hands.rows.iter().enumerate() {
                if row.building.is_some_and(|value| value as usize == building)
                    && row.job.as_deref() == Some(job)
                {
                    rows.push(HeldPlace {
                        started: hands.started,
                        pop: hands.pop as usize,
                        position: HeldPosition::Build(index, row_index),
                        row: row.clone(),
                    });
                }
            }
        }
    }
    for (trip_index, trip) in trade.expeditions.iter().enumerate() {
        for (group_index, group) in trip.groups.iter().enumerate() {
            for (row_index, row) in group.rows.iter().enumerate() {
                if row.building.is_some_and(|value| value as usize == building)
                    && row.job.as_deref() == Some(job)
                {
                    rows.push(HeldPlace {
                        started: trip.left,
                        pop: group.pop as usize,
                        position: HeldPosition::Expedition(trip_index, group_index, row_index),
                        row: row.clone(),
                    });
                }
            }
        }
    }
    rows.sort_by_key(|row| (row.started, row.pop));
    rows
}

/// Who stays where they are when a job is filled after a trim: those away, and those who were just offered their place.
fn kept_after_offers(
    trade: &crate::trade_data::PlaceTrade,
    building: &BuildingState,
    index: usize,
    before_offers: &[crate::Employment],
) -> Option<Kept> {
    let mut kept: Kept = vec![BTreeMap::new(); building.employment.len()];
    for (pop, (entry, before)) in building.employment.iter().zip(before_offers).enumerate() {
        for (job, now) in &entry.sex_jobs {
            let before = before.sex_jobs.get(job).cloned().unwrap_or_default();
            let taken = crate::SexCounts {
                women: now.women.saturating_sub(before.women),
                men: now.men.saturating_sub(before.men),
            };
            kept[pop].insert(job.clone(), taken);
        }
    }
    for job in occupied(building) {
        for held in held_places(trade, index, job) {
            let away = held.row.count.checked_sub(held.row.flagged)?;
            let counts = kept.get_mut(held.pop)?.entry(job.clone()).or_default();
            let count = match held.row.sex {
                crate::population::Sex::Man => &mut counts.men,
                crate::population::Sex::Woman => &mut counts.women,
            };
            *count = count.checked_add(away)?;
        }
    }
    Some(kept)
}

/// Apply the sex and held-place rule to a changed building, then try the released home workers in transfer order. Returns the open
/// jobs that lost everybody by it, for [`crate::vacated_jobs::fill_emptied`] once the building is complete.
///
/// # Errors
/// Returns an error if workers, jobs or pay do not fit the building.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The shared switch and pause settlement uses the complete dated building context."
)]
pub fn settle_sex_jobs(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    trade: &mut crate::trade_data::PlaceTrade,
    definition: &BuildingType,
    building_index: usize,
    place_id: &str,
    when: ck_sim::GameTime,
    seed: u64,
    month: u8,
    quality: &crate::FarmlandQuality,
    forecast: Option<&[ExactRatio]>,
    waters: &crate::PlaceWaters,
) -> Result<Option<Emptied>, DataError> {
    use crate::population::Sex;
    let failure = || {
        missing_data(
            "employment.settlement".into(),
            "invalid sex roster, held place or arithmetic",
        )
    };
    let owners = crate::building_owners(pops, buildings, building_index)?;
    let building = &mut buildings[building_index];
    if building.employment.len() != pops.len()
        || building
            .employment
            .iter()
            .any(|entry| !entry.sex_totals_valid())
    {
        return Err(failure());
    }
    let pools = building_job_pools(definition, building)?;
    let ids = occupied(building)
        .into_iter()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let mut released = Vec::new();
    for id in ids.iter().cloned() {
        let pool = pools.iter().find(|pool| pool.job.id == id);
        let places = pool.map_or(0, |pool| pool.places);
        let maximum = |sex| {
            pool.and_then(|pool| pool.job.sex_max.as_ref())
                .map_or(1000, |max| match sex {
                    Sex::Man => max.men,
                    Sex::Woman => max.women,
                })
        };
        let limits = crate::SexCounts {
            men: crate::population::sex_capacity(places, maximum(Sex::Man)).ok_or_else(failure)?,
            women: crate::population::sex_capacity(places, maximum(Sex::Woman))
                .ok_or_else(failure)?,
        };
        let rows = held_places(trade, building_index, &id);
        let mut home = vec![crate::SexCounts::default(); pops.len()];
        for (index, entry) in building.employment.iter().enumerate() {
            home[index] = entry.sex_jobs.get(&id).cloned().unwrap_or_default();
        }
        for held in &rows {
            let target = home.get_mut(held.pop).ok_or_else(failure)?;
            let count = held
                .row
                .count
                .checked_sub(held.row.flagged)
                .ok_or_else(failure)?;
            let value = match held.row.sex {
                Sex::Man => &mut target.men,
                Sex::Woman => &mut target.women,
            };
            *value = value.checked_sub(count).ok_or_else(failure)?;
        }
        let total = home
            .iter()
            .try_fold(crate::SexCounts::default(), |mut all, count| {
                all.men = all.men.checked_add(count.men)?;
                all.women = all.women.checked_add(count.women)?;
                Some(all)
            })
            .ok_or_else(failure)?;
        let away = rows.iter().map(|row| row.row.clone()).collect::<Vec<_>>();
        let target = pool
            .and_then(|pool| pool.job.sex_target.as_ref())
            .map(|target| target.women);
        let mut stream = ck_sim::Stream::new(
            seed,
            format!("switch.settlement:{place_id}:{building_index}:{id}"),
            when,
        );
        let settlement = crate::away::settle(&total, &away, places, &limits, target, || {
            stream.draw() & 1 != 0
        })
        .ok_or_else(failure)?;
        for (held, count) in rows.iter().zip(settlement.flags) {
            if count == 0 {
                continue;
            }
            let row = match held.position {
                HeldPosition::Build(task, row) => {
                    &mut trade.jobs[task].hands.as_mut().ok_or_else(failure)?.rows[row]
                }
                HeldPosition::Expedition(trip, group, row) => {
                    &mut trade.expeditions[trip].groups[group].rows[row]
                }
            };
            row.flagged = row.flagged.checked_add(count).ok_or_else(failure)?;
            if !building.employment[held.pop].remove_sex_job(&id, held.row.sex, count) {
                return Err(failure());
            }
        }
        let men = home.iter().map(|count| count.men).collect::<Vec<_>>();
        let women = home.iter().map(|count| count.women).collect::<Vec<_>>();
        let mut awards = [
            give(settlement.home_released.men, &men)?,
            give(settlement.home_released.women, &women)?,
        ];
        for sex in settlement.home_order {
            let side = usize::from(sex == Sex::Woman);
            let pop = awards[side]
                .iter()
                .position(|count| *count > 0)
                .ok_or_else(failure)?;
            awards[side][pop] -= 1;
            let Some(removed_labour) =
                building.employment[pop].remove_sex_job_returning_labour(&id, sex, 1)
            else {
                return Err(failure());
            };
            if removed_labour == 0 {
                released.push(Freed {
                    pop,
                    sex,
                    job: Some(id.clone()),
                });
            }
        }
    }
    let month_days = u64::from(
        ck_sim::days_in_month(when.date().map_err(|_| failure())?.year, month)
            .map_err(|_| failure())?,
    );
    // A job that stays open can still lose everybody, by a limit on a sex.
    let building = &buildings[building_index];
    let held = occupied(building);
    let mut emptied = ids;
    emptied.retain(|id| !held.contains(id));
    let freed = could_fill(building, definition, &emptied)?.then(|| building.employment.clone());
    offer_released(
        rules,
        prices,
        pops,
        buildings,
        building_index,
        definition,
        month,
        month_days,
        quality,
        released,
        &owners,
        forecast,
        waters,
    )?;
    let vacated = freed
        .map(|freed| {
            let building = &buildings[building_index];
            let kept = kept_after_offers(trade, building, building_index, &freed);
            kept.map(|kept| Emptied {
                jobs: emptied,
                kept,
            })
            .ok_or_else(failure)
        })
        .transpose()?;
    for (pop, entry) in pops.iter_mut().zip(&buildings[building_index].employment) {
        pop.employment[building_index] = entry.clone();
    }
    resolve_alone(pops, buildings, building_index)?;
    Ok(vacated)
}

/// One worker without a place who may take another in the same building, and the job they had there, where it is known.
#[derive(Clone)]
pub struct Freed {
    /// Their pop.
    pub(crate) pop: usize,
    /// Their sex.
    pub(crate) sex: crate::population::Sex,
    /// The job that they had.
    pub(crate) job: Option<String>,
}

impl Freed {
    /// A worker of this pop and sex who had this job, for the tests of the crates above.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn worker(pop: usize, sex: crate::population::Sex, job: Option<String>) -> Self {
        Self { pop, sex, job }
    }
}

/// Offer freed workers the building's open jobs, best first. `owners` holds the households that owned the building before the
/// workers were freed: theirs take a place whatever it pays (CK-700). Where the building has a job of several kinds, each job is
/// offered to all of them before the next one: to its first kind, and then to those of its later kinds who had such a job here
/// before. The others wait for the month's hiring (CK-818).
///
/// # Errors
/// Returns an error if workers, jobs or pay do not fit the building.
#[expect(
    clippy::too_many_arguments,
    reason = "Returns and switches share the dated building context."
)]
pub fn offer_released(
    rules: &Rules,
    prices: &[u64],
    pops: &[PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
    definition: &BuildingType,
    month: u8,
    month_days: u64,
    quality: &crate::FarmlandQuality,
    released: Vec<Freed>,
    owners: &[bool],
    forecast: Option<&[ExactRatio]>,
    waters: &crate::PlaceWaters,
) -> Result<(), DataError> {
    use crate::population::Sex;
    let failure = || {
        missing_data(
            "employment.settlement".into(),
            "invalid sex roster or arithmetic",
        )
    };
    let ranked_by = ranking_owners(pops, buildings, building_index)?;
    let building = &mut buildings[building_index];
    let pools = building_job_pools(definition, building)?;
    let mut order = ranked_jobs(
        rules, pops, prices, building, definition, &ranked_by, month, month_days, quality,
        forecast, waters,
    )?;
    // Work to order has no rank. Whoever finds no other job here may take an open place there (CK-877).
    for pool in &pools {
        if !order.contains(&pool.job.id) {
            order.push(pool.job.id.clone());
        }
    }
    let pool_of = |id: &String| {
        pools
            .iter()
            .find(|pool| pool.job.id == *id)
            .ok_or_else(failure)
    };
    let mut place_one =
        |pop: usize, sex: Sex, id: &String, pool: &crate::JobPool| -> Result<bool, DataError> {
            let minimum =
                crate::wages::pop_minimum_wage(rules, prices, &pops[pop], &pops[pop].kind)
                    .ok_or_else(failure)?;
            if !owners[pop] && building.wage_offers.get(id).copied().unwrap_or(0) < minimum {
                return Ok(false);
            }
            let mut total = 0_u64;
            let mut same = 0_u64;
            for entry in &building.employment {
                total = total
                    .checked_add(entry.jobs.get(id).copied().unwrap_or(0))
                    .ok_or_else(failure)?;
                let count = entry.sex_jobs.get(id).cloned().unwrap_or_default();
                same = same
                    .checked_add(match sex {
                        Sex::Man => count.men,
                        Sex::Woman => count.women,
                    })
                    .ok_or_else(failure)?;
            }
            let maximum = pool.job.sex_max.as_ref().map_or(1000, |max| match sex {
                Sex::Man => max.men,
                Sex::Woman => max.women,
            });
            let cap = crate::population::sex_capacity(pool.places, maximum).ok_or_else(failure)?;
            if total >= pool.places || same >= cap {
                return Ok(false);
            }
            if !building.employment[pop].add_sex_job(id, sex, 1) {
                return Err(failure());
            }
            Ok(true)
        };
    if !pools.iter().any(|pool| pool.job.is_mixed()) {
        for Freed { pop, sex, .. } in released {
            for id in &order {
                let pool = pool_of(id)?;
                if pool.job.pop_types.contains(&pops[pop].kind) && place_one(pop, sex, id, pool)? {
                    break;
                }
            }
        }
        return Ok(());
    }
    let mut waiting = released
        .into_iter()
        .map(|freed| {
            let job = freed.job.as_deref();
            let kind = &pops[freed.pop].kind;
            let had_it = job.is_some_and(|job| had_as_later_kind(definition, job, kind));
            (freed, had_it)
        })
        .collect::<Vec<_>>();
    // Those who could take no job of several kinds go first, so that the others keep their chance of one.
    waiting.sort_by_key(|(_, had_it)| *had_it);
    for id in &order {
        let pool = pool_of(id)?;
        for (rank, kind) in pool.job.pop_types.iter().enumerate() {
            let mut left = Vec::with_capacity(waiting.len());
            for (freed, had_it) in waiting {
                let asked = pops[freed.pop].kind == *kind && (rank == 0 || had_it);
                if !(asked && place_one(freed.pop, freed.sex, id, pool)?) {
                    left.push((freed, had_it));
                }
            }
            waiting = left;
        }
    }
    Ok(())
}

/// Whether any of the building's present jobs may be held by several kinds of people.
fn has_a_mixed_job(definition: &BuildingType, building: &BuildingState) -> Result<bool, DataError> {
    let pools = building_job_pools(definition, building)?;
    Ok(pools.iter().any(|pool| pool.job.is_mixed()))
}

/// Offer the returning workers of one pop whose held places were released the current jobs of those buildings.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn offer_flagged_returns(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    rows: &[crate::away::AwayRow],
    month: u8,
    quality: &crate::FarmlandQuality,
    now: u64,
) -> Result<(), DataError> {
    let mut together = ReturnsTogether::default();
    offer_each_return(
        rules,
        place,
        pop_index,
        rows,
        month,
        quality,
        now,
        &mut together,
    )?;
    together.offer(rules, place, month, quality, now)
}

/// Those who come home in one hour to buildings with a job of several kinds, by building. There the order among them counts, over all
/// the pops of the party (CK-818).
#[derive(Default)]
pub struct ReturnsTogether(BTreeMap<usize, Vec<Freed>>);

impl ReturnsTogether {
    /// Offer them the jobs of their buildings.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn offer(
        self,
        rules: &Rules,
        place: &mut PlaceState,
        month: u8,
        quality: &crate::FarmlandQuality,
        now: u64,
    ) -> Result<(), DataError> {
        for (index, freed) in self.0 {
            // Who owns is read before the first of them is offered a place, which could make his household an owner.
            let owners = crate::building_owners(&place.pops, &place.buildings, index)?;
            let building = &place.buildings[index];
            let definition = definition(rules, building)?;
            let (abandoned, before) = (building.abandoned, building.employment.clone());
            ask_for_spare_fuel(rules, place, index, now)?;
            offer_released(
                rules,
                &place.prices_milli,
                &place.pops,
                &mut place.buildings,
                index,
                definition,
                month,
                days_of_return(now, month)?,
                quality,
                freed,
                &owners,
                None,
                &place.waters,
            )?;
            crate::fuel::after_homes::set_weighed(&mut place.buildings[index], None);
            let taken = place.buildings[index].employment != before;
            settle_returns(place, index, abandoned, taken)?;
        }
        Ok(())
    }
}

/// The jobs offered to those who come back are ranked by what each makes, a boiler's on the fuel spare now (CK-809).
fn ask_for_spare_fuel(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
    now: u64,
) -> Result<(), DataError> {
    if !crate::fuel::after_homes::works_on_spare(rules, &place.buildings[index]) {
        return Ok(());
    }
    let date = ck_sim::GameTime::from_hours(now)
        .date()
        .map_err(|_| missing_data("employment.return".into(), "invalid date of a return"))?;
    let prices = &place.prices_milli;
    let spare = crate::fuel::after_homes::weighed(rules, place, index, date.year, prices)?;
    crate::fuel::after_homes::set_weighed(&mut place.buildings[index], spare);
    Ok(())
}

fn days_of_return(now: u64, month: u8) -> Result<u64, DataError> {
    let failure = || missing_data("employment.return".into(), "invalid date of a return");
    let date = ck_sim::GameTime::from_hours(now)
        .date()
        .map_err(|_| failure())?;
    let days = ck_sim::days_in_month(date.year, month).map_err(|_| failure())?;
    Ok(u64::from(days))
}

/// Offer each returning worker of one pop whose held place was released the current building's jobs, one after the other. Those whose
/// building has a job of several kinds are put with `together` instead.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "A return is offered with the dated building context and the party's others."
)]
pub fn offer_each_return(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    rows: &[crate::away::AwayRow],
    month: u8,
    quality: &crate::FarmlandQuality,
    now: u64,
    together: &mut ReturnsTogether,
) -> Result<(), DataError> {
    let failure = || {
        missing_data(
            "employment.return".into(),
            "invalid returning worker or building",
        )
    };
    // Who owns is read before the first of them is offered a place, which could make his household an owner.
    let mut owners = BTreeMap::new();
    for row in rows.iter().filter(|row| row.flagged > 0) {
        let index = usize::try_from(row.building.ok_or_else(failure)?).map_err(|_| failure())?;
        owners.insert(
            index,
            crate::building_owners(&place.pops, &place.buildings, index)?,
        );
    }
    for row in rows {
        if row.flagged == 0 {
            continue;
        }
        if row.flagged > row.count {
            return Err(failure());
        }
        let building_index =
            usize::try_from(row.building.ok_or_else(failure)?).map_err(|_| failure())?;
        let building = place.buildings.get(building_index).ok_or_else(failure)?;
        let definition = definition(rules, building)?;
        if pop_index >= place.pops.len() || building.employment.len() != place.pops.len() {
            return Err(failure());
        }
        let freed = (0..row.flagged).map(|_| Freed {
            pop: pop_index,
            sex: row.sex,
            job: row.job.clone(),
        });
        if has_a_mixed_job(definition, building)? {
            together.0.entry(building_index).or_default().extend(freed);
            continue;
        }
        let abandoned = building.abandoned;
        let workers = building.employment[pop_index].workers;
        ask_for_spare_fuel(rules, place, building_index, now)?;
        for one in freed {
            offer_released(
                rules,
                &place.prices_milli,
                &place.pops,
                &mut place.buildings,
                building_index,
                definition,
                month,
                days_of_return(now, month)?,
                quality,
                vec![one],
                &owners[&building_index],
                None,
                &place.waters,
            )?;
        }
        crate::fuel::after_homes::set_weighed(&mut place.buildings[building_index], None);
        let taken = place.buildings[building_index].employment[pop_index].workers != workers;
        settle_returns(place, building_index, abandoned, taken)?;
    }
    Ok(())
}

/// Bring a building's lists and owners up to date once those who came back were offered its jobs.
fn settle_returns(
    place: &mut PlaceState,
    building_index: usize,
    abandoned: bool,
    taken: bool,
) -> Result<(), DataError> {
    if abandoned && !taken {
        // Nobody took it up: even resolving it would drop its repair plan and reserve.
        return Ok(());
    }
    let building = &mut place.buildings[building_index];
    for (pop, entry) in place.pops.iter_mut().zip(&building.employment) {
        pop.employment[building_index] = entry.clone();
    }
    if abandoned {
        // The worker's pop takes the building up as a hire's does, and its own wage claims there lapse.
        building.abandoned = false;
        resolve_alone_in_place(place, building_index)?;
    } else {
        resolve_alone(&place.pops, &mut place.buildings, building_index)?;
    }
    Ok(())
}

/// The sex of a worker who goes from a job to another.
#[derive(Clone, Copy)]
pub enum TransferSex {
    /// The job has no count by sex, as in old fixtures.
    Legacy,
    /// A worker of this sex.
    Known(crate::population::Sex),
}

impl From<crate::population::Sex> for TransferSex {
    fn from(sex: crate::population::Sex) -> Self {
        Self::Known(sex)
    }
}

// A missing source split is accepted only for legacy aggregate fixtures.
/// The sex of the next worker to go from a job to another: none where nobody may.
///
/// # Errors
/// Returns an error if the workers do not fit the job.
pub fn transfer_sex(
    building: &BuildingState,
    source_id: &str,
    destination: &crate::JobPool,
    pop: usize,
    held: &[BTreeMap<String, crate::SexCounts>],
    initialized: bool,
) -> Result<Option<TransferSex>, DataError> {
    use crate::population::Sex;
    let entry = &building.employment[pop];
    let reserved = held
        .get(pop)
        .and_then(|jobs| jobs.get(source_id))
        .cloned()
        .unwrap_or_default();
    let Some(source) = entry.sex_jobs.get(source_id) else {
        if initialized || reserved.men > 0 || reserved.women > 0 {
            return Err(missing_data(
                "employment.jobs".into(),
                "held job has no sex counts",
            ));
        }
        return Ok(Some(TransferSex::Legacy));
    };
    if !entry.sex_totals_valid() {
        if !initialized && reserved.men == 0 && reserved.women == 0 {
            return Ok(Some(TransferSex::Legacy));
        }
        return Err(missing_data(
            "employment.jobs".into(),
            "inconsistent source sex counts",
        ));
    }
    for sex in [Sex::Man, Sex::Woman] {
        let (count, held_count, maximum) = match sex {
            Sex::Man => (
                source.men,
                reserved.men,
                destination.job.sex_max.as_ref().map_or(1000, |max| max.men),
            ),
            Sex::Woman => (
                source.women,
                reserved.women,
                destination
                    .job
                    .sex_max
                    .as_ref()
                    .map_or(1000, |max| max.women),
            ),
        };
        let labour_count = entry.labour_count(source_id, sex);
        let free = count
            .checked_sub(held_count)
            .and_then(|n| n.checked_sub(labour_count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "held people exceed source"))?;
        let mut occupied = 0_u64;
        for employment in &building.employment {
            let count = employment
                .jobs
                .get(&destination.job.id)
                .copied()
                .unwrap_or(0);
            let split = employment.sex_jobs.get(&destination.job.id);
            if count > 0
                && split.is_none_or(|split| split.men.checked_add(split.women) != Some(count))
            {
                if !initialized && reserved.men == 0 && reserved.women == 0 {
                    return Ok(Some(TransferSex::Legacy));
                }
                return Err(missing_data(
                    "employment.jobs".into(),
                    "inconsistent destination sex counts",
                ));
            }
            let amount = split.map_or(0, |split| match sex {
                Sex::Man => split.men,
                Sex::Woman => split.women,
            });
            occupied = occupied
                .checked_add(amount)
                .ok_or_else(|| missing_data("employment.jobs".into(), "sex count overflow"))?;
        }
        let capacity = crate::population::sex_capacity(destination.places, maximum)
            .ok_or_else(|| missing_data("employment.jobs".into(), "invalid sex maximum"))?;
        if free > 0 && occupied < capacity {
            return Ok(Some(TransferSex::Known(sex)));
        }
    }
    Ok(None)
}

/// Move workers of a building to its better paid open jobs, for a month of a common year.
///
/// # Errors
/// Returns an error if workers, jobs or pay do not fit the building.
#[expect(
    clippy::too_many_arguments,
    reason = "Placement uses a frozen building and monthly price snapshot."
)]
#[cfg(any(test, feature = "test-fixtures"))]
pub fn place_internal(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    def: &BuildingType,
    building_index: usize,
    month: u8,
    quality: &crate::FarmlandQuality,
    held: &[BTreeMap<String, crate::SexCounts>],
) -> Result<(), DataError> {
    let days = ck_sim::days_in_month(1, month)
        .map_err(|error| missing_data("employment.month".into(), &error.to_string()))?;
    place_internal_for_days(
        rules,
        prices,
        pops,
        buildings,
        def,
        building_index,
        month,
        u64::from(days),
        quality,
        held,
        &crate::PlaceWaters::default(),
    )
    .map(|_| ())
}

/// One worker moved to a better job of the same building.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InternalMove {
    /// The mover's pop.
    pub pop: usize,
    /// The job left.
    pub source: String,
    /// The job taken.
    pub destination: String,
    /// The mover's sex.
    pub sex: crate::population::Sex,
    /// How many of the pop and sex who may move are left in the job.
    pub left: u64,
}

/// Move one worker of a pop between two jobs of a building. `away` counts those of the source who hold it from a journey.
pub(crate) fn transfer_one(
    entry: &mut crate::Employment,
    away: Option<&crate::SexCounts>,
    pop: usize,
    source: String,
    destination: String,
    sex: TransferSex,
) -> Result<Option<InternalMove>, DataError> {
    let TransferSex::Known(sex) = sex else {
        entry.sex_jobs.clear();
        let remaining = entry.jobs[&source] - 1;
        if remaining == 0 {
            entry.jobs.remove(&source);
        } else {
            entry.jobs.insert(source, remaining);
        }
        *entry.jobs.entry(destination).or_default() += 1;
        return Ok(None);
    };
    let mut updated = entry.clone();
    if !updated.remove_sex_job(&source, sex, 1) || !updated.add_sex_job(&destination, sex, 1) {
        return Err(missing_data(
            "employment.jobs".into(),
            "cannot transfer sex-specific job",
        ));
    }
    let left = updated
        .sex_jobs
        .get(&source)
        .map_or(0, |counts| counts.of(sex))
        .saturating_sub(away.map_or(0, |counts| counts.of(sex)))
        .saturating_sub(updated.labour_count(&source, sex));
    *entry = updated;
    Ok(Some(InternalMove {
        pop,
        source,
        destination,
        sex,
        left,
    }))
}

/// Fill the building's open jobs, best first, from its lower ones, and return the moves in order. A move of legacy counts without
/// sexes, which only old fixtures have, is not among them.
#[expect(
    clippy::too_many_arguments,
    reason = "Placement uses a frozen building and monthly price snapshot."
)]
pub(crate) fn place_internal_for_days(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    def: &BuildingType,
    building_index: usize,
    month: u8,
    month_days: u64,
    quality: &crate::FarmlandQuality,
    held: &[BTreeMap<String, crate::SexCounts>],
    waters: &crate::PlaceWaters,
) -> Result<Vec<InternalMove>, DataError> {
    let mut moves = Vec::new();
    let owners = resolve_alone(pops, buildings, building_index)?;
    let building = &mut buildings[building_index];
    let pools = building_job_pools(def, building)?;
    let order = ranked_jobs(
        rules, pops, prices, building, def, &owners, month, month_days, quality, None, waters,
    )?;
    loop {
        let mut chosen = None;
        for (dest_rank, dest_id) in order.iter().enumerate() {
            let dest = pools
                .iter()
                .find(|pool| pool.job.id == *dest_id)
                .expect("ranked pool exists");
            let filled = building
                .employment
                .iter()
                .try_fold(0_u64, |sum, entry| {
                    sum.checked_add(entry.jobs.get(dest_id).copied().unwrap_or(0))
                })
                .ok_or_else(|| missing_data("employment.jobs".into(), "filled count overflow"))?;
            if filled >= dest.places {
                continue;
            }
            let offer = building
                .wage_offers
                .get(dest_id)
                .copied()
                .ok_or_else(|| missing_data("wages.offer".into(), "missing committed offer"))?;
            for source_id in order[dest_rank + 1..].iter().rev() {
                for (pop_index, pop) in pops.iter().enumerate() {
                    // Of a job of several kinds only the first: the others would take the place before anybody without work was
                    // asked (CK-818).
                    if !dest.job.takes_ahead(&pop.kind)
                        || building.employment[pop_index]
                            .jobs
                            .get(source_id)
                            .copied()
                            .unwrap_or(0)
                            == 0
                    {
                        continue;
                    }
                    let minimum = crate::wages::pop_minimum_wage(rules, prices, pop, &pop.kind)
                        .ok_or_else(|| {
                            missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                        })?;
                    if offer >= minimum {
                        let Some(sex) = transfer_sex(
                            building,
                            source_id,
                            dest,
                            pop_index,
                            held,
                            !pop.disease_state.diseases.is_empty(),
                        )?
                        else {
                            continue;
                        };
                        chosen = Some((dest_id.clone(), source_id.clone(), pop_index, sex));
                        break;
                    }
                }
                if chosen.is_some() {
                    break;
                }
            }
            if chosen.is_some() {
                break;
            }
        }
        let Some((dest, source, pop, sex)) = chosen else {
            break;
        };
        let entry = &mut building.employment[pop];
        let away = held.get(pop).and_then(|jobs| jobs.get(&source));
        moves.extend(transfer_one(entry, away, pop, source, dest, sex)?);
        pops[pop].employment[building_index] = entry.clone();
    }
    Ok(moves)
}

#[cfg(test)]
mod placement_tests;
