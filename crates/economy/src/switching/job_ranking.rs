//! Job forecasts, trimming and ranking before worker settlement.

use super::{
    BuildingState, BuildingType, DataError, ExactRatio, Fraction, Ordering, PlaceState, PopState,
    Rules, SignedFraction, building_job_pools, give, missing_data, monthly_level_profit,
};

#[cfg(test)]
pub(super) fn trim_jobs(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    definition: &BuildingType,
    building_index: usize,
) -> Result<(), DataError> {
    let owned = crate::building_owners(pops, std::slice::from_ref(building), 0)?;
    let pools = building_job_pools(definition, &building.method_levels)?;
    if building.employment.len() != pops.len() {
        return Err(missing_data(
            "employment.jobs".into(),
            "employment dimensions do not match",
        ));
    }
    let mut released = vec![0_u64; pops.len()];
    let ids = building
        .employment
        .iter()
        .flat_map(|entry| entry.jobs.keys().cloned())
        .collect::<std::collections::BTreeSet<_>>();
    for id in ids {
        let counts = building
            .employment
            .iter()
            .map(|entry| entry.jobs.get(&id).copied().unwrap_or(0))
            .collect::<Vec<_>>();
        let total = counts
            .iter()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "job worker total overflow"))?;
        let places = pools
            .iter()
            .find(|pool| pool.job.id == id)
            .map_or(0, |pool| pool.places);
        let excess = give(total.saturating_sub(places), &counts)?;
        for (i, entry) in building.employment.iter_mut().enumerate() {
            let labour_released = drop_labour_for_job(entry, &id, excess[i]);
            released[i] = released[i]
                .checked_add(excess[i] - labour_released)
                .ok_or_else(|| missing_data("employment.jobs".into(), "release overflow"))?;
            let remaining = counts[i] - excess[i];
            if remaining == 0 {
                entry.jobs.remove(&id);
                entry.labour.remove(&id);
            } else {
                entry.jobs.insert(id.clone(), remaining);
            }
        }
    }
    for pool in &pools {
        let occupied = building
            .employment
            .iter()
            .map(|entry| entry.jobs.get(&pool.job.id).copied().unwrap_or(0))
            .try_fold(0_u64, u64::checked_add)
            .ok_or_else(|| missing_data("employment.jobs".into(), "job worker total overflow"))?;
        let eligible = released
            .iter()
            .zip(pops.iter())
            .zip(&owned)
            .map(|((&count, pop), &owner)| {
                let minimum = crate::wages::pop_minimum_wage(rules, prices, pop, &pop.kind)
                    .ok_or_else(|| {
                        missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                    })?;
                let offer = building.wage_offers.get(&pool.job.id).copied().unwrap_or(0);
                Ok(
                    if pool.job.pop_types.contains(&pop.kind) && (owner || offer >= minimum) {
                        count
                    } else {
                        0
                    },
                )
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let awards = give(pool.places.saturating_sub(occupied), &eligible)?;
        for (i, award) in awards.into_iter().enumerate() {
            if award > 0 {
                *building.employment[i]
                    .jobs
                    .entry(pool.job.id.clone())
                    .or_default() += award;
                released[i] -= award;
            }
        }
    }
    for (pop, entry) in pops.iter_mut().zip(&mut building.employment) {
        entry
            .jobs
            .retain(|id, _| pools.iter().any(|pool| pool.job.id == *id));
        entry.workers = entry
            .jobs
            .values()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "worker count overflow"))?;
        pop.employment[building_index] = entry.clone();
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "The rank pass uses the same frozen decision inputs for every job."
)]
pub(super) fn ranked_jobs(
    rules: &Rules,
    pops: &[PopState],
    prices: &[u64],
    building: &BuildingState,
    def: &BuildingType,
    owners: &[u64],
    month: u8,
    month_days: u64,
    quality: &crate::FarmlandQuality,
    forecast: Option<&[ExactRatio]>,
    waters: &crate::PlaceWaters,
) -> Result<Vec<String>, DataError> {
    let levels = crate::working_method_levels(building)?;
    let pools = building_job_pools(def, &levels)?;
    let recipe_values = if let Some(forecast) = forecast {
        forecast.to_vec()
    } else {
        crate::recipe::monthly_recipe_values(rules, def, building, month, month_days, prices)?
    };
    if recipe_values.len() != building.level_records.len() {
        return Err(missing_data(
            "recipe.forecast".into(),
            "record dimensions do not match",
        ));
    }
    let mut ranked = Vec::new();
    for (order, pool) in pools.iter().enumerate() {
        let mut best: Option<SignedFraction> = None;
        for (index, record) in building
            .level_records
            .iter()
            .enumerate()
            .filter(|(_, record)| !record.paused)
        {
            let method = def
                .methods
                .get(record.method as usize)
                .ok_or_else(|| missing_data("pause.method".into(), "unknown method"))?;
            if !method.jobs.iter().any(|job| job.id == pool.job.id) {
                continue;
            }
            let weight = method
                .jobs
                .iter()
                .map(|job| u128::from(job.places) * u128::from(job.wage_weight_pm))
                .sum::<u128>();
            if weight == 0 {
                continue;
            }
            let profit = monthly_level_profit(
                rules, pops, prices, building, def, record, owners, month, quality, waters,
            )?
            .add(&SignedFraction::from_rational(&recipe_values[index]));
            let per_place = SignedFraction {
                negative: profit.negative,
                magnitude: profit.magnitude.mul(&Fraction::ratio(1000, weight)),
            };
            if best
                .as_ref()
                .is_none_or(|old| per_place.cmp(old) == Ordering::Greater)
            {
                best = Some(per_place);
            }
        }
        ranked.push((pool.job.manager, order, pool.job.id.clone(), best));
    }
    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| match (&a.3, &b.3) {
                (Some(left), Some(right)) => right.cmp(left),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            })
            .then_with(|| a.1.cmp(&b.1))
    });
    Ok(ranked.into_iter().map(|(_, _, id, _)| id).collect())
}

#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "Tests supply the same frozen transfer inputs as production."
)]
pub(super) fn trim_and_rank_jobs(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    definition: &BuildingType,
    building_index: usize,
    month: u8,
    quality: &crate::FarmlandQuality,
) -> Result<(), DataError> {
    let days = ck_sim::days_in_month(1, month)
        .map_err(|error| missing_data("employment.month".into(), &error.to_string()))?;
    trim_and_rank_jobs_for_days(
        rules,
        prices,
        pops,
        buildings,
        definition,
        building_index,
        month,
        u64::from(days),
        quality,
        None,
        &crate::PlaceWaters::default(),
    )
}

/// A copy of the buildings before a storehouse, whose owners are found by resolving them; empty for any other kind, which reads
/// only itself.
fn earlier_buildings(buildings: &[BuildingState], building_index: usize) -> Vec<BuildingState> {
    match buildings.get(building_index) {
        Some(building) if building.kind == "storehouse" => buildings[..building_index].to_vec(),
        _ => Vec::new(),
    }
}

fn put_back(buildings: &mut [BuildingState], earlier: Vec<BuildingState>) {
    for (building, saved) in buildings.iter_mut().zip(earlier) {
        *building = saved;
    }
}

/// `resolve_owner_shares_for` in the building's place, changing no other building.
pub(super) fn resolve_alone(
    pops: &[PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
) -> Result<Vec<u64>, DataError> {
    let earlier = earlier_buildings(buildings, building_index);
    let owners = crate::resolve_owner_shares_for(pops, buildings, building_index);
    put_back(buildings, earlier);
    owners
}

/// `resolve_owner_shares`, by which the owners' own wage claims in the building lapse, changing no other building.
pub(super) fn resolve_alone_in_place(
    place: &mut PlaceState,
    building_index: usize,
) -> Result<Vec<u64>, DataError> {
    let earlier = earlier_buildings(&place.buildings, building_index);
    let owners = crate::resolve_owner_shares(place, building_index);
    put_back(&mut place.buildings, earlier);
    owners
}

/// The owners by whom a building's jobs are ranked while its workers are between jobs. Nothing is changed: a farm must not be
/// abandoned before its released workers have had a chance to take the new jobs.
pub(super) fn ranking_owners(
    pops: &[PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
) -> Result<Vec<u64>, DataError> {
    let saved = buildings[building_index].clone();
    let owners = resolve_alone(pops, buildings, building_index);
    buildings[building_index] = saved;
    owners
}

/// Drop up to `max_drop` harvest-labour workers from `entry.labour[job]`, returning how many were
/// released straight to the client's free pool (excluded from in-building job re-offers).
fn drop_labour_for_job(entry: &mut crate::Employment, job: &str, max_drop: u64) -> u64 {
    let mut released = 0_u64;
    let mut drop = max_drop;
    if drop > 0
        && let Some(shifts) = entry.labour.get_mut(job)
    {
        let mut idx = shifts.len();
        while idx > 0 && drop > 0 {
            idx -= 1;
            let take = shifts[idx].count.min(drop);
            shifts[idx].count -= take;
            drop -= take;
            released += take;
            if shifts[idx].count == 0 {
                shifts.remove(idx);
            }
        }
        if shifts.is_empty() {
            entry.labour.remove(job);
        }
    }
    released
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "One transfer releases excess, freezes ranks and places the released workers."
)]
pub(super) fn trim_and_rank_jobs_for_days(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    definition: &BuildingType,
    building_index: usize,
    month: u8,
    month_days: u64,
    quality: &crate::FarmlandQuality,
    forecast: Option<&[ExactRatio]>,
    waters: &crate::PlaceWaters,
) -> Result<(), DataError> {
    // Read before anybody is freed: a freed worker of a household that owned the building takes a job whatever it pays (CK-700).
    let owned = crate::building_owners(pops, buildings, building_index)?;
    let building = &mut buildings[building_index];
    let mut pools = building_job_pools(definition, &crate::working_method_levels(building)?)?;
    if building.employment.len() != pops.len() {
        return Err(missing_data(
            "employment.jobs".into(),
            "employment dimensions do not match",
        ));
    }
    let mut released = vec![0_u64; pops.len()];
    let ids = building
        .employment
        .iter()
        .flat_map(|entry| entry.jobs.keys().cloned())
        .collect::<std::collections::BTreeSet<_>>();
    for id in ids {
        let counts = building
            .employment
            .iter()
            .map(|entry| entry.jobs.get(&id).copied().unwrap_or(0))
            .collect::<Vec<_>>();
        let total = counts
            .iter()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "job worker total overflow"))?;
        let places = pools
            .iter()
            .find(|pool| pool.job.id == id)
            .map_or(0, |pool| pool.places);
        let excess = give(total.saturating_sub(places), &counts)?;
        for (i, entry) in building.employment.iter_mut().enumerate() {
            let labour_released = drop_labour_for_job(entry, &id, excess[i]);
            released[i] = released[i]
                .checked_add(excess[i] - labour_released)
                .ok_or_else(|| missing_data("employment.jobs".into(), "release overflow"))?;
            let remaining = counts[i] - excess[i];
            if remaining == 0 {
                entry.jobs.remove(&id);
                entry.labour.remove(&id);
            } else {
                entry.jobs.insert(id.clone(), remaining);
            }
        }
    }
    for entry in &mut building.employment {
        entry.workers = entry
            .jobs
            .values()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "worker count overflow"))?;
    }
    let owners = ranking_owners(pops, buildings, building_index)?;
    let building = &mut buildings[building_index];
    let order = ranked_jobs(
        rules, pops, prices, building, definition, &owners, month, month_days, quality, forecast,
        waters,
    )?;
    pools.sort_by_key(|pool| {
        order
            .iter()
            .position(|id| *id == pool.job.id)
            .unwrap_or(usize::MAX)
    });
    for pool in &pools {
        let occupied = building
            .employment
            .iter()
            .map(|entry| entry.jobs.get(&pool.job.id).copied().unwrap_or(0))
            .try_fold(0_u64, u64::checked_add)
            .ok_or_else(|| missing_data("employment.jobs".into(), "job worker total overflow"))?;
        let eligible = released
            .iter()
            .zip(pops.iter())
            .zip(&owned)
            .map(|((&count, pop), &owner)| {
                let minimum = crate::wages::pop_minimum_wage(rules, prices, pop, &pop.kind)
                    .ok_or_else(|| {
                        missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                    })?;
                let offer = building.wage_offers.get(&pool.job.id).copied().unwrap_or(0);
                Ok(
                    if pool.job.pop_types.contains(&pop.kind) && (owner || offer >= minimum) {
                        count
                    } else {
                        0
                    },
                )
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let awards = give(pool.places.saturating_sub(occupied), &eligible)?;
        for (i, award) in awards.into_iter().enumerate() {
            if award > 0 {
                *building.employment[i]
                    .jobs
                    .entry(pool.job.id.clone())
                    .or_default() += award;
                released[i] -= award;
            }
        }
    }
    for (pop, entry) in pops.iter_mut().zip(&mut building.employment) {
        entry
            .jobs
            .retain(|id, _| pools.iter().any(|pool| pool.job.id == *id));
        entry.workers = entry
            .jobs
            .values()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "worker count overflow"))?;
        pop.employment[building_index] = entry.clone();
    }
    resolve_alone(pops, buildings, building_index)?;
    Ok(())
}
