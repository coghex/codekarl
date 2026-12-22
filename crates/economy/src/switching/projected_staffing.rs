//! Projected employment, crew strength and staffing factors.

use super::{
    Big, BuildingState, BuildingType, DataError, ExactRatio, Fraction, Method, PlaceState,
    PopState, Rules, building_job_pools, manager_factor, missing_data, pool_staffing,
};

#[cfg(test)]
use super::trim_jobs;

pub(super) fn definition<'a>(
    rules: &'a Rules,
    building: &BuildingState,
) -> Result<&'a BuildingType, DataError> {
    rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data(format!("buildings.{}", building.kind), "definition missing"))
}

pub(super) fn staffing(
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
) -> Result<(u64, u64, u64), DataError> {
    let positions = crate::working_method_levels(building)?
        .into_iter()
        .map(u64::from)
        .sum();
    let workers = building
        .employment
        .iter()
        .try_fold(0_u64, |sum, entry| sum.checked_add(entry.workers))
        .ok_or_else(|| missing_data("employment".into(), "worker count overflow"))?;
    let efficiency = manager_factor(def, building, &vec![0; place.pops.len()], 1)?;
    Ok((workers, positions, efficiency))
}

pub(super) fn amount(n: &[u128], d: &[u128]) -> Fraction {
    // Guard zero denominator factors before any zero-numerator shortcut.
    assert!(!d.contains(&0), "zero denominator");
    if n.contains(&0) {
        return Fraction::integer(0);
    }
    let mut num = 1_u128;
    let mut den = 1_u128;
    let mut fits = true;
    for &factor in n {
        if let Some(next) = num.checked_mul(factor) {
            num = next;
        } else {
            fits = false;
            break;
        }
    }
    if fits {
        for &factor in d {
            if let Some(next) = den.checked_mul(factor) {
                den = next;
            } else {
                fits = false;
                break;
            }
        }
    }
    if fits {
        Fraction::ratio(num, den)
    } else {
        Fraction::new(crate::bigint::product(n), crate::bigint::product(d))
    }
}

#[cfg(test)]
pub(super) fn forecast_staffing(
    def: &BuildingType,
    building: &BuildingState,
    method: &Method,
    good: &str,
    levels: &[u32],
) -> Result<(u64, u64), DataError> {
    let current = building_job_pools(def, &crate::working_method_levels(building)?)?;
    let future = building_job_pools(def, levels)?;
    let staffed = pool_staffing(
        &current,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?;
    if let Some(id) = method.made_by.get(good) {
        if let Some(target) = future.iter().find(|pool| pool.job.id == *id)
            && let Some(index) = current.iter().position(|pool| pool.job.id == *id)
        {
            return Ok((staffed[index].min(target.places), target.places));
        }
    } else {
        let capacity = future
            .iter()
            .filter(|pool| !pool.job.manager)
            .try_fold(0_u64, |sum, pool| sum.checked_add(pool.places))
            .ok_or_else(|| missing_data("look.jobs".into(), "capacity overflow"))?;
        let filled = current
            .iter()
            .zip(&staffed)
            .filter(|(pool, _)| !pool.job.manager)
            .try_fold(0_u64, |sum, (_, count)| sum.checked_add(*count))
            .ok_or_else(|| missing_data("look.jobs".into(), "staffing overflow"))?;
        return Ok((filled.min(capacity), capacity));
    }
    let ordinary = current
        .iter()
        .zip(&staffed)
        .filter(|(pool, _)| !pool.job.manager)
        .try_fold((0_u64, 0_u64), |(filled, places), (pool, count)| {
            Some((
                filled.checked_add(*count)?,
                places.checked_add(pool.places)?,
            ))
        })
        .ok_or_else(|| missing_data("look.jobs".into(), "staffing overflow"))?;
    Ok(ordinary)
}

/// A pool's output factor as an exact fraction; one for a factor that does not fit.
pub(super) fn scale_fraction(scale: &ExactRatio) -> Fraction {
    match scale.unsigned_parts() {
        Some((numerator, denominator)) => Fraction::ratio(numerator, denominator),
        _ => Fraction::integer(1),
    }
}

/// [`forecast_staffing`] with each existing crew counted at its own cells' output factor (CK-459 §2.4): `scales` holds one
/// factor per pool of the building's current levels. A job nobody holds yet is not here, so a hire counts at one.
pub(super) fn forecast_staffing_crew(
    def: &BuildingType,
    building: &BuildingState,
    method: &Method,
    good: &str,
    levels: &[u32],
    scales: &[ExactRatio],
) -> Result<(Fraction, u64), DataError> {
    let current = building_job_pools(def, &crate::working_method_levels(building)?)?;
    let future = building_job_pools(def, levels)?;
    let staffed = pool_staffing(
        &current,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?;
    let crew = |index: usize, count: u64| {
        Fraction::integer(u128::from(count)).mul(
            &scales
                .get(index)
                .map_or_else(|| Fraction::integer(1), scale_fraction),
        )
    };
    if let Some(id) = method.made_by.get(good) {
        if let Some(target) = future.iter().find(|pool| pool.job.id == *id)
            && let Some(index) = current.iter().position(|pool| pool.job.id == *id)
        {
            return Ok((
                crew(index, staffed[index].min(target.places)),
                target.places,
            ));
        }
    } else {
        let capacity = future
            .iter()
            .filter(|pool| !pool.job.manager)
            .try_fold(0_u64, |sum, pool| sum.checked_add(pool.places))
            .ok_or_else(|| missing_data("look.jobs".into(), "capacity overflow"))?;
        let mut filled = 0_u64;
        let mut workers = Fraction::integer(0);
        for (index, (pool, &count)) in current.iter().zip(&staffed).enumerate() {
            if pool.job.manager {
                continue;
            }
            filled = filled
                .checked_add(count)
                .ok_or_else(|| missing_data("look.jobs".into(), "staffing overflow"))?;
            workers = workers.add(&crew(index, count));
        }
        if filled > capacity {
            workers = workers.mul(&Fraction::ratio(u128::from(capacity), u128::from(filled)));
        }
        return Ok((workers, capacity));
    }
    let mut places = 0_u64;
    let mut workers = Fraction::integer(0);
    for (index, (pool, &count)) in current.iter().zip(&staffed).enumerate() {
        if pool.job.manager {
            continue;
        }
        places = places
            .checked_add(pool.places)
            .ok_or_else(|| missing_data("look.jobs".into(), "staffing overflow"))?;
        workers = workers.add(&crew(index, count));
    }
    Ok((workers, places))
}

// Forecast only hires into jobs new to the building; transfers themselves are exact.
#[cfg(test)]
pub(super) fn projected_staffing(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    levels: &[u32],
) -> Result<(Vec<crate::JobPool>, Vec<Fraction>, Fraction), DataError> {
    let mut before = building.clone();
    before.method_levels.resize(def.methods.len(), 0);
    let mut exact = before.clone();
    exact.method_levels = levels.to_vec();
    exact.method_levels.resize(def.methods.len(), 0);
    let mut pops = place.pops.clone();
    trim_jobs(rules, &place.prices_milli, &mut pops, &mut exact, def, 0)?;
    projected_staffing_candidate(rules, place, &before, def, &exact)
}

pub(super) fn projected_staffing_candidate(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    exact: &BuildingState,
) -> Result<(Vec<crate::JobPool>, Vec<Fraction>, Fraction), DataError> {
    projected_staffing_with(rules, place, building, def, exact, true)
}

/// [`projected_staffing_candidate`] at the nominal days: upkeep, wages and the manager factor keep them (CK-459 §2.4).
pub(super) fn projected_staffing_nominal(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    exact: &BuildingState,
) -> Result<Vec<Fraction>, DataError> {
    projected_staffing_with(rules, place, building, def, exact, false)
        .map(|(_, staffed, _)| staffed)
}

#[expect(
    clippy::too_many_lines,
    reason = "Forecast values every transferred and hired worker in one pass"
)]
fn projected_staffing_with(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    exact: &BuildingState,
    by_strength: bool,
) -> Result<(Vec<crate::JobPool>, Vec<Fraction>, Fraction), DataError> {
    let before = building_job_pools(def, &crate::working_method_levels(building)?)?;
    let current = pool_staffing(
        &before,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?;
    let (filled, places) = before
        .iter()
        .zip(&current)
        .filter(|(p, _)| !p.job.manager)
        .try_fold((0_u64, 0_u64), |(f, p), (pool, count)| {
            Some((f.checked_add(*count)?, p.checked_add(pool.places)?))
        })
        .ok_or_else(|| missing_data("look.jobs".into(), "staffing overflow"))?;
    let levels = crate::working_method_levels(exact)?;
    let pools = building_job_pools(def, &levels)?;
    let counts = pool_staffing(
        &pools,
        &exact.employment,
        &vec![0; exact.employment.len()],
        1,
    )?;
    // A heavy job's existing or transferred workers count at their own cells' strength factor, a worker not yet hired at one
    // (CK-459 §2.4); a manager pool keeps its nominal count.
    let scales = if by_strength {
        crate::body::production_factors_for(rules, &place.pops, exact, &pools, None)
            .ok_or_else(|| missing_data("look.jobs".into(), "strength factor overflow"))?
    } else {
        vec![ExactRatio::ONE; pools.len()]
    };
    let mut forecast = pools
        .iter()
        .zip(&counts)
        .zip(&scales)
        .map(|((pool, &count), scale)| {
            let actual = if pool.job.manager || scale == &ExactRatio::ONE {
                Fraction::integer(u128::from(count))
            } else {
                match scale.unsigned_parts() {
                    Some((numerator, denominator)) => {
                        Fraction::ratio(u128::from(count) * numerator, denominator)
                    }
                    _ => Fraction::integer(u128::from(count)),
                }
            };
            if places > 0 && !before.iter().any(|old| old.job.id == pool.job.id) {
                actual.add(&Fraction::ratio(
                    u128::from(pool.places - count) * u128::from(filled),
                    u128::from(places),
                ))
            } else {
                actual
            }
        })
        .collect::<Vec<_>>();
    if places == 0 {
        let mut unemployed = place
            .pops
            .iter()
            .enumerate()
            .map(|(index, pop)| {
                let all = pop
                    .employment
                    .iter()
                    .fold(0_u64, |sum, entry| sum.saturating_add(entry.workers));
                let old = building
                    .employment
                    .get(index)
                    .map_or(0, |entry| entry.workers);
                let after = exact.employment.get(index).map_or(0, |entry| entry.workers);
                pop.workers
                    .saturating_sub(all.saturating_sub(old).saturating_add(after))
            })
            .collect::<Vec<_>>();
        for (index, pool) in pools.iter().enumerate() {
            let mut open = pool.places.saturating_sub(counts[index]);
            for kind in &pool.job.pop_types {
                for (pop_index, pop) in place.pops.iter().enumerate() {
                    if &pop.kind == kind {
                        let take = open.min(unemployed[pop_index]);
                        unemployed[pop_index] -= take;
                        open -= take;
                        forecast[index] = forecast[index].add(&Fraction::integer(u128::from(take)));
                    }
                }
            }
        }
    }
    let managers = pools
        .iter()
        .zip(&forecast)
        .filter(|(pool, _)| pool.job.manager)
        .fold(Fraction::integer(0), |sum, (_, count)| sum.add(count));
    let total_levels = levels
        .iter()
        .zip(&def.methods)
        .filter(|(_, method)| method.jobs.iter().any(|job| job.manager))
        .map(|(&count, _)| u64::from(count))
        .sum::<u64>();
    let factor = if pools.iter().any(|pool| pool.job.manager) && total_levels > 0 {
        let missing = Fraction::integer(u128::from(total_levels)).saturating_sub(&managers);
        let penalty = missing.mul(&Fraction::ratio(
            u128::from(def.penalty_pm),
            u128::from(total_levels),
        ));
        let rounded = penalty.numerator.divmod(&penalty.denominator).0;
        Fraction::integer(1000).saturating_sub(&Fraction::new(rounded, Big::new(1)))
    } else {
        Fraction::integer(1000)
    };
    Ok((pools, forecast, factor))
}

/// The staffing of each pool of `building` that its production reads (CK-459 §2.4): the held crew at its own cells' output
/// factor, and with `fill` every open place at one (an estimated hire), as an offer values a full pool.
pub(super) fn crew_production_staffing(
    rules: &Rules,
    pops: &[PopState],
    building: &BuildingState,
    pools: &[crate::JobPool],
    fill: bool,
) -> Result<Vec<ExactRatio>, DataError> {
    use ExactRatio;
    let scales = crate::body::production_factors_for(rules, pops, building, pools, None)
        .ok_or_else(|| missing_data("look.jobs".into(), "strength factor overflow"))?;
    let counts = pool_staffing(
        pools,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?;
    Ok(pools
        .iter()
        .zip(&counts)
        .zip(&scales)
        .map(|((pool, &count), scale)| {
            let held = ExactRatio::from(count) * scale;
            if fill {
                held + ExactRatio::from_integer(pool.places.saturating_sub(count).into())
            } else {
                held
            }
        })
        .collect())
}
