//! Local employment.

use super::{DataError, PlaceState, Rules, building_job_pools, missing_data, wages};

#[cfg(any(test, feature = "test-fixtures"))]
use super::{
    BTreeMap, Employment, ProductionJob, SexCounts, give, largest_remainder,
    move_open_positions_with_serial, resolve_owner_shares,
};

#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn release_excess_employment(place: &mut PlaceState) -> Result<(), DataError> {
    for pop_index in 0..place.pops.len() {
        let mut entries = Vec::new();
        for (building_index, building) in place.buildings.iter().enumerate() {
            let employment = building.employment.get(pop_index).ok_or_else(|| {
                missing_data(
                    "employment".to_owned(),
                    "employment dimensions do not match",
                )
            })?;
            for (id, count) in &employment.jobs {
                entries.push((
                    building_index,
                    id.clone(),
                    *count,
                    employment.sex_jobs.get(id).cloned(),
                ));
            }
        }
        let counts = entries
            .iter()
            .map(|(_, _, count, _)| *count)
            .collect::<Vec<_>>();
        let awards = give(place.pops[pop_index].workers, &counts)?;
        for building in &mut place.buildings {
            building.employment[pop_index] = Employment::default();
        }
        for ((building_index, id, original, sexes), count) in entries.into_iter().zip(awards) {
            if count == 0 {
                continue;
            }
            let entry = &mut place.buildings[building_index].employment[pop_index];
            entry.workers = entry.workers.checked_add(count).ok_or_else(|| {
                missing_data("employment.jobs".to_owned(), "worker count overflow")
            })?;
            if let Some(sexes) =
                sexes.filter(|sexes| sexes.men.checked_add(sexes.women) == Some(original))
            {
                let shares = largest_remainder(count, &[sexes.men, sexes.women])
                    .map_err(|error| missing_data("employment.jobs".into(), error))?;
                entry.sex_jobs.insert(
                    id.clone(),
                    SexCounts {
                        men: shares[0],
                        women: shares[1],
                    },
                );
            }
            entry.jobs.insert(id, count);
        }
        for (building_index, building) in place.buildings.iter().enumerate() {
            place.pops[pop_index].employment[building_index] =
                building.employment[pop_index].clone();
        }
    }
    Ok(())
}

/// The places of a job that the month may still fill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobBudget {
    /// The job.
    pub id: String,
    /// Its places that are left.
    pub remaining: u64,
}

/// Lets workers leave and hires others for the month, and returns the places of each job that are left.
///
/// # Errors
/// Returns an error for an inconsistent place.
pub fn fill_monthly_hiring(
    rules: &Rules,
    place: &mut PlaceState,
) -> Result<Vec<Vec<JobBudget>>, DataError> {
    // An owner's workers stay whatever their building offers (CK-700). Who owns is read before anybody leaves.
    let owners = (0..place.buildings.len())
        .map(|index| super::building_owners(&place.pops, &place.buildings, index))
        .collect::<Result<Vec<_>, _>>()?;
    // Other workers leave immediately when their own job no longer meets their minimum.
    for (building_index, owners) in owners.iter().enumerate() {
        let building = &place.buildings[building_index];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(|| missing_data("employment.jobs".into(), "building definition missing"))?;
        if definition.methods.is_empty() {
            continue;
        }
        let pools = building_job_pools(definition, building)?;
        for pool in pools {
            if pool.job.pop_types.iter().all(|kind| kind == "clergy") {
                continue;
            }
            let offer = place.buildings[building_index]
                .wage_offers
                .get(&pool.job.id)
                .copied()
                .unwrap_or(0);
            for (pop, &owner) in owners.iter().enumerate() {
                let count = place.buildings[building_index].employment[pop]
                    .jobs
                    .get(&pool.job.id)
                    .copied()
                    .unwrap_or(0);
                if count == 0 || owner {
                    continue;
                }
                let minimum = wages::pop_minimum_wage(
                    rules,
                    &place.prices_milli,
                    &place.pops[pop],
                    &place.pops[pop].kind,
                )
                .ok_or_else(|| {
                    missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                })?;
                if offer < minimum {
                    let held = crate::trade_data::held_job_counts(
                        place,
                        building_index,
                        pop,
                        &pool.job.id,
                    )?;
                    let held_total = held.men.checked_add(held.women).ok_or_else(|| {
                        missing_data("employment.jobs".into(), "held people overflow")
                    })?;
                    let entry = &mut place.buildings[building_index].employment[pop];
                    if held_total > 0 {
                        let split = entry.sex_jobs.get(&pool.job.id).ok_or_else(|| {
                            missing_data("employment.jobs".into(), "held job has no sex counts")
                        })?;
                        if held.men > split.men || held.women > split.women || held_total > count {
                            return Err(missing_data(
                                "employment.jobs".into(),
                                "held people exceed employment",
                            ));
                        }
                        entry.jobs.insert(pool.job.id.clone(), held_total);
                        entry.sex_jobs.insert(pool.job.id.clone(), held);
                    } else {
                        entry.jobs.remove(&pool.job.id);
                        entry.sex_jobs.remove(&pool.job.id);
                    }
                    entry.workers -= count - held_total;
                    place.pops[pop].employment[building_index] = entry.clone();
                }
            }
        }
    }
    let mut budgets = Vec::with_capacity(place.buildings.len());
    for building_index in 0..place.buildings.len() {
        let definition = rules
            .buildings
            .iter()
            .find(|kind| kind.id == place.buildings[building_index].kind)
            .ok_or_else(|| {
                missing_data("employment.jobs".to_owned(), "building definition missing")
            })?;
        let pools = building_job_pools(definition, &place.buildings[building_index])?;
        let building_budgets = pools
            .into_iter()
            .map(|pool| {
                let special = definition.id == "storehouse"
                    || pool.job.pop_types.iter().all(|kind| kind == "clergy");
                JobBudget {
                    id: pool.job.id,
                    remaining: if special { u64::MAX - 1 } else { u64::MAX },
                }
            })
            .collect();
        budgets.push(building_budgets);
    }
    Ok(budgets)
}

/// The most that a building may hire in one month.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn hiring_cap(open: u64, hire_pm: u16) -> Result<u64, DataError> {
    if open == 0 {
        return Ok(0);
    }
    let rate = u64::from(hire_pm);
    let scaled = open.checked_mul(rate).ok_or_else(|| {
        missing_data(
            "employment.hire_pm".to_owned(),
            "monthly hire count overflow",
        )
    })? / 1000;
    Ok(scaled.max(1))
}

#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn unemployed_workers(place: &PlaceState, pop_index: usize) -> Result<u64, DataError> {
    let pop = &place.pops[pop_index];
    let employed = pop.employment.iter().try_fold(0_u64, |sum, job| {
        sum.checked_add(job.workers)
            .ok_or_else(|| missing_data("employment".to_owned(), "employment total overflow"))
    })?;
    pop.workers
        .checked_sub(employed)
        .ok_or_else(|| missing_data("employment".to_owned(), "employed heads exceed pop workers"))
}

#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn assign_worker(
    place: &mut PlaceState,
    building_index: usize,
    pop_index: usize,
    count: u64,
) -> Result<(), DataError> {
    place.buildings[building_index].employment[pop_index].workers = place.buildings[building_index]
        .employment[pop_index]
        .workers
        .checked_add(count)
        .ok_or_else(|| missing_data("employment.workers".to_owned(), "worker count overflow"))?;
    place.pops[pop_index].employment[building_index].workers = place.pops[pop_index].employment
        [building_index]
        .workers
        .checked_add(count)
        .ok_or_else(|| missing_data("employment.workers".to_owned(), "worker count overflow"))?;
    Ok(())
}

/// Gives a pop so many places of one job in a building.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn assign_job(
    place: &mut PlaceState,
    building: usize,
    pop: usize,
    id: &str,
    count: u64,
) -> Result<(), DataError> {
    assign_worker(place, building, pop, count)?;
    let entry = &mut place.buildings[building].employment[pop];
    let old = entry.jobs.get(id).copied().unwrap_or(0);
    entry.jobs.insert(
        id.to_owned(),
        old.checked_add(count)
            .ok_or_else(|| missing_data("employment.jobs".to_owned(), "job count overflow"))?,
    );
    place.pops[pop].employment[building] = entry.clone();
    if count > 0 {
        place.buildings[building].abandoned = false;
        resolve_owner_shares(place, building)?;
    }
    Ok(())
}

#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn tag_moved_job(
    place: &mut PlaceState,
    building: usize,
    pop: usize,
    id: &str,
    count: u64,
) -> Result<(), DataError> {
    let entry = &mut place.buildings[building].employment[pop];
    let old = entry.jobs.get(id).copied().unwrap_or(0);
    entry.jobs.insert(
        id.to_owned(),
        old.checked_add(count)
            .ok_or_else(|| missing_data("employment.jobs".to_owned(), "job count overflow"))?,
    );
    place.pops[pop].employment[building] = entry.clone();
    if count > 0 {
        place.buildings[building].abandoned = false;
        resolve_owner_shares(place, building)?;
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "One job turn shares its budget and leave allowance across quitters and hires."
)]
#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn hire_offer_turn(
    rules: &Rules,
    place: &mut PlaceState,
    building: usize,
    job: &ProductionJob,
    offer: u64,
    mut open: u64,
    mut budget: u64,
    leave: &mut [u64],
) -> Result<(u64, u64), DataError> {
    for pop in 0..place.pops.len() {
        if open == 0 || budget == 0 {
            break;
        }
        if !job.pop_types.contains(&place.pops[pop].kind) {
            continue;
        }
        let minimum = wages::pop_minimum_wage(
            rules,
            &place.prices_milli,
            &place.pops[pop],
            &place.pops[pop].kind,
        )
        .ok_or_else(|| missing_data("wages.minimum".into(), "minimum wage cannot be computed"))?;
        if offer < minimum {
            continue;
        }
        let mut sources = Vec::new();
        for (source_index, source) in place.buildings.iter().enumerate() {
            if source_index == building {
                continue;
            }
            let def = rules
                .buildings
                .iter()
                .find(|item| item.id == source.kind)
                .ok_or_else(|| {
                    missing_data("employment.jobs".into(), "building definition missing")
                })?;
            if def.methods.is_empty() {
                continue;
            }
            for pool in building_job_pools(def, source)? {
                if pool.job.pop_types.iter().all(|kind| kind == "clergy") {
                    continue;
                }
                let count = source.employment[pop]
                    .jobs
                    .get(&pool.job.id)
                    .copied()
                    .unwrap_or(0);
                let old_offer = source.wage_offers.get(&pool.job.id).copied().unwrap_or(0);
                if count > 0
                    && u128::from(old_offer) * (1000 + u128::from(rules.quit_margin_pm))
                        < u128::from(offer) * 1000
                {
                    sources.push((old_offer, source_index, pool.job.id, count));
                }
            }
        }
        sources.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        for (_, source, id, count) in sources {
            let take = count
                .min(open)
                .min(budget)
                .min(leave.get(pop).copied().unwrap_or(0));
            if take == 0 {
                continue;
            }
            let entry = &mut place.buildings[source].employment[pop];
            let left = entry.jobs[&id] - take;
            if left == 0 {
                entry.jobs.remove(&id);
            } else {
                entry.jobs.insert(id, left);
            }
            entry.workers -= take;
            place.pops[pop].employment[source] = entry.clone();
            assign_job(place, building, pop, &job.id, take)?;
            leave[pop] -= take;
            open -= take;
            budget -= take;
        }
    }
    for kind in &job.pop_types {
        for pop in 0..place.pops.len() {
            if open == 0 || budget == 0 {
                break;
            }
            if place.pops[pop].kind != *kind {
                continue;
            }
            let minimum =
                wages::pop_minimum_wage(rules, &place.prices_milli, &place.pops[pop], kind)
                    .ok_or_else(|| {
                        missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                    })?;
            if offer < minimum {
                continue;
            }
            let take = unemployed_workers(place, pop)?.min(open).min(budget);
            if take > 0 {
                assign_job(place, building, pop, &job.id, take)?;
                open -= take;
                budget -= take;
            }
        }
    }
    Ok((open, budget))
}

#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn hire_special_turn(
    place: &mut PlaceState,
    building: usize,
    job: &ProductionJob,
    mut open: u64,
    mut budget: u64,
) -> Result<(u64, u64), DataError> {
    let storehouse = place.buildings[building].kind == "storehouse";
    let mut eligible = vec![false; place.pops.len()];
    if storehouse {
        for prior in 0..building {
            for (slot, share) in resolve_owner_shares(place, prior)?.into_iter().enumerate() {
                eligible[slot] |= share > 0;
            }
        }
    }
    let kinds = if storehouse {
        vec![String::new()]
    } else {
        job.pop_types.clone()
    };
    for kind in kinds {
        for (pop, owns) in eligible.iter().enumerate() {
            if open == 0 || budget == 0 {
                break;
            }
            if (storehouse && !owns) || (!storehouse && place.pops[pop].kind != kind) {
                continue;
            }
            let take = unemployed_workers(place, pop)?.min(open).min(budget);
            if take > 0 {
                assign_job(place, building, pop, &job.id, take)?;
                open -= take;
                budget -= take;
            }
        }
    }
    Ok((open, budget))
}

/// Fills the empty places of a place's buildings from its own pops.
///
/// # Errors
/// Returns an error for a job that no pop of the rules may hold.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn fill_local_hiring(rules: &Rules, place: &mut PlaceState) -> Result<(), DataError> {
    let budgets = fill_monthly_hiring(rules, place)?;
    move_open_positions_with_serial(
        rules,
        std::slice::from_mut(place),
        &mut 1,
        &BTreeMap::new(),
        &[budgets],
        &BTreeMap::new(),
    )?;
    Ok(())
}

/// How many workers of a job may leave it in a month.
///
/// # Errors
/// Returns an error if the number is too large.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn leave_allowance(workers: u64, away: u64, leave_pm: u16) -> Result<u64, DataError> {
    u64::try_from(u128::from(workers.saturating_sub(away)) * u128::from(leave_pm) / 1000)
        .map_err(|_| missing_data("employment.leave_pm".to_owned(), "leave budget exceeds u64"))
}

/// A household asked for its next local without work.
pub struct Idle<'a> {
    /// Its index among the pops of the place.
    pub pop: usize,
    /// Its kind.
    pub kind: &'a str,
    /// Its adults of the sex asked for who are free.
    pub free: u64,
    /// All its adults of that sex, those at work among them.
    pub adults: u64,
}

/// The household that gives the next local (CK-745): of the first kind in the order asked that has anybody free, the one with the
/// largest part of its adults free. Of equal parts the earlier gives.
pub fn most_idle<'a>(asked: impl Iterator<Item = Idle<'a>>) -> Option<usize> {
    let part = |one: &Idle<'_>, other: &Idle<'_>| u128::from(one.free) * u128::from(other.adults);
    asked
        .filter(|row| row.free > 0)
        .reduce(|best, row| {
            if row.kind == best.kind && part(&row, &best) > part(&best, &row) {
                row
            } else {
                best
            }
        })
        .map(|row| row.pop)
}
