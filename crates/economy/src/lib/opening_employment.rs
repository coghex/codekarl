//! Opening employment.

use super::{
    BuildingState, DataError, Employment, OpeningTurn, PlaceState, PopState, Rules, SexCounts,
    building_job_pools, missing_data, population, resolve_owner_shares_for, trade,
};

fn opening_eligible(
    pops: &[PopState],
    buildings: &mut [BuildingState],
    turn: &OpeningTurn,
) -> Vec<usize> {
    if buildings[turn.building].storage.is_some() {
        return resolve_owner_shares_for(pops, buildings, turn.building)
            .expect("valid storage ownership")
            .into_iter()
            .enumerate()
            .filter_map(|(index, share)| (share > 0).then_some(index))
            .collect();
    }
    if buildings[turn.building].kind == "storehouse" {
        let mut eligible = vec![false; pops.len()];
        for prior in 0..turn.building {
            let shares =
                resolve_owner_shares_for(pops, buildings, prior).expect("valid opening ownership");
            for (item, share) in eligible.iter_mut().zip(shares) {
                *item |= share > 0;
            }
        }
        return eligible
            .into_iter()
            .enumerate()
            .filter_map(|(i, yes)| yes.then_some(i))
            .collect();
    }
    turn.job
        .pop_types
        .iter()
        .flat_map(|kind| {
            pops.iter()
                .enumerate()
                .filter_map(move |(i, pop)| (pop.kind == *kind).then_some(i))
        })
        .collect()
}

fn opening_occupied(building: &BuildingState, job: &str, sex: population::Sex) -> u64 {
    building
        .employment
        .iter()
        .map(|entry| {
            entry.sex_jobs.get(job).map_or(0, |s| match sex {
                population::Sex::Woman => s.women,
                population::Sex::Man => s.men,
            })
        })
        .sum()
}

fn opening_space(building: &BuildingState, turn: &OpeningTurn, sex: population::Sex) -> u64 {
    let max = turn.job.sex_max.as_ref().map_or(1000, |shares| match sex {
        population::Sex::Woman => shares.women,
        population::Sex::Man => shares.men,
    });
    population::sex_capacity(turn.places, max)
        .expect("validated sex maximum")
        .saturating_sub(opening_occupied(building, &turn.job.id, sex))
}

fn opening_assign(
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    available: &mut [SexCounts],
    turn: &OpeningTurn,
    eligible: &[usize],
    sex: population::Sex,
    mut count: u64,
) {
    for &index in eligible {
        let free = match sex {
            population::Sex::Woman => &mut available[index].women,
            population::Sex::Man => &mut available[index].men,
        };
        let take = (*free).min(count);
        if take == 0 {
            continue;
        }
        *free -= take;
        count -= take;
        let entry = &mut buildings[turn.building].employment[index];
        assert!(
            entry.add_sex_job(&turn.job.id, sex, take),
            "opening employment overflow"
        );
        pops[index].employment[turn.building] = entry.clone();
        buildings[turn.building].abandoned = false;
        if count == 0 {
            break;
        }
    }
}

/// Release opening staff that cannot be anonymous after named characters are placed.
///
/// # Errors
/// Refuses missing jobs, inconsistent employment or arithmetic overflow.
pub fn reconcile_named_staff(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    named: &population::Population,
) -> Result<(), DataError> {
    let pop = place
        .pops
        .get(pop_index)
        .ok_or_else(|| missing_data("employment".into(), "pop missing"))?;
    let limits = [
        pop.cells.women.adults.checked_sub(named.women.adults),
        pop.cells.men.adults.checked_sub(named.men.adults),
    ];
    for (sex, limit) in [population::Sex::Woman, population::Sex::Man]
        .into_iter()
        .zip(limits)
    {
        let limit =
            limit.ok_or_else(|| missing_data("employment".into(), "named adults exceed cell"))?;
        let mut entries = Vec::new();
        let mut total = 0_u64;
        for (index, building) in place.buildings.iter().enumerate() {
            let entry = building
                .employment
                .get(pop_index)
                .ok_or_else(|| missing_data("employment".into(), "pop dimension missing"))?;
            if !entry.sex_totals_valid() {
                return Err(missing_data("employment".into(), "sex counts disagree"));
            }
            let def = rules
                .buildings
                .iter()
                .find(|d| d.id == building.kind)
                .ok_or_else(|| missing_data("employment".into(), "building missing"))?;
            let levels = if def.methods.is_empty() {
                vec![building.levels]
            } else {
                building.method_levels.clone()
            };
            for (order, pool) in building_job_pools(def, &levels)?.into_iter().enumerate() {
                let count = entry.sex_jobs.get(&pool.job.id).map_or(0, |s| match sex {
                    population::Sex::Woman => s.women,
                    population::Sex::Man => s.men,
                });
                total = total
                    .checked_add(count)
                    .ok_or_else(|| missing_data("employment".into(), "staff overflow"))?;
                entries.push((
                    building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
                    index,
                    order,
                    pool.job.id,
                    count,
                ));
            }
        }
        entries.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
        let mut excess = total.saturating_sub(limit);
        for (_, index, _, id, count) in entries {
            let take = count.min(excess);
            if take == 0 {
                continue;
            }
            let entry = &mut place.buildings[index].employment[pop_index];
            if !entry.remove_sex_job(&id, sex, take) {
                return Err(missing_data("employment".into(), "staff removal failed"));
            }
            place.pops[pop_index].employment[index] = entry.clone();
            excess -= take;
            if excess == 0 {
                break;
            }
        }
    }
    Ok(())
}

pub(super) fn select_provisional_release(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    preferred: population::Sex,
) -> Result<Option<(usize, String, population::Sex)>, DataError> {
    let other = if preferred == population::Sex::Woman {
        population::Sex::Man
    } else {
        population::Sex::Woman
    };
    for sex in [preferred, other] {
        let mut choices = Vec::new();
        for (index, building) in place.buildings.iter().enumerate() {
            let entry = building
                .employment
                .get(pop_index)
                .ok_or_else(|| missing_data("employment".into(), "pop dimension missing"))?;
            let definition = rules
                .buildings
                .iter()
                .find(|d| d.id == building.kind)
                .ok_or_else(|| missing_data("employment".into(), "building missing"))?;
            let levels = if definition.methods.is_empty() {
                vec![building.levels]
            } else {
                building.method_levels.clone()
            };
            for (order, pool) in building_job_pools(definition, &levels)?
                .into_iter()
                .enumerate()
            {
                let count = entry.sex_jobs.get(&pool.job.id).map_or(0, |s| match sex {
                    population::Sex::Woman => s.women,
                    population::Sex::Man => s.men,
                });
                let held = trade::held_job_counts(place, index, pop_index, &pool.job.id)?;
                let reserved = match sex {
                    population::Sex::Woman => held.women,
                    population::Sex::Man => held.men,
                };
                if count.checked_sub(reserved).ok_or_else(|| {
                    missing_data("employment".into(), "held workers exceed job sex count")
                })? > 0
                {
                    choices.push((
                        building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
                        index,
                        order,
                        pool.job.id,
                    ));
                }
            }
        }
        if let Some((_, building, _, job)) = choices.into_iter().min() {
            return Ok(Some((building, job, sex)));
        }
    }
    Ok(None)
}

#[expect(
    clippy::too_many_lines,
    reason = "The two passes share one stable order and preserve each job's target carry."
)]
pub(super) fn fill_starting_employment(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
) {
    use population::Sex;
    for pop in pops.iter_mut() {
        pop.employment = vec![Employment::default(); buildings.len()];
    }
    for building in buildings.iter_mut() {
        building.employment = vec![Employment::default(); pops.len()];
        building.hire_carries.clear();
    }
    let mut available: Vec<SexCounts> = pops
        .iter()
        .map(|p| SexCounts {
            women: p.cells.women.adults,
            men: p.cells.men.adults,
        })
        .collect();
    let order = (0..buildings.len())
        .filter(|&i| buildings[i].kind == "demesne")
        .chain((0..buildings.len()).filter(|&i| buildings[i].kind != "demesne"));
    let mut turns = Vec::new();
    for building in order {
        let state = &buildings[building];
        let def = rules
            .buildings
            .iter()
            .find(|d| d.id == state.kind)
            .expect("validated building");
        let levels = if def.methods.is_empty() {
            vec![state.levels]
        } else {
            state.method_levels.clone()
        };
        for pool in building_job_pools(def, &levels).expect("validated job pools") {
            turns.push(OpeningTurn {
                building,
                job: pool.job,
                places: pool.places,
                carry: population::HireCarry::default(),
            });
        }
    }
    for pass in 0..2 {
        for turn in &mut turns {
            if pass == 0 && turn.job.sex_target.is_none() {
                continue;
            }
            let eligible = opening_eligible(pops, buildings, turn);
            loop {
                let filled: u64 = buildings[turn.building]
                    .employment
                    .iter()
                    .map(|e| e.jobs.get(&turn.job.id).copied().unwrap_or(0))
                    .sum();
                let open = turn.places.saturating_sub(filled);
                if open == 0 {
                    break;
                }
                let raw_free = |sex| {
                    eligible
                        .iter()
                        .map(|&i| match sex {
                            Sex::Woman => u128::from(available[i].women),
                            Sex::Man => u128::from(available[i].men),
                        })
                        .sum::<u128>()
                };
                let free = |sex| {
                    raw_free(sex).min(u128::from(opening_space(
                        &buildings[turn.building],
                        turn,
                        sex,
                    )))
                };
                if let Some(target) = &turn.job.sex_target {
                    let called = turn.carry.called(target.women).expect("validated target");
                    let other = if called == Sex::Woman {
                        Sex::Man
                    } else {
                        Sex::Woman
                    };
                    let selected = if free(called) > 0 {
                        called
                    } else if pass == 1 && free(other) > 0 {
                        other
                    } else {
                        break;
                    };
                    opening_assign(
                        pops,
                        buildings,
                        &mut available,
                        turn,
                        &eligible,
                        selected,
                        1,
                    );
                    turn.carry.hired(target.women, selected);
                } else {
                    let women = raw_free(Sex::Woman);
                    let total = women + raw_free(Sex::Man);
                    if total == 0 {
                        break;
                    }
                    let share = u16::try_from(women * 1000 / total).expect("share at most 1000");
                    let called = turn.carry.called(share).expect("valid share");
                    let other = if called == Sex::Woman {
                        Sex::Man
                    } else {
                        Sex::Woman
                    };
                    let selected = if free(called) > 0 {
                        called
                    } else if free(other) > 0 {
                        other
                    } else {
                        break;
                    };
                    opening_assign(
                        pops,
                        buildings,
                        &mut available,
                        turn,
                        &eligible,
                        selected,
                        1,
                    );
                    turn.carry.hired(share, selected);
                }
            }
        }
    }
    for turn in turns {
        buildings[turn.building]
            .hire_carries
            .insert(turn.job.id, turn.carry);
    }
}
