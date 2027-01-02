//! Recruitment.

use super::{DataError, PlaceState, PopState, Rules, missing_data, pop_wage_per_head};

#[cfg(any(test, feature = "test-fixtures"))]
use super::{
    BTreeMap, JobBudget, building_job_pools, hire_offer_turn, hire_special_turn, hiring_cap,
    largest_remainder, leave_allowance, release_excess_employment, tag_moved_job, transfer_pop,
    wages,
};

/// A nearby destination in deterministic nearest-first order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NearbyPlace {
    /// Destination place id.
    pub id: String,
    /// Approximate distance in ground metres.
    pub distance_m: u32,
}

pub(super) fn source_can_fill(
    source: &PopState,
    position_kind: &str,
    posted: u64,
    wage: u64,
) -> bool {
    if wage >= posted || source.workers == 0 {
        return false;
    }
    match position_kind {
        "labourer" => source.kind == "peasant",
        "clergy" => source.religion == "christianity" && source.kind != "clergy",
        _ => false,
    }
}

/// The pops of a place that have leave left and can fill an open position, the lowest wage first.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn source_order(
    rules: &Rules,
    place: &PlaceState,
    position_kind: &str,
    posted: u64,
    leave: &[u64],
) -> Result<Vec<usize>, DataError> {
    let mut sources = Vec::new();
    for (index, source) in place.pops.iter().enumerate() {
        if leave.get(index).copied().unwrap_or(0) == 0 {
            continue;
        }
        let wage = pop_wage_per_head(rules, place, index)?;
        if source_can_fill(source, position_kind, posted, wage) {
            sources.push((wage, index));
        }
    }
    sources.sort_by_key(|(wage, index)| (*wage, *index));
    Ok(sources.into_iter().map(|(_, index)| index).collect())
}

#[expect(
    clippy::too_many_arguments,
    reason = "The function applies different monk and labourer transfer rules to one source and destination move."
)]
#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn move_recruits_with_serial(
    rules: &Rules,
    places: &mut [PlaceState],
    next: &mut u64,
    source_place: usize,
    source_pop: usize,
    destination_place: usize,
    destination_building: usize,
    position_kind: &str,
    job_id: &str,
    count: u64,
) -> Result<(u64, usize), DataError> {
    let same_place = source_place == destination_place;
    let mut trial = if same_place {
        vec![places[source_place].clone()]
    } else {
        vec![
            places[source_place].clone(),
            places[destination_place].clone(),
        ]
    };
    let trial_destination = usize::from(!same_place);
    let source = &trial[0].pops[source_pop];
    let (target_kind, moved_workers, moved_dependents, removed_workers, removed_dependents) =
        if position_kind == "clergy" {
            let shares = largest_remainder(count, &[source.workers, source.dependents])
                .map_err(|problem| missing_data("movement.clergy".to_owned(), problem))?;
            ("clergy", count, 0, shares[0], shares[1])
        } else {
            let moved_dependents = u64::try_from(
                u128::from(count) * u128::from(source.dependents) / u128::from(source.workers),
            )
            .map_err(|_| {
                missing_data(
                    "movement.dependents".to_owned(),
                    "dependent transfer exceeds u64",
                )
            })?;
            ("labourer", count, moved_dependents, count, moved_dependents)
        };
    let mut trial_next = *next;
    let destination_pop_index = transfer_pop(
        rules,
        &mut trial,
        &mut trial_next,
        0,
        source_pop,
        trial_destination,
        target_kind,
        destination_building,
        moved_workers,
        moved_dependents,
        removed_workers,
        removed_dependents,
    )?;
    tag_moved_job(
        &mut trial[trial_destination],
        destination_building,
        destination_pop_index,
        job_id,
        moved_workers,
    )?;
    release_excess_employment(&mut trial[0])?;
    let mut updated = trial.into_iter();
    places[source_place] = updated.next().expect("the source place was cloned");
    if !same_place {
        places[destination_place] = updated.next().expect("the destination place was cloned");
    }
    *next = trial_next;
    Ok((
        moved_workers.checked_add(moved_dependents).ok_or_else(|| {
            missing_data("movement.transfer".to_owned(), "moved population overflow")
        })?,
        destination_pop_index,
    ))
}

#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "Test adapter for existing movement fixtures."
)]
pub(super) fn move_recruits(
    rules: &Rules,
    places: &mut [PlaceState],
    source_place: usize,
    source_pop: usize,
    destination_place: usize,
    destination_building: usize,
    position_kind: &str,
    job_id: &str,
    count: u64,
) -> Result<(u64, usize), DataError> {
    move_recruits_with_serial(
        rules,
        places,
        &mut 1,
        source_place,
        source_pop,
        destination_place,
        destination_building,
        position_kind,
        job_id,
        count,
    )
}

/// Moves people to the open places of their own and of nearby places, each at the wage its job has posted.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn move_open_positions_with_floors(
    rules: &Rules,
    places: &mut [PlaceState],
    nearby: &BTreeMap<String, Vec<NearbyPlace>>,
    allowance: &[Vec<Vec<JobBudget>>],
    floors: &BTreeMap<(String, usize), u64>,
) -> Result<Vec<Vec<u64>>, DataError> {
    move_open_positions_with_serial(rules, places, &mut 1, nearby, allowance, floors)
}

#[cfg(test)]
pub(super) fn move_open_positions(
    rules: &Rules,
    places: &mut [PlaceState],
    nearby: &BTreeMap<String, Vec<NearbyPlace>>,
    allowance: &[Vec<[u64; 2]>],
) -> Result<Vec<Vec<u64>>, DataError> {
    let mut converted = Vec::new();
    for (place_index, budgets) in allowance.iter().enumerate() {
        let mut per_building = Vec::new();
        for (building_index, budget) in budgets.iter().enumerate() {
            let building = &places[place_index].buildings[building_index];
            let definition = rules
                .buildings
                .iter()
                .find(|kind| kind.id == building.kind)
                .unwrap();
            let pools = building_job_pools(definition, building)?;
            per_building.push(
                pools
                    .into_iter()
                    .filter_map(|pool| {
                        let amount = if pool.job.pop_types.iter().any(|kind| kind == "clergy") {
                            budget[0]
                        } else if pool.job.pop_types.iter().any(|kind| kind == "labourer") {
                            budget[1]
                        } else {
                            0
                        };
                        (amount > 0).then_some(JobBudget {
                            id: pool.job.id,
                            remaining: amount,
                        })
                    })
                    .collect(),
            );
        }
        converted.push(per_building);
    }
    move_open_positions_with_floors(rules, places, nearby, &converted, &BTreeMap::new())
}

/// Accrue only the fractional part; unused whole departures expire this month.
///
/// # Errors
/// Returns an error for an invalid carry or rate, or if the leave does not fit a `u64`.
///
/// # Panics
/// Never: what is left is below 1000.
pub fn accrue_leave(
    workers: u64,
    away: u64,
    leave_pm: u16,
    carry: &mut u16,
) -> Result<u64, DataError> {
    if *carry >= 1000 || leave_pm > 1000 {
        return Err(missing_data(
            "employment.leave_pm".to_owned(),
            "invalid leave carry or rate",
        ));
    }
    let pool = u128::from(workers.saturating_sub(away)) * u128::from(leave_pm) + u128::from(*carry);
    let budget = u64::try_from(pool / 1000)
        .map_err(|_| missing_data("employment.leave_pm".to_owned(), "leave budget exceeds u64"))?;
    *carry = u16::try_from(pool % 1000).expect("remainder is below 1000");
    Ok(budget)
}

#[expect(
    clippy::too_many_lines,
    reason = "Destination, monk-first, local-first, then nearest-neighbour ordering is the recruitment rule and stays explicit here."
)]
#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn move_open_positions_with_serial(
    rules: &Rules,
    places: &mut [PlaceState],
    next: &mut u64,
    nearby_by_place: &BTreeMap<String, Vec<NearbyPlace>>,
    movement_allowance: &[Vec<Vec<JobBudget>>],
    floors: &BTreeMap<(String, usize), u64>,
) -> Result<Vec<Vec<u64>>, DataError> {
    let mut movement_by_pop = places
        .iter()
        .map(|place| vec![0_u64; place.pops.len()])
        .collect::<Vec<_>>();
    let mut leave = places
        .iter()
        .map(|place| {
            place
                .pops
                .iter()
                .enumerate()
                .map(|(pop_index, pop)| {
                    leave_allowance(pop.workers, place.trade.away(pop_index), rules.leave_pm)
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;

    for destination_place in 0..places.len() {
        let mut jobs = Vec::new();
        if let Some(per_building) = movement_allowance.get(destination_place) {
            for (building, budgets) in per_building.iter().enumerate() {
                let state = &places[destination_place].buildings[building];
                let definition = rules
                    .buildings
                    .iter()
                    .find(|item| item.id == state.kind)
                    .ok_or_else(|| {
                        missing_data("employment.jobs".into(), "building definition missing")
                    })?;
                let pools = building_job_pools(definition, state)?;
                for (order, budget) in budgets.iter().enumerate() {
                    if let Some(pool) = pools.iter().find(|pool| pool.job.id == budget.id) {
                        let category = if state.kind == "storehouse" {
                            2_u8
                        } else {
                            u8::from(pool.job.pop_types.iter().all(|kind| kind == "clergy"))
                        };
                        let offer = if category == 0 {
                            state.wage_offers.get(&budget.id).copied().unwrap_or(0)
                        } else {
                            0
                        };
                        jobs.push((
                            category,
                            std::cmp::Reverse(offer),
                            building,
                            order,
                            budget.clone(),
                            pool.clone(),
                        ));
                    }
                }
            }
        }
        jobs.sort_by_key(|(category, offer, building, order, _, _)| {
            (*category, *offer, *building, *order)
        });
        for (_, _, destination_building, _, budget, pool) in jobs {
            let kind = places[destination_place].buildings[destination_building]
                .kind
                .clone();
            let definition = rules
                .buildings
                .iter()
                .find(|item| item.id == kind)
                .ok_or_else(|| {
                    missing_data(format!("buildings.{kind}"), "definition is missing")
                })?;
            let recruit_range_m = definition.recruit_range_m.ok_or_else(|| {
                missing_data(
                    format!("buildings.{kind}.recruit_range_m"),
                    "entry is missing",
                )
            })?;
            let filled = places[destination_place].buildings[destination_building]
                .employment
                .iter()
                .try_fold(0_u64, |sum, entry| {
                    sum.checked_add(entry.jobs.get(&budget.id).copied().unwrap_or(0))
                })
                .ok_or_else(|| {
                    missing_data("employment.jobs".to_owned(), "filled places overflow")
                })?;
            let mut open = pool.places.saturating_sub(filled);
            let ordinary = budget.remaining == u64::MAX;
            let special = budget.remaining == u64::MAX - 1;
            let mut remaining_monthly = if ordinary || special {
                hiring_cap(open, rules.hire_pm)?
            } else {
                budget.remaining
            };
            let posted = if kind == "storehouse" {
                0
            } else if ordinary || !definition.methods.is_empty() {
                places[destination_place].buildings[destination_building]
                    .wage_offers
                    .get(&budget.id)
                    .copied()
                    .unwrap_or(0)
            } else {
                u64::try_from(
                    u128::from(
                        places[destination_place].buildings[destination_building].posted_wage(),
                    ) * u128::from(pool.job.wage_weight_pm)
                        / 1000,
                )
                .map_err(|_| missing_data("movement.wage".to_owned(), "posted wage overflow"))?
            };
            if ordinary {
                (open, remaining_monthly) = hire_offer_turn(
                    rules,
                    &mut places[destination_place],
                    destination_building,
                    &pool.job,
                    posted,
                    open,
                    remaining_monthly,
                    &mut leave[destination_place],
                )?;
            } else if special {
                (open, remaining_monthly) = hire_special_turn(
                    &mut places[destination_place],
                    destination_building,
                    &pool.job,
                    open,
                    remaining_monthly,
                )?;
            }
            if kind == "storehouse" {
                continue;
            }
            if open == 0 || remaining_monthly == 0 {
                continue;
            }
            let Some(position_kind) = pool
                .job
                .pop_types
                .iter()
                .find(|kind| kind.as_str() == "clergy" || kind.as_str() == "labourer")
                .map(String::as_str)
            else {
                continue;
            };
            let local = source_order(
                rules,
                &places[destination_place],
                position_kind,
                posted,
                &leave[destination_place],
            )?;
            if !local.is_empty() {
                for source_pop in local {
                    if open == 0 {
                        break;
                    }
                    let count = open
                        .min(remaining_monthly)
                        .min(leave[destination_place][source_pop]);
                    if count == 0 {
                        continue;
                    }
                    let source = &places[destination_place].pops[source_pop];
                    if ordinary
                        && wages::pop_minimum_wage(
                            rules,
                            &places[destination_place].prices_milli,
                            source,
                            position_kind,
                        )
                        .ok_or_else(|| {
                            missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                        })? > posted
                    {
                        continue;
                    }
                    let same_pop = source.kind == position_kind;
                    let floor = floors
                        .get(&(places[destination_place].id.clone(), source_pop))
                        .copied()
                        .unwrap_or(0);
                    let at_home = source
                        .workers
                        .saturating_sub(places[destination_place].trade.away(source_pop));
                    let removable = at_home
                        .saturating_add(source.dependents)
                        .saturating_sub(floor);
                    let count = count.min(at_home);
                    let count = if same_pop {
                        count
                    } else if position_kind == "clergy" {
                        count.min(removable)
                    } else {
                        recruitable(count, source.workers, source.dependents, removable)
                    };
                    if count == 0 {
                        continue;
                    }
                    let (moved_people, destination_pop) = move_recruits_with_serial(
                        rules,
                        places,
                        next,
                        destination_place,
                        source_pop,
                        destination_place,
                        destination_building,
                        position_kind,
                        &budget.id,
                        count,
                    )?;
                    while movement_by_pop[destination_place].len()
                        < places[destination_place].pops.len()
                    {
                        movement_by_pop[destination_place].push(0);
                    }
                    movement_by_pop[destination_place][destination_pop] = movement_by_pop
                        [destination_place][destination_pop]
                        .checked_add(moved_people)
                        .ok_or_else(|| {
                            missing_data(
                                "movement.ledger".to_owned(),
                                "destination movement count overflow",
                            )
                        })?;
                    leave[destination_place][source_pop] -= count;
                    open -= count;
                    remaining_monthly -= count;
                }
                if open == 0 || remaining_monthly == 0 {
                    continue;
                }
            }
            let nearby = nearby_by_place
                .get(&places[destination_place].id)
                .cloned()
                .unwrap_or_default();
            for neighbour in nearby {
                if open == 0 {
                    break;
                }
                if neighbour.distance_m > recruit_range_m {
                    continue;
                }
                let Some(source_place) = places.iter().position(|place| place.id == neighbour.id)
                else {
                    continue;
                };
                let sources = source_order(
                    rules,
                    &places[source_place],
                    position_kind,
                    posted,
                    &leave[source_place],
                )?;
                for source_pop in sources {
                    if open == 0 {
                        break;
                    }
                    let count = open
                        .min(remaining_monthly)
                        .min(leave[source_place][source_pop]);
                    if count == 0 {
                        continue;
                    }
                    let source = &places[source_place].pops[source_pop];
                    if ordinary
                        && wages::pop_minimum_wage(
                            rules,
                            &places[destination_place].prices_milli,
                            source,
                            position_kind,
                        )
                        .ok_or_else(|| {
                            missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                        })? > posted
                    {
                        continue;
                    }
                    let same_pop =
                        source_place == destination_place && source.kind == position_kind;
                    let floor = floors
                        .get(&(places[source_place].id.clone(), source_pop))
                        .copied()
                        .unwrap_or(0);
                    let removable = source
                        .workers
                        .saturating_add(source.dependents)
                        .saturating_sub(floor);
                    let count = if same_pop {
                        count
                    } else if position_kind == "clergy" {
                        count.min(removable)
                    } else {
                        recruitable(count, source.workers, source.dependents, removable)
                    };
                    if count == 0 {
                        continue;
                    }
                    let (moved_people, destination_pop) = move_recruits_with_serial(
                        rules,
                        places,
                        next,
                        source_place,
                        source_pop,
                        destination_place,
                        destination_building,
                        position_kind,
                        &budget.id,
                        count,
                    )?;
                    while movement_by_pop[destination_place].len()
                        < places[destination_place].pops.len()
                    {
                        movement_by_pop[destination_place].push(0);
                    }
                    movement_by_pop[destination_place][destination_pop] = movement_by_pop
                        [destination_place][destination_pop]
                        .checked_add(moved_people)
                        .ok_or_else(|| {
                            missing_data(
                                "movement.ledger".to_owned(),
                                "destination movement count overflow",
                            )
                        })?;
                    leave[source_place][source_pop] -= count;
                    open -= count;
                    remaining_monthly -= count;
                }
            }
        }
    }
    Ok(movement_by_pop)
}

#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn recruitable(requested: u64, workers: u64, dependents: u64, removable: u64) -> u64 {
    if workers == 0 {
        return 0;
    }
    let mut low = 0_u64;
    let mut high = requested.min(workers);
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        let heads =
            u128::from(mid) + u128::from(mid) * u128::from(dependents) / u128::from(workers);
        if heads <= u128::from(removable) {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}
