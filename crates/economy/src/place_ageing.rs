//! Daily anonymous ageing and employment settlement at one place.

use std::collections::BTreeMap;

use crate::{
    DataError, PlaceState, Rules, building_job_pools, missing_data,
    population::{EmploymentChoice, EmploymentJob, Population, Sex, Stage},
};

fn fail() -> DataError {
    missing_data(
        "ageing".into(),
        "inconsistent population, condition, or employment roster",
    )
}

/// Employed and free anonymous adults at home, separately by sex.
///
/// Returns none for an inconsistent census, employment roster, or away record.
#[must_use]
pub fn home_workforce(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    named: &Population,
) -> Option<(crate::SexCounts, crate::SexCounts)> {
    let person = place.pops.get(pop)?;
    let home = place.trade.anonymous_at_home(pop, &person.cells, named)?;
    let jobs = rosters(rules, place, pop)?;
    let men = jobs[0]
        .iter()
        .try_fold(0_u64, |sum, job| sum.checked_add(job.count))?;
    let women = jobs[1]
        .iter()
        .try_fold(0_u64, |sum, job| sum.checked_add(job.count))?;
    Some((
        crate::SexCounts { women, men },
        crate::SexCounts {
            men: home.men.adults.checked_sub(men)?,
            women: home.women.adults.checked_sub(women)?,
        },
    ))
}

pub(crate) fn rosters(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
) -> Option<[Vec<EmploymentJob>; 2]> {
    let mut away = BTreeMap::<(u32, String, u8), u64>::new();
    let rows = place
        .trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .filter(|hands| hands.pop as usize == pop)
        .flat_map(|hands| &hands.rows)
        .chain(
            place
                .trade
                .expeditions
                .iter()
                .flat_map(|trip| &trip.groups)
                .filter(|group| group.pop as usize == pop)
                .flat_map(|group| &group.rows),
        );
    for row in rows {
        if let (Some(building), Some(job)) = (row.building, &row.job) {
            let value = away
                .entry((building, job.clone(), u8::from(row.sex == Sex::Woman)))
                .or_default();
            *value = value.checked_add(row.count.checked_sub(row.flagged)?)?;
        }
    }
    let mut result = [Vec::new(), Vec::new()];
    for (index, building) in place.buildings.iter().enumerate() {
        let id = u32::try_from(index).ok()?;
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)?;
        let pools = building_job_pools(definition, building).ok()?;
        let employment = building.employment.get(pop)?;
        if !employment.sex_totals_valid()
            || employment
                .jobs
                .keys()
                .any(|job| !pools.iter().any(|pool| pool.job.id == *job))
        {
            return None;
        }
        for pool in pools {
            let counts = employment
                .sex_jobs
                .get(&pool.job.id)
                .cloned()
                .unwrap_or_default();
            for (sex_index, count) in [counts.men, counts.women].into_iter().enumerate() {
                let held = away
                    .get(&(id, pool.job.id.clone(), u8::try_from(sex_index).ok()?))
                    .copied()
                    .unwrap_or(0);
                result[sex_index].push(EmploymentJob {
                    building: id,
                    job: pool.job.id.clone(),
                    count: count.checked_sub(held)?,
                });
            }
        }
    }
    Some(result)
}

/// Advance all anonymous at-home cells and settle employment for adult exits.
/// `named` is in pop order; away workers are taken from the place's saved rosters.
///
/// # Errors
/// Returns a data error without changing the place when any roster or condition is inconsistent.
pub fn advance(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
) -> Result<(), DataError> {
    let mut next = place.clone();
    let _ = advance_in_place(rules, &mut next, named)?;
    *place = next;
    Ok(())
}

/// Mutates `place` directly inside a caller-owned transaction. On error `place` may be partially modified.
/// Returns the jobs that somebody aged out of, which the caller settles.
pub(crate) fn advance_in_place(
    rules: &Rules,
    next: &mut PlaceState,
    named: &[Population],
) -> Result<crate::lost_jobs::LostJobs, DataError> {
    let mut lost = crate::lost_jobs::LostJobs::default();
    if named.len() != next.pops.len() {
        return Err(fail());
    }
    for (pop_index, census) in named.iter().enumerate() {
        let mut home = next
            .trade
            .anonymous_at_home(pop_index, &next.pops[pop_index].cells, census)
            .ok_or_else(fail)?;
        let mut jobs = rosters(rules, next, pop_index).ok_or_else(fail)?;
        let mut unemployed = [0_u64; 2];
        for (sex_index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
            let employed = jobs[sex_index]
                .iter()
                .try_fold(0_u64, |sum, job| sum.checked_add(job.count))
                .ok_or_else(fail)?;
            unemployed[sex_index] = home
                .cell_count(sex, Stage::Adult)
                .checked_sub(employed)
                .ok_or_else(fail)?;
        }
        let moves = {
            let pop = &mut next.pops[pop_index];
            for (allocation, jobs) in pop.employment_allocations.iter_mut().zip(&jobs) {
                if !allocation.reconcile(jobs) {
                    return Err(fail());
                }
            }
            pop.ageing
                .advance(
                    &mut pop.cells,
                    &mut home,
                    &mut pop.disease_state,
                    &mut pop.condition_states,
                )
                .ok_or_else(fail)?
        };
        for movement in moves {
            let sex = movement.from.sex;
            let sex_index = usize::from(sex == Sex::Woman);
            if movement.from.stage == Stage::Child && movement.to.stage == Stage::Adult {
                unemployed[sex_index] = unemployed[sex_index].checked_add(1).ok_or_else(fail)?;
            } else if movement.from.stage == Stage::Adult {
                let selected = next.pops[pop_index].employment_allocations[sex_index]
                    .take(unemployed[sex_index], &jobs[sex_index])
                    .ok_or_else(fail)?;
                match selected {
                    EmploymentChoice::Unemployed => {
                        unemployed[sex_index] =
                            unemployed[sex_index].checked_sub(1).ok_or_else(fail)?;
                    }
                    EmploymentChoice::Job { building, job } => {
                        let entry = jobs[sex_index]
                            .iter_mut()
                            .find(|entry| entry.building == building && entry.job == job)
                            .ok_or_else(fail)?;
                        entry.count = entry.count.checked_sub(1).ok_or_else(fail)?;
                        let building = usize::try_from(building).map_err(|_| fail())?;
                        let employment = next
                            .buildings
                            .get_mut(building)
                            .and_then(|item| item.employment.get_mut(pop_index))
                            .ok_or_else(fail)?;
                        if !employment.remove_sex_job(&job, sex, 1) {
                            return Err(fail());
                        }
                        *next.pops[pop_index]
                            .employment
                            .get_mut(building)
                            .ok_or_else(fail)? = employment.clone();
                        lost.add(building, job);
                    }
                }
            }
        }
        let pop = &mut next.pops[pop_index];
        pop.workers = pop
            .cells
            .men
            .adults
            .checked_add(pop.cells.women.adults)
            .ok_or_else(fail)?;
        pop.dependents = [&pop.cells.men, &pop.cells.women]
            .iter()
            .try_fold(0_u64, |sum, stage| {
                [stage.infants, stage.children, stage.disabled, stage.elders]
                    .into_iter()
                    .try_fold(sum, u64::checked_add)
            })
            .ok_or_else(fail)?;
    }
    Ok(lost)
}
