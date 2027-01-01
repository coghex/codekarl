//! Building hold splits, building debits, worked pay, and daily crew attendance sampling.

use super::{JobDays, PresentCrews};

/// The stock a transaction is entitled to draw under CK-519 §8.1–2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawSource {
    /// Ordinary outflows use unlocked old stock, then unlocked make.
    Ordinary,
    /// A creditor's wage uses unlocked make, then unlocked old stock.
    Creditor,
    /// An owner's wage may use only unlocked make.
    Owner,
}

/// Route newly produced units into their own building and mark only those that fit as make.
///
/// Returns the overflow, which remains available for the normal routing order.
///
/// # Errors
/// Returns an error for invalid saved stock, an unknown good or overflowing balances.
pub fn receive_own_make(
    rules: &crate::Rules,
    building: &mut crate::BuildingState,
    good: usize,
    offered: u64,
) -> Result<u64, crate::DataError> {
    crate::receive_own_make_with_caps(rules, building, good, offered, &crate::LiveCaps)
}

/// The old-stock and month-make portions fixed when an estate locks one good.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HoldSplit {
    /// Locked units that were old stock at the time of the hold.
    pub old: u64,
    /// Locked units that were this month's make at the time of the hold.
    pub made: u64,
}

/// Allocate a new hold from unlocked old stock first, then unlocked make.
#[must_use]
pub fn split_hold(
    stock: u64,
    made: u64,
    locked_old: u64,
    locked_make: u64,
    amount: u64,
) -> Option<HoldSplit> {
    let free_old = stock.checked_sub(made)?.checked_sub(locked_old)?;
    let free_make = made.checked_sub(locked_make)?;
    let old = amount.min(free_old);
    let made = amount.checked_sub(old)?;
    (made <= free_make).then_some(HoldSplit { old, made })
}

/// Debit a named hold's own old units first, returning its remaining split and make taken.
#[must_use]
pub fn debit_hold(hold: HoldSplit, amount: u64) -> Option<(HoldSplit, u64)> {
    let old = amount.min(hold.old);
    let made = amount.checked_sub(old)?;
    Some((
        HoldSplit {
            old: hold.old - old,
            made: hold.made.checked_sub(made)?,
        },
        made,
    ))
}

/// Share surviving locked units across holds in creation order; each hold loses old units first.
/// Returns `None` without mutation if the survivor count or the saved splits are invalid.
pub fn retain_locked(holds: &mut [HoldSplit], survivors: u64) -> Option<()> {
    let weights = holds
        .iter()
        .map(|hold| hold.old.checked_add(hold.made))
        .collect::<Option<Vec<_>>>()?;
    let total = weights
        .iter()
        .try_fold(0_u64, |sum, &weight| sum.checked_add(weight))?;
    if survivors > total {
        return None;
    }
    let shares = crate::largest_remainder(survivors, &weights).ok()?;
    let next = holds
        .iter()
        .zip(weights)
        .zip(shares)
        .map(|((&hold, old_total), keep)| {
            debit_hold(hold, old_total.checked_sub(keep)?).map(|(remaining, _)| remaining)
        })
        .collect::<Option<Vec<_>>>()?;
    holds.copy_from_slice(&next);
    Some(())
}

/// Remove unlocked stock in the source's order, returning `(remaining_stock, remaining_make)`.
///
/// The supplied locks are the saved old and make portions of every estate hold.
/// Returns `None` if the balances are inconsistent or the requested draw is unavailable.
#[must_use]
pub fn draw_unlocked(
    stock: u64,
    made: u64,
    locked_old: u64,
    locked_make: u64,
    requested: u64,
    source: DrawSource,
) -> Option<(u64, u64)> {
    let old = stock.checked_sub(made)?;
    let free_old = old.checked_sub(locked_old)?;
    let free_make = made.checked_sub(locked_make)?;
    let make_taken = match source {
        DrawSource::Ordinary => requested.saturating_sub(free_old),
        DrawSource::Creditor => requested.min(free_make),
        DrawSource::Owner => requested,
    };
    if make_taken > free_make || requested.checked_sub(make_taken)? > free_old {
        return None;
    }
    Some((stock.checked_sub(requested)?, made.checked_sub(make_taken)?))
}

/// Debit a building's stock and saved make together, observing its holds, the workers' part of the food among them. What is taken from under
/// that part is gone from its count (CK-796).
/// A storehouse draw uses its communal account; private accounts are separate.
/// Returns `None` without mutation if the balances or requested draw are invalid.
pub fn debit_building(
    building: &mut crate::BuildingState,
    good: usize,
    amount: u64,
    locked: HoldSplit,
    source: DrawSource,
) -> Option<()> {
    let id = u32::try_from(good).ok()?;
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or_else(
            || building.stock.get(good),
            |accounts| accounts.communal.get(good),
        )
        .copied()?;
    let made = building.monthly_make.get(&id).copied().unwrap_or(0);
    let (remaining, remaining_make) =
        draw_unlocked(physical, made, locked.old, locked.made, amount, source)?;
    let stock = building.stock.get(good)?.checked_sub(amount)?;
    if let Some(accounts) = &mut building.storehouse_accounts {
        *accounts.communal.get_mut(good)? = remaining;
    }
    building.stock[good] = stock;
    let holds = locked.old.checked_add(locked.made)?;
    let before_part = holds.saturating_sub(building.workers_part.counts(id));
    let free = remaining.saturating_sub(before_part);
    building.workers_part.clip(id, free);
    if remaining_make == 0 {
        building.monthly_make.remove(&id);
    } else {
        building.monthly_make.insert(id, remaining_make);
    }
    Some(())
}

/// Open units from a physical recipe reservation, preserving its old/make
/// split even if other stock arrived since the reservation was made. Returns
/// the unspent reservation, without changing either input on failure.
#[must_use]
pub fn debit_reserved_building(
    building: &mut crate::BuildingState,
    good: usize,
    amount: u64,
    estate: HoldSplit,
    reservation: HoldSplit,
) -> Option<HoldSplit> {
    let id = u32::try_from(good).ok()?;
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or_else(
            || building.stock.get(good),
            |accounts| accounts.communal.get(good),
        )
        .copied()?;
    let make = building.monthly_make.get(&id).copied().unwrap_or(0);
    let old = physical.checked_sub(make)?;
    old.checked_sub(estate.old.checked_add(reservation.old)?)?;
    make.checked_sub(estate.made.checked_add(reservation.made)?)?;
    let (remaining_hold, make_debit) = debit_hold(reservation, amount)?;
    let remaining = physical.checked_sub(amount)?;
    let remaining_make = make.checked_sub(make_debit)?;
    let total_stock = building.stock.get(good)?.checked_sub(amount)?;
    if let Some(accounts) = &mut building.storehouse_accounts {
        *accounts.communal.get_mut(good)? = remaining;
    }
    building.stock[good] = total_stock;
    // The building's own work takes from the workers' part and from the rest as they stand to each other (CK-796).
    let free = physical.checked_sub(estate.old.checked_add(estate.made)?)?;
    building.workers_part.worked(id, amount, free)?;
    if remaining_make == 0 {
        building.monthly_make.remove(&id);
    } else {
        building.monthly_make.insert(id, remaining_make);
    }
    Some(remaining_hold)
}

/// Calculate a pop's payday claim from its saved effective days and committed job offers.
pub(crate) fn worked_pay(
    worked: &JobDays,
    offers: &std::collections::BTreeMap<String, u64>,
    building: usize,
    pop: usize,
    month_days: u64,
) -> Option<u64> {
    let building = u32::try_from(building).ok()?;
    let pop = u32::try_from(pop).ok()?;
    let jobs = worked
        .range((building, pop, String::new())..)
        .take_while(|((b, p, _), _)| *b == building && *p == pop)
        .map(|((_, _, job), &days)| (offers.get(job).copied().unwrap_or(0), days))
        .collect::<Vec<_>>();
    crate::wages::monthly_effective_earnings(&jobs, month_days)
}

/// Save this morning's effective work for each building, pop and job.
/// The closing payday has already run; on the first this opens a new month.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn sample_attendance(
    place: &mut crate::PlaceState,
    first: bool,
) -> Result<JobDays, crate::DataError> {
    sample_attendance_crews(place, first).map(|(today, _)| today)
}

/// `sample_attendance` with the morning's present crew by sex (CK-459 §2.4).
///
/// # Errors
/// Returns an error for inconsistent employment or jobs.
#[expect(
    clippy::too_many_lines,
    reason = "One morning pass samples days, wages and the present crew together"
)]
pub fn sample_attendance_crews(
    place: &mut crate::PlaceState,
    first: bool,
) -> Result<(JobDays, PresentCrews), crate::DataError> {
    use std::collections::BTreeMap;

    let fail = || {
        crate::missing_data(
            "production.attendance".into(),
            "invalid or overflowing attendance",
        )
    };
    let mut away = BTreeMap::<(u32, u32, String), u64>::new();
    let mut away_women = BTreeMap::<(u32, u32, String), u64>::new();
    let mut add = |pop: u32, rows: &[crate::away::AwayRow]| -> Result<(), crate::DataError> {
        for row in rows {
            if let (Some(building), Some(job)) = (row.building, &row.job) {
                let count = row.count.checked_sub(row.flagged).ok_or_else(fail)?;
                let total = away.entry((building, pop, job.clone())).or_default();
                *total = total.checked_add(count).ok_or_else(fail)?;
                if row.sex == crate::population::Sex::Woman {
                    let total = away_women.entry((building, pop, job.clone())).or_default();
                    *total = total.checked_add(count).ok_or_else(fail)?;
                }
            }
        }
        Ok(())
    };
    for hands in place.trade.jobs.iter().filter_map(|job| job.hands.as_ref()) {
        add(hands.pop, &hands.rows)?;
    }
    for group in place.trade.expeditions.iter().flat_map(|trip| &trip.groups) {
        add(group.pop, &group.rows)?;
    }
    let mut worked = if first {
        BTreeMap::new()
    } else {
        place.trade.worked_days_millionths.clone()
    };
    let mut today = BTreeMap::new();
    let mut crews = PresentCrews::new();
    let mut labour_sync = Vec::<(usize, usize)>::new();
    for building_index in 0..place.buildings.len() {
        let building_id = u32::try_from(building_index).map_err(|_| fail())?;
        let pop_count = place.buildings[building_index].employment.len();
        for pop_index in 0..pop_count {
            let pop = place.pops.get(pop_index).ok_or_else(fail)?;
            let effective = 1_000_000_u64
                .checked_sub(u64::from(pop.consumption.sick_share_millionths))
                .ok_or_else(fail)?;
            let pop_id = u32::try_from(pop_index).map_err(|_| fail())?;
            let building = &mut place.buildings[building_index];
            let employment = &mut building.employment[pop_index];
            let mut labour_changed = false;
            let job_counts: Vec<(String, u64)> = employment
                .jobs
                .iter()
                .map(|(job, &workers)| (job.clone(), workers))
                .collect();
            for (job, workers) in job_counts {
                let key = (building_id, pop_id, job.clone());
                let absent = away.get(&key).copied().unwrap_or(0);
                let present = workers.checked_sub(absent).ok_or_else(fail)?;
                let mut active_labour = 0_u64;
                let mut inactive_labour = 0_u64;
                let mut inactive_women = 0_u64;
                if let Some(shifts) = employment.labour.get_mut(&job) {
                    for shift in shifts.iter_mut() {
                        if shift.remaining_days > 0 {
                            active_labour =
                                active_labour.checked_add(shift.count).ok_or_else(fail)?;
                            shift.remaining_days -= 1;
                            labour_changed = true;
                        } else {
                            inactive_labour =
                                inactive_labour.checked_add(shift.count).ok_or_else(fail)?;
                            if shift.sex == crate::population::Sex::Woman {
                                inactive_women =
                                    inactive_women.checked_add(shift.count).ok_or_else(fail)?;
                            }
                        }
                    }
                }
                let total_labour = active_labour
                    .checked_add(inactive_labour)
                    .ok_or_else(fail)?;
                let paid_present = present.checked_sub(total_labour).ok_or_else(fail)?;
                let active_present = paid_present.checked_add(active_labour).ok_or_else(fail)?;
                // A held crew that does not add up to the job's workers is read at the held crew.
                if let Some(held) = employment.sex_jobs.get(&job) {
                    let crew = held
                        .women
                        .checked_sub(away_women.get(&key).copied().unwrap_or(0))
                        .and_then(|women| women.checked_sub(inactive_women))
                        .and_then(|women| Some([active_present.checked_sub(women)?, women]));
                    if let Some(crew) = crew {
                        crews.insert(key.clone(), crew);
                    }
                }
                let today_days = active_present.checked_mul(effective).ok_or_else(fail)?;
                if today_days > 0 {
                    today.insert(key.clone(), today_days);
                }
                let paid_days = paid_present.checked_mul(effective).ok_or_else(fail)?;
                if paid_days > 0 {
                    let total = worked.entry(key).or_default();
                    *total = total.checked_add(paid_days).ok_or_else(fail)?;
                }
                if active_labour > 0 {
                    let entry = building.labour_days.entry(job).or_default();
                    *entry = entry.checked_add(active_labour).ok_or_else(fail)?;
                }
            }
            if labour_changed {
                labour_sync.push((building_index, pop_index));
            }
        }
    }
    for (building_index, pop_index) in labour_sync {
        let mirrored = place.buildings[building_index].employment[pop_index].clone();
        place.pops[pop_index].employment[building_index] = mirrored;
    }
    place.trade.worked_days_millionths = worked;
    Ok((today, crews))
}
