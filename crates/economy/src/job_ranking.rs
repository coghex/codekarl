//! Job forecasts, trimming and ranking before worker settlement.

use ck_sim::exact_ratio::ExactRatio;
use std::cmp::Ordering;

use crate::{
    BuildingState, BuildingType, DataError, PlaceState, PopState, Rules, building_job_pools,
    forecast::monthly_forecasts::monthly_level_profit,
    fractions::{Fraction, SignedFraction},
    give, missing_data,
};

/// Free the workers above the places of each job.
///
/// # Errors
/// Returns an error if workers or jobs do not fit the building.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn trim_jobs(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    definition: &BuildingType,
    building_index: usize,
) -> Result<(), DataError> {
    let owned = crate::building_owners(pops, std::slice::from_ref(building), 0)?;
    let pools = crate::standing_job_pools(definition, building)?;
    if building.employment.len() != pops.len() {
        return Err(missing_data(
            "employment.jobs".into(),
            "employment dimensions do not match",
        ));
    }
    let mut released = Released::from_excess(pops, building, definition, &pools)?;
    released.take_jobs(rules, prices, pops, building, &pools, &owned)?;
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

/// A job of a building and what a place in it makes in a month, none where that cannot be told.
pub(crate) struct RankedJob {
    pub(crate) id: String,
    manager: bool,
    /// Its position among the building's jobs as authored.
    order: usize,
    pub(crate) value: Option<SignedFraction>,
}

impl RankedJob {
    /// By management, then by value, a job without one last. The authored order does not count.
    fn worth(&self, other: &Self) -> Ordering {
        self.manager
            .cmp(&other.manager)
            .then_with(|| match (&self.value, &other.value) {
                (Some(left), Some(right)) => left.cmp(right),
                (left, right) => left.is_some().cmp(&right.is_some()),
            })
    }

    /// Whether it is worth less than another job. Of two equal ones neither is.
    pub(crate) fn is_below(&self, other: &Self) -> bool {
        self.worth(other) == Ordering::Less
    }

    /// The order in which jobs give a worker up: the least worth first, equal ones as authored.
    pub(crate) fn lowest_first(&self, other: &Self) -> Ordering {
        self.worth(other).then_with(|| self.order.cmp(&other.order))
    }
}

/// The jobs of the levels that a forecast judges, from the best to the least. Work to order has no rank (CK-877).
///
/// # Errors
/// Returns an error if workers, jobs or pay do not fit the building.
#[expect(
    clippy::too_many_arguments,
    reason = "The rank pass uses the same frozen decision inputs for every job."
)]
pub fn ranked_jobs(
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
    let ranked = job_values(
        rules, pops, prices, building, def, owners, month, month_days, quality, forecast, waters,
    )?;
    Ok(ranked.into_iter().map(|job| job.id).collect())
}

/// As [`ranked_jobs`], with the value of each.
#[expect(
    clippy::too_many_arguments,
    reason = "The rank pass uses the same frozen decision inputs for every job."
)]
pub(crate) fn job_values(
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
) -> Result<Vec<RankedJob>, DataError> {
    let def = crate::to_order::judging_type(rules, def);
    let rules = crate::to_order::judging(rules);
    let pools = building_job_pools(def, building)?;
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
                .map(|job| {
                    u128::from(record.places_of(job.places)) * u128::from(job.wage_weight_pm)
                })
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
        ranked.push(RankedJob {
            id: pool.job.id.clone(),
            manager: pool.job.manager,
            order,
            value: best,
        });
    }
    ranked.sort_by(|a, b| b.worth(a).then_with(|| a.order.cmp(&b.order)));
    Ok(ranked)
}

/// As `trim_and_rank_jobs_for_days`, for a month of a common year.
///
/// # Errors
/// Returns an error if workers, jobs or pay do not fit the building.
#[cfg(any(test, feature = "test-fixtures"))]
#[expect(
    clippy::too_many_arguments,
    reason = "Tests supply the same frozen transfer inputs as production."
)]
pub fn trim_and_rank_jobs(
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
pub(crate) fn resolve_alone(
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
pub(crate) fn resolve_alone_in_place(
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
pub(crate) fn ranking_owners(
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

/// Whether a worker of `kind` freed from `job` had it as one of its later kinds. The job is sought in all that the building's
/// definition has, for its last level may just have closed (CK-818).
pub(crate) fn had_as_later_kind(definition: &BuildingType, job: &str, kind: &str) -> bool {
    let of_methods = definition.methods.iter().flat_map(|method| &method.jobs);
    let mut jobs = definition.jobs.iter().chain(of_methods);
    jobs.any(|item| item.id == job && item.later_kinds().iter().any(|later| later == kind))
}

/// The freed workers of a building by pop: those who held a job as one of its later kinds, and the others.
struct Released {
    later: Vec<u64>,
    others: Vec<u64>,
}

impl Released {
    /// Free the workers above each job's places, in proportion to the pops that hold it.
    fn from_excess(
        pops: &[PopState],
        building: &mut BuildingState,
        definition: &BuildingType,
        pools: &[crate::JobPool],
    ) -> Result<Self, DataError> {
        let mut released = Self {
            later: vec![0; pops.len()],
            others: vec![0; pops.len()],
        };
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
                .ok_or_else(|| {
                    missing_data("employment.jobs".into(), "job worker total overflow")
                })?;
            let places = pools
                .iter()
                .find(|pool| pool.job.id == id)
                .map_or(0, |pool| pool.places);
            let excess = give(total.saturating_sub(places), &counts)?;
            for (i, entry) in building.employment.iter_mut().enumerate() {
                let labour_released = drop_labour_for_job(entry, &id, excess[i]);
                let freed = if had_as_later_kind(definition, &id, &pops[i].kind) {
                    &mut released.later[i]
                } else {
                    &mut released.others[i]
                };
                *freed = freed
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
        Ok(released)
    }

    /// Let them take the open places of `pools`, in that order. A job of several kinds takes those of its first kind, and after them
    /// only those of its later kinds who held such a job here before: the others wait for the month's hiring (CK-818).
    fn take_jobs(
        &mut self,
        rules: &Rules,
        prices: &[u64],
        pops: &[PopState],
        building: &mut BuildingState,
        pools: &[crate::JobPool],
        owned: &[bool],
    ) -> Result<(), DataError> {
        for pool in pools {
            let occupied = building
                .employment
                .iter()
                .map(|entry| entry.jobs.get(&pool.job.id).copied().unwrap_or(0))
                .try_fold(0_u64, u64::checked_add)
                .ok_or_else(|| {
                    missing_data("employment.jobs".into(), "job worker total overflow")
                })?;
            let mut open = pool.places.saturating_sub(occupied);
            let offer = building.wage_offers.get(&pool.job.id).copied().unwrap_or(0);
            let later = pool.job.later_kinds();
            let ahead = &pool.job.pop_types[..pool.job.pop_types.len() - later.len()];
            let rounds = std::iter::once((ahead, false))
                .chain(later.iter().map(|kind| (std::slice::from_ref(kind), true)));
            for (kinds, had_it_only) in rounds {
                let eligible = pops
                    .iter()
                    .enumerate()
                    .map(|(i, pop)| {
                        let minimum = crate::wages::pop_minimum_wage(rules, prices, pop, &pop.kind)
                            .ok_or_else(|| {
                                missing_data(
                                    "wages.minimum".into(),
                                    "minimum wage cannot be computed",
                                )
                            })?;
                        if !kinds.contains(&pop.kind) || !(owned[i] || offer >= minimum) {
                            return Ok(0);
                        }
                        let others = if had_it_only { 0 } else { self.others[i] };
                        self.later[i].checked_add(others).ok_or_else(|| {
                            missing_data("employment.jobs".into(), "release overflow")
                        })
                    })
                    .collect::<Result<Vec<_>, DataError>>()?;
                let awards = give(open, &eligible)?;
                for (i, award) in awards.into_iter().enumerate() {
                    if award > 0 {
                        *building.employment[i]
                            .jobs
                            .entry(pool.job.id.clone())
                            .or_default() += award;
                        // Those who could take no job of several kinds go first, so that the others keep their chance of one.
                        let others = if had_it_only {
                            0
                        } else {
                            award.min(self.others[i])
                        };
                        self.others[i] -= others;
                        self.later[i] -= award - others;
                        open -= award;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Free the workers above the places of each job, and give them the best paid jobs that are left, by the pay of the month.
///
/// # Errors
/// Returns an error if workers, jobs or pay do not fit the building.
#[expect(
    clippy::too_many_arguments,
    reason = "One transfer releases excess, freezes ranks and places the released workers."
)]
pub fn trim_and_rank_jobs_for_days(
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
    let mut pools = building_job_pools(definition, building)?;
    if building.employment.len() != pops.len() {
        return Err(missing_data(
            "employment.jobs".into(),
            "employment dimensions do not match",
        ));
    }
    let mut released = Released::from_excess(pops, building, definition, &pools)?;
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
    released.take_jobs(rules, prices, pops, building, &pools, &owned)?;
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
