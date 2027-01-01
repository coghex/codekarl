//! Staffed production.

use std::borrow::Cow;

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, Employment, Method, ProductionJob, Rules,
    largest_remainder, missing_data,
};

/// A building-wide pool of positions with a shared job id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobPool {
    /// Definition shared by the contributing methods.
    pub job: ProductionJob,
    /// Total places across all levels.
    pub places: u64,
}

/// Borrowed counterpart of [`JobPool`] for read-only inspection without cloning job definitions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BorrowedJobPool<'a> {
    /// Definition shared by the contributing methods.
    pub(crate) job: &'a ProductionJob,
    /// Total places across all levels.
    pub(crate) places: u64,
}

/// Borrowed counterpart of [`building_job_pools`] writing into a reusable buffer without cloning
/// `ProductionJob` definitions or allocating intermediate level vectors on the common unpaused path.
///
/// # Errors
/// As [`building_job_pools`].
pub(crate) fn borrowed_building_job_pools_into<'a>(
    definition: &'a BuildingType,
    building: &BuildingState,
    out: &mut Vec<BorrowedJobPool<'a>>,
) -> Result<(), DataError> {
    out.clear();
    let levels = working_method_levels_cow(building)?;
    if definition.methods.is_empty() {
        let total = u64::from(building.levels);
        let count = if definition.id == "granary" {
            total.div_ceil(4)
        } else {
            total
        };
        accumulate_borrowed_jobs(&definition.jobs, count, out)?;
        out.retain(|pool| pool.places > 0);
        out.sort_by_key(|pool| !pool.job.manager);
        return Ok(());
    }
    if levels.len() != definition.methods.len() {
        return Err(missing_data(
            "employment.jobs".to_owned(),
            "method levels do not match definition",
        ));
    }
    for (method, &count) in definition.methods.iter().zip(levels.iter()) {
        accumulate_borrowed_jobs(&method.jobs, u64::from(count), out)?;
    }
    out.retain(|pool| pool.places > 0);
    out.sort_by_key(|pool| !pool.job.manager);
    for record in &building.level_records {
        if !record.held_by_boat() || record.paused {
            continue;
        }
        let fail = || {
            missing_data(
                "employment.jobs".to_owned(),
                "level names no counted method",
            )
        };
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(fail)?;
        for job in &method.jobs {
            let idle = u64::from(job.places) - record.places_of(job.places);
            if idle == 0 {
                continue;
            }
            let pool = out.iter_mut().find(|pool| pool.job.id == job.id);
            let pool = pool.ok_or_else(fail)?;
            pool.places = pool.places.checked_sub(idle).ok_or_else(fail)?;
        }
    }
    out.retain(|pool| pool.places > 0);
    Ok(())
}

fn accumulate_borrowed_jobs<'a>(
    jobs: &'a [ProductionJob],
    count: u64,
    out: &mut Vec<BorrowedJobPool<'a>>,
) -> Result<(), DataError> {
    for job in jobs {
        let places = u64::from(job.places)
            .checked_mul(count)
            .ok_or_else(|| missing_data("employment.jobs".to_owned(), "places overflow"))?;
        if let Some(pool) = out.iter_mut().find(|pool| pool.job.id == job.id) {
            if pool.job.pop_types != job.pop_types
                || pool.job.wage_weight_pm != job.wage_weight_pm
                || pool.job.manager != job.manager
                || pool.job.sex_max != job.sex_max
                || pool.job.sex_target != job.sex_target
            {
                return Err(missing_data(
                    format!("employment.jobs.{}", job.id),
                    "job definitions disagree",
                ));
            }
            pool.places = pool
                .places
                .checked_add(places)
                .ok_or_else(|| missing_data("employment.jobs".to_owned(), "places overflow"))?;
        } else {
            out.push(BorrowedJobPool { job, places });
        }
    }
    Ok(())
}

/// Pool the jobs of a building's working levels in method-table order, managers first: each level's places from its own record,
/// so that one held by its boat has only those that the boat keeps busy (CK-740).
///
/// # Errors
/// Returns an error if the levels do not match the definition, or job definitions
/// with the same id disagree about eligibility, weight or management.
pub fn building_job_pools(
    definition: &BuildingType,
    building: &BuildingState,
) -> Result<Vec<JobPool>, DataError> {
    recorded_job_pools(
        definition,
        building,
        &working_method_levels(building)?,
        false,
    )
}

/// [`building_job_pools`] with the paused levels counted as if they worked.
///
/// # Errors
/// As [`building_job_pools`].
pub(super) fn standing_job_pools(
    definition: &BuildingType,
    building: &BuildingState,
) -> Result<Vec<JobPool>, DataError> {
    recorded_job_pools(definition, building, &building.method_levels, true)
}

/// How many of a job's `places` on a method's working levels their boats leave without use (CK-740).
pub(super) fn idle_places(building: &BuildingState, method: usize, places: u16) -> u64 {
    building
        .level_records
        .iter()
        .filter(|record| !record.paused && record.held_by_boat())
        .filter(|record| usize::try_from(record.method).ok() == Some(method))
        .map(|record| u64::from(places) - record.places_of(places))
        .sum()
}

fn recorded_job_pools(
    definition: &BuildingType,
    building: &BuildingState,
    levels: &[u32],
    paused: bool,
) -> Result<Vec<JobPool>, DataError> {
    if definition.methods.is_empty() {
        return level_job_pools(definition, &[building.levels]);
    }
    let mut pools = level_job_pools(definition, levels)?;
    for record in &building.level_records {
        if !record.held_by_boat() || (record.paused && !paused) {
            continue;
        }
        let fail = || {
            missing_data(
                "employment.jobs".to_owned(),
                "level names no counted method",
            )
        };
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(fail)?;
        for job in &method.jobs {
            let idle = u64::from(job.places) - record.places_of(job.places);
            if idle == 0 {
                continue;
            }
            let pool = pools.iter_mut().find(|pool| pool.job.id == job.id);
            let pool = pool.ok_or_else(fail)?;
            pool.places = pool.places.checked_sub(idle).ok_or_else(fail)?;
        }
    }
    pools.retain(|pool| pool.places > 0);
    Ok(pools)
}

/// Pool the jobs of so many levels of each method in method-table order, managers first, with all the places of the method:
/// for levels that have no record yet. A standing building's are [`building_job_pools`].
///
/// # Errors
/// Returns an error if the levels do not match the definition, or job definitions
/// with the same id disagree about eligibility, weight or management.
pub fn level_job_pools(
    definition: &BuildingType,
    levels: &[u32],
) -> Result<Vec<JobPool>, DataError> {
    if !definition.methods.is_empty() && levels.len() != definition.methods.len() {
        return Err(missing_data(
            "employment.jobs".to_owned(),
            "method levels do not match definition",
        ));
    }
    let mut pools: Vec<JobPool> = Vec::new();
    let entries: Vec<(&[ProductionJob], u64)> = if definition.methods.is_empty() {
        let total = levels
            .iter()
            .try_fold(0_u64, |sum, level| sum.checked_add(u64::from(*level)))
            .ok_or_else(|| missing_data("employment.jobs".to_owned(), "levels overflow"))?;
        let count = if definition.id == "granary" {
            total.div_ceil(4)
        } else {
            total
        };
        vec![(&definition.jobs, count)]
    } else {
        definition
            .methods
            .iter()
            .zip(levels)
            .map(|(method, count)| (method.jobs.as_slice(), u64::from(*count)))
            .collect()
    };
    for (jobs, count) in entries {
        for job in jobs {
            let places = u64::from(job.places)
                .checked_mul(count)
                .ok_or_else(|| missing_data("employment.jobs".to_owned(), "places overflow"))?;
            if let Some(pool) = pools.iter_mut().find(|pool| pool.job.id == job.id) {
                if pool.job.pop_types != job.pop_types
                    || pool.job.wage_weight_pm != job.wage_weight_pm
                    || pool.job.manager != job.manager
                    || pool.job.sex_max != job.sex_max
                    || pool.job.sex_target != job.sex_target
                {
                    return Err(missing_data(
                        format!("employment.jobs.{}", job.id),
                        "job definitions disagree",
                    ));
                }
                pool.places = pool
                    .places
                    .checked_add(places)
                    .ok_or_else(|| missing_data("employment.jobs".to_owned(), "places overflow"))?;
            } else {
                pools.push(JobPool {
                    job: job.clone(),
                    places,
                });
            }
        }
    }
    pools.retain(|pool| pool.places > 0);
    pools.sort_by_key(|pool| !pool.job.manager);
    Ok(pools)
}

/// Return staffed person-days for one pop, in pool order, after allocating its absence.
/// Ordinary jobs are charged before managers; no job can lose more days than it holds.
///
/// # Errors
/// Returns an error on an arithmetic overflow.
pub fn staffed_job_days(
    pools: &[JobPool],
    employment: &Employment,
    days: u64,
    away: u64,
) -> Result<Vec<u64>, DataError> {
    let mut staffed = pools
        .iter()
        .map(|pool| {
            employment
                .jobs
                .get(&pool.job.id)
                .copied()
                .unwrap_or(0)
                .saturating_sub(employment.labour_total(&pool.job.id))
                .checked_mul(days)
                .ok_or_else(|| missing_data("employment.days".to_owned(), "person-days overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut remaining = away;
    for managers in [false, true] {
        loop {
            let weights = pools
                .iter()
                .enumerate()
                .map(|(index, pool)| {
                    if pool.job.manager == managers && staffed[index] > 0 {
                        employment
                            .jobs
                            .get(&pool.job.id)
                            .copied()
                            .unwrap_or(0)
                            .saturating_sub(employment.labour_total(&pool.job.id))
                    } else {
                        0
                    }
                })
                .collect::<Vec<_>>();
            if remaining == 0 || weights.iter().all(|weight| *weight == 0) {
                break;
            }
            let allocations = largest_remainder(remaining, &weights)
                .map_err(|problem| missing_data("employment.days".to_owned(), problem))?;
            let mut charged = 0_u64;
            for (staff, allocation) in staffed.iter_mut().zip(allocations) {
                let debit = (*staff).min(allocation);
                *staff -= debit;
                charged += debit;
            }
            if charged == 0 {
                break;
            }
            remaining -= charged;
        }
    }
    Ok(staffed)
}

/// The days worked in each job pool, over all pops, less the days that their workers were away.
///
/// # Errors
/// Returns an error if the dimensions do not match or the days overflow.
pub fn pool_staffing(
    pools: &[JobPool],
    employment: &[Employment],
    away: &[u64],
    day_scale: u64,
) -> Result<Vec<u64>, DataError> {
    if employment.len() != away.len() {
        return Err(missing_data(
            "employment.days".to_owned(),
            "absence dimensions do not match",
        ));
    }
    let mut totals = vec![0_u64; pools.len()];
    for (entry, absent) in employment.iter().zip(away) {
        for (total, days) in totals
            .iter_mut()
            .zip(staffed_job_days(pools, entry, day_scale, *absent)?)
        {
            *total = total.checked_add(days).ok_or_else(|| {
                missing_data("employment.days".to_owned(), "staffed days overflow")
            })?;
        }
    }
    Ok(totals)
}

/// Attribute a pooled job's staffed days to its working records by their places.
/// The fractions remain exact until the consumer converts work into outputs.
///
/// # Errors
/// Returns an error if the pool, record or staffing dimensions are inconsistent.
pub fn attributed_job_days(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[u64],
    job_id: &str,
) -> Result<Vec<ck_sim::exact_ratio::ExactRatio>, DataError> {
    let staffed = staffed
        .iter()
        .map(|amount| ck_sim::exact_ratio::ExactRatio::from(*amount))
        .collect::<Vec<_>>();
    attributed_job_days_exact(definition, building, pools, &staffed, job_id)
}

pub(super) fn attributed_job_days_exact(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ck_sim::exact_ratio::ExactRatio],
    job_id: &str,
) -> Result<Vec<ck_sim::exact_ratio::ExactRatio>, DataError> {
    use ck_sim::exact_ratio::ExactRatio;
    if pools.len() != staffed.len() {
        return Err(missing_data(
            "employment.days".into(),
            "pool dimensions do not match",
        ));
    }
    let Some(index) = pools.iter().position(|pool| pool.job.id == job_id) else {
        return Ok(vec![ExactRatio::ZERO; building.level_records.len()]);
    };
    let pool = &pools[index];
    let mut result = Vec::with_capacity(building.level_records.len());
    let mut total_places = 0_u64;
    let mut days_by_places = BTreeMap::new();
    for record in &building.level_records {
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("employment.levels".into(), "level names no method"))?;
        let places = if record.paused {
            0
        } else {
            method
                .jobs
                .iter()
                .find(|job| job.id == job_id)
                .map_or(0, |job| record.places_of(job.places))
        };
        total_places = total_places
            .checked_add(places)
            .ok_or_else(|| missing_data("employment.days".into(), "job places overflow"))?;
        let days = days_by_places.entry(places).or_insert_with(|| {
            if pool.places == 0 {
                ExactRatio::ZERO
            } else {
                &staffed[index]
                    * ExactRatio::from_signed(i128::from(places), i128::from(pool.places))
            }
        });
        result.push(days.clone());
    }
    if total_places != pool.places {
        return Err(missing_data(
            "employment.days".into(),
            "pool places do not match working records",
        ));
    }
    Ok(result)
}

/// The part of its people that makes a good in a building.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn good_staffing(
    method: &Method,
    good: &str,
    pools: &[JobPool],
    staffed: &[u64],
    day_scale: u64,
    ceiling_pm: u64,
) -> Result<(u64, u64), DataError> {
    let selected = method.made_by.get(good);
    let mut filled = 0_u64;
    let mut capacity = 0_u64;
    for (index, pool) in pools.iter().enumerate() {
        let included = selected.map_or(!pool.job.manager, |id| pool.job.id == *id);
        if included {
            filled = filled.checked_add(staffed[index]).ok_or_else(|| {
                missing_data("employment.days".to_owned(), "staffed days overflow")
            })?;
            capacity = capacity
                .checked_add(pool.places.checked_mul(day_scale).ok_or_else(|| {
                    missing_data("employment.days".to_owned(), "capacity overflow")
                })?)
                .ok_or_else(|| missing_data("employment.days".to_owned(), "capacity overflow"))?;
        }
    }
    // Filled places never exceed the capacity times the ceiling: 1,000 per-mille for nominal days, a heavy job's output
    // ceiling (CK-459 §2.4) for production days.
    let ceiling = u128::from(capacity) * u128::from(ceiling_pm) / 1000;
    let filled = u64::try_from(u128::from(filled).min(ceiling))
        .map_err(|_| missing_data("employment.days".to_owned(), "staffed days overflow"))?;
    Ok((filled, capacity))
}

/// Counts production levels that are currently working, in method order, borrowing
/// `building.method_levels` directly when no level record is paused.
///
/// # Errors
/// Returns an error if paused records do not fit the standing counts.
pub(crate) fn working_method_levels_cow(
    building: &BuildingState,
) -> Result<Cow<'_, [u32]>, DataError> {
    if !building.level_records.iter().any(|record| record.paused) {
        return Ok(Cow::Borrowed(&building.method_levels));
    }
    let mut counts = building.method_levels.clone();
    for record in building.level_records.iter().filter(|record| record.paused) {
        let count = counts.get_mut(record.method as usize).ok_or_else(|| {
            missing_data("employment.levels".into(), "paused level names no method")
        })?;
        *count = count.checked_sub(1).ok_or_else(|| {
            missing_data(
                "employment.levels".into(),
                "paused levels exceed standing levels",
            )
        })?;
    }
    Ok(Cow::Owned(counts))
}

/// Counts production levels that are currently working, in method order.
///
/// # Errors
/// Returns an error if paused records do not fit the standing counts.
pub fn working_method_levels(building: &BuildingState) -> Result<Vec<u32>, DataError> {
    Ok(working_method_levels_cow(building)?.into_owned())
}

/// The output that the managers present leave a building, in thousandths: 1000 with every manager place filled for the whole month.
///
/// # Errors
/// Returns an error if levels, jobs or absences do not fit together.
///
/// # Panics
/// Never for valid rules: the factor is at most 1000.
pub fn manager_factor(
    definition: &BuildingType,
    building: &BuildingState,
    away: &[u64],
    day_scale: u64,
) -> Result<u64, DataError> {
    let working = working_method_levels(building)?;
    let working_levels = working.iter().map(|count| u64::from(*count)).sum::<u64>();
    if working_levels == 0 && building.levels > 0 {
        return Ok(u64::from(definition.penalty_pm));
    }
    let pools = building_job_pools(definition, building)?;
    if !pools.iter().any(|pool| pool.job.manager) {
        return Ok(1000);
    }
    if away.len() != building.employment.len() {
        return Err(missing_data(
            "employment.days".to_owned(),
            "absence dimensions do not match",
        ));
    }
    let managed_levels = if definition.methods.is_empty() {
        working_levels
    } else {
        definition
            .methods
            .iter()
            .zip(&working)
            .filter(|(method, _)| method.jobs.iter().any(|job| job.manager))
            .map(|(_, count)| u64::from(*count))
            .sum()
    };
    let capacity = managed_levels
        .checked_mul(day_scale)
        .ok_or_else(|| missing_data("employment.manager".to_owned(), "capacity overflow"))?;
    if capacity == 0 {
        return Ok(1000);
    }
    let mut present = 0_u64;
    for (employment, absent) in building.employment.iter().zip(away) {
        let staffed = staffed_job_days(&pools, employment, day_scale, *absent)?;
        for (pool, days) in pools.iter().zip(staffed) {
            if pool.job.manager {
                present = present.checked_add(days).ok_or_else(|| {
                    missing_data("employment.manager".to_owned(), "staffed days overflow")
                })?;
            }
        }
    }
    let missing = capacity.saturating_sub(present.min(capacity));
    Ok(1000
        - u64::try_from(
            u128::from(definition.penalty_pm) * u128::from(missing) / u128::from(capacity),
        )
        .expect("penalty fits"))
}

/// The kind of a building in the rules.
///
/// # Errors
/// Returns an error if the rules do not have it.
pub fn definition<'a>(
    rules: &'a Rules,
    building: &BuildingState,
) -> Result<&'a BuildingType, DataError> {
    rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data(format!("buildings.{}", building.kind), "definition missing"))
}
