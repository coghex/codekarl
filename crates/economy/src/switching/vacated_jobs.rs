//! A job that lost its last worker takes one from less valuable work in the same building at once (CK-873, owner r54).

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, PlaceState, PopState, Rules,
    building_job_pools, definition, job_ranking::RankedJob, job_ranking::job_values, missing_data,
    ranking_owners, worker_settlement::transfer_one,
};
use crate::{
    SexCounts,
    population::{EmploymentChoice, Sex},
};
use std::collections::BTreeSet;

fn fail() -> DataError {
    missing_data(
        "employment.vacated".into(),
        "invalid roster, job pool or date of a vacated job",
    )
}

/// How many of each pop, by job, may not be moved: those away who hold their place, and those who took it just now.
pub(super) type Kept = Vec<BTreeMap<String, SexCounts>>;

/// The open jobs of a building that a settlement left without anybody, and who may not be moved into them.
#[derive(Debug)]
pub(crate) struct Emptied {
    pub(super) jobs: BTreeSet<String>,
    pub(super) kept: Kept,
}

/// The jobs of a place that an operation took somebody from. Those that are empty when it commits are filled together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LostJobs(BTreeMap<usize, BTreeSet<String>>);

impl LostJobs {
    /// One job of a building.
    pub(crate) fn add(&mut self, building: usize, job: String) {
        self.0.entry(building).or_default().insert(job);
    }

    /// The job, if any, of somebody who died, aged or fell ill for good.
    pub(crate) fn add_choice(&mut self, choice: EmploymentChoice) {
        if let EmploymentChoice::Job { building, job } = choice
            && let Ok(building) = usize::try_from(building)
        {
            self.add(building, job);
        }
    }

    /// Also those of another step of the same operation.
    pub(crate) fn join(&mut self, other: Self) {
        for (building, jobs) in other.0 {
            self.0.entry(building).or_default().extend(jobs);
        }
    }

    /// The jobs that had somebody before an operation and have nobody after it.
    pub(crate) fn between(before: &PlaceState, after: &PlaceState) -> Self {
        let mut lost = Self::default();
        for (index, (old, new)) in before.buildings.iter().zip(&after.buildings).enumerate() {
            if old.employment == new.employment {
                continue;
            }
            for job in occupied(old).difference(&occupied(new)) {
                lost.add(index, (*job).clone());
            }
        }
        lost
    }
}

/// The jobs of a building that somebody holds, at home or away.
pub(super) fn occupied(building: &BuildingState) -> BTreeSet<&String> {
    let entries = building.employment.iter().flat_map(|entry| &entry.jobs);
    entries
        .filter(|(_, count)| **count > 0)
        .map(|(job, _)| job)
        .collect()
}

/// The day and the ground by which a vacated job is weighed against the others.
pub(crate) struct Day<'a> {
    pub(crate) year: u16,
    pub(crate) month: u8,
    /// The place's farmland, where the map has any.
    pub(crate) quality: Option<&'a crate::FarmlandQuality>,
}

/// Fill the place's vacated jobs, one worker for each, at today's prices of the place. `placed` tells how many of a pop's workers of
/// a sex took a building's job in the same operation: they stay there.
///
/// # Errors
/// Rejects an invalid date, inconsistent rosters or a value that cannot be reckoned. The caller drops the whole operation.
pub(crate) fn fill_vacated_jobs(
    rules: &Rules,
    place: &mut PlaceState,
    lost: &LostJobs,
    day: &Day<'_>,
    placed: impl Fn(usize, usize, &str, Sex) -> u64,
) -> Result<(), DataError> {
    for (&index, jobs) in &lost.0 {
        let building = place.buildings.get(index).ok_or_else(fail)?;
        let def = definition(rules, building)?;
        if !could_fill(building, def, jobs)? {
            continue;
        }
        let mut kept = vec![BTreeMap::new(); place.pops.len()];
        for (pop, rows) in kept.iter_mut().enumerate() {
            for job in building.employment[pop].jobs.keys() {
                let mut held = crate::trade::held_job_counts(place, index, pop, job)?;
                for (count, sex) in [(&mut held.men, Sex::Man), (&mut held.women, Sex::Woman)] {
                    *count = count
                        .checked_add(placed(index, pop, job, sex))
                        .ok_or_else(fail)?;
                }
                rows.insert(job.clone(), held);
            }
        }
        let emptied = Emptied {
            jobs: jobs.clone(),
            kept,
        };
        let prices = place.prices_milli.clone();
        fill_emptied(rules, place, index, &prices, day, Some(emptied))?;
    }
    Ok(())
}

/// Fill the jobs that a settlement of a building left without anybody, once its levels, rosters and owners are final. They are
/// weighed as at the month's placement, by what the building's recipes make of what it holds now, a boiler's on the fuel spare now
/// (CK-809): a forecast made for the settlement still has the former crew in it.
///
/// # Errors
/// Rejects an invalid date, inconsistent rosters or a value that cannot be reckoned. The caller drops the whole operation.
pub(crate) fn fill_emptied(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
    prices: &[u64],
    day: &Day<'_>,
    emptied: Option<Emptied>,
) -> Result<(), DataError> {
    let Some(Emptied { jobs, kept }) = emptied else {
        return Ok(());
    };
    let definition = definition(rules, place.buildings.get(index).ok_or_else(fail)?)?;
    let month_days = ck_sim::days_in_month(day.year, day.month).map_err(|_| fail())?;
    let uniform = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
    let spare = crate::fuel::after_homes::weighed(rules, place, index, day.year, prices)?;
    crate::fuel::after_homes::set_weighed(&mut place.buildings[index], spare);
    Vacancies {
        rules,
        prices,
        definition,
        building: index,
        month: day.month,
        month_days: u64::from(month_days),
        quality: day.quality.unwrap_or(&uniform),
        waters: &place.waters,
    }
    .fill(&mut place.pops, &mut place.buildings, &jobs, &kept)?;
    crate::fuel::after_homes::set_weighed(&mut place.buildings[index], None);
    Ok(())
}

/// Whether one of the jobs is still there, open and without anybody, and the building has other workers.
pub(super) fn could_fill(
    building: &BuildingState,
    definition: &BuildingType,
    jobs: &BTreeSet<String>,
) -> Result<bool, DataError> {
    if definition.methods.is_empty()
        || building.abandoned
        || building.employment.iter().all(|entry| entry.workers == 0)
    {
        return Ok(false);
    }
    let held = occupied(building);
    let pools = building_job_pools(definition, building)?;
    Ok(pools
        .iter()
        .any(|pool| pool.places > 0 && jobs.contains(&pool.job.id) && !held.contains(&pool.job.id)))
}

/// The dated context of one building's vacated jobs.
struct Vacancies<'a> {
    rules: &'a Rules,
    prices: &'a [u64],
    definition: &'a BuildingType,
    building: usize,
    month: u8,
    month_days: u64,
    quality: &'a crate::FarmlandQuality,
    waters: &'a crate::PlaceWaters,
}

impl Vacancies<'_> {
    /// Offer each empty job of `jobs`, best first, one worker of the lowest job below it that has somebody for it. All are weighed
    /// once, before anybody moves, and a job that a move empties is not filled in its turn.
    fn fill(
        &self,
        pops: &mut [PopState],
        buildings: &mut [BuildingState],
        jobs: &BTreeSet<String>,
        kept: &[BTreeMap<String, SexCounts>],
    ) -> Result<(), DataError> {
        let owners = ranking_owners(pops, buildings, self.building)?;
        let building = &mut buildings[self.building];
        let pools = building_job_pools(self.definition, building)?;
        let ranked = job_values(
            self.rules,
            pops,
            self.prices,
            building,
            self.definition,
            &owners,
            self.month,
            self.month_days,
            self.quality,
            None,
            self.waters,
        )?;
        let empty = {
            let held = occupied(building);
            let ids = ranked.iter().map(|row| &row.id);
            ids.filter(|id| jobs.contains(*id) && !held.contains(id))
                .cloned()
                .collect::<BTreeSet<_>>()
        };
        for vacancy in ranked.iter().filter(|row| empty.contains(&row.id)) {
            let mut pools = pools.iter();
            let pool = pools
                .find(|pool| pool.job.id == vacancy.id)
                .ok_or_else(fail)?;
            if vacancy.value.is_none() || pool.places == 0 {
                continue;
            }
            let mut sources = ranked
                .iter()
                .filter(|row| row.is_below(vacancy))
                .collect::<Vec<_>>();
            sources.sort_by(|left, right| left.lowest_first(right));
            for source in sources {
                let Some((pop, sex)) = self.worker(pops, building, source, pool, kept)? else {
                    continue;
                };
                let entry = &mut building.employment[pop];
                let (from, to) = (source.id.clone(), vacancy.id.clone());
                transfer_one(entry, None, pop, from, to, sex.into())?;
                pops[pop].employment[self.building] = entry.clone();
                if let Some(target) = &pool.job.sex_target {
                    let carry = building.hire_carries.entry(vacancy.id.clone());
                    carry.or_default().hired(target.women, sex);
                }
                break;
            }
        }
        Ok(())
    }

    /// Whom a lower job gives: the sex the vacancy calls for before the other, its kinds in its order, and the pops in theirs.
    fn worker(
        &self,
        pops: &[PopState],
        building: &BuildingState,
        source: &RankedJob,
        pool: &crate::JobPool,
        kept: &[BTreeMap<String, SexCounts>],
    ) -> Result<Option<(usize, Sex)>, DataError> {
        let job = &pool.job;
        let offer = building.wage_offers.get(&job.id).copied().unwrap_or(0);
        let mut order = Vec::new();
        for kind in &job.pop_types {
            for (index, pop) in pops.iter().enumerate() {
                if pop.kind != *kind || !job.takes_ahead(kind) || order.contains(&index) {
                    continue;
                }
                let least = crate::wages::pop_minimum_wage(self.rules, self.prices, pop, &pop.kind)
                    .ok_or_else(fail)?;
                if offer >= least {
                    order.push(index);
                }
            }
        }
        let mut free = Vec::with_capacity(order.len());
        for pop in order {
            let entry = &building.employment[pop];
            let Some(counts) = entry.sex_jobs.get(&source.id) else {
                continue;
            };
            let kept = kept.get(pop).and_then(|jobs| jobs.get(&source.id));
            let left = |sex: Sex| {
                counts
                    .of(sex)
                    .checked_sub(kept.map_or(0, |kept| kept.of(sex)))?
                    .checked_sub(entry.labour_count(&source.id, sex))
            };
            let men = left(Sex::Man).ok_or_else(fail)?;
            let women = left(Sex::Woman).ok_or_else(fail)?;
            free.push((pop, SexCounts { women, men }));
        }
        let allowed = |sex: Sex| {
            let most = job.sex_max.as_ref().map_or(1000, |max| match sex {
                Sex::Man => max.men,
                Sex::Woman => max.women,
            });
            crate::population::sex_capacity(pool.places, most).is_some_and(|places| places > 0)
        };
        let called = job.sex_target.as_ref().and_then(|target| {
            let carry = building.hire_carries.get(&job.id).cloned();
            carry.unwrap_or_default().called(target.women)
        });
        let find = |sex: Sex| {
            let mut rows = free.iter().filter(|_| allowed(sex));
            rows.find(|(_, people)| people.of(sex) > 0)
                .map(|(pop, _)| (*pop, sex))
        };
        Ok(match called {
            Some(Sex::Man) => find(Sex::Man).or_else(|| find(Sex::Woman)),
            Some(Sex::Woman) => find(Sex::Woman).or_else(|| find(Sex::Man)),
            None => free.iter().find_map(|(pop, people)| {
                [Sex::Man, Sex::Woman]
                    .into_iter()
                    .find(|&sex| allowed(sex) && people.of(sex) > 0)
                    .map(|sex| (*pop, sex))
            }),
        })
    }
}
