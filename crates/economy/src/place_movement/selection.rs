//! Select anonymous primaries and count eligible movement pools.

use super::{
    DataError, EmploymentChoice, PlaceState, Population, Rules, Sex, SexCounts, Stage,
    StagedLedger, fail,
};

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
                let sex = if sex_index == 0 { Sex::Man } else { Sex::Woman };
                let live = rosters[sex_index]
                    .iter()
                    .find(|row| row.building == id && row.job == pool.job.id)
                    .map_or(0, |row| row.count)
                    .saturating_sub(building.employment[pop].labour_count(&pool.job.id, sex));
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
            let sex = if s == 0 { Sex::Man } else { Sex::Woman };
            rosters[s]
                .iter()
                .find(|row| row.building == id && row.job == job)
                .map_or(0, |row| row.count)
                .saturating_sub(building.employment[pop].labour_count(job, sex))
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
