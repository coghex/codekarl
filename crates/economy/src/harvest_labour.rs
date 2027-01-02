//! Harvest labour hiring and release.

use std::collections::{BTreeMap, BTreeSet};

use crate::contract_data::LabourShift;
use crate::contract_data::book::ContractBook;
use crate::population::{Population, Sex};
use crate::{BuildingState, DataError, EconomyState, Rules, SexCounts, missing_data};

/// Whether `month` is a harvest labour month (August or September, CK-475 §4.3).
#[must_use]
pub const fn is_harvest_labour_month(month: u8) -> bool {
    month == 8 || month == 9
}

fn crop_producer_jobs(
    rules: &Rules,
    building: &BuildingState,
) -> Result<Vec<crate::JobPool>, DataError> {
    let fail = || missing_data("clientship.labour".into(), "invalid crop building");
    if building.abandoned {
        return Ok(Vec::new());
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    if definition.methods.is_empty() {
        return Ok(Vec::new());
    }
    let working = crate::working_method_levels(building)?;
    let mut crop_job_ids = BTreeSet::new();
    for (method, &levels) in definition.methods.iter().zip(&working) {
        if levels == 0 || !method.grows || method.suitability != "crops" {
            continue;
        }
        for job in &method.jobs {
            if !job.manager && job.pop_types.first().map(String::as_str) != Some("clergy") {
                crop_job_ids.insert(job.id.as_str());
            }
        }
    }
    if crop_job_ids.is_empty() {
        return Ok(Vec::new());
    }
    let pools = crate::building_job_pools(definition, building)?;
    Ok(pools
        .into_iter()
        .filter(|pool| crop_job_ids.contains(pool.job.id.as_str()))
        .collect())
}

fn job_sex_room(building: &BuildingState, pool: &crate::JobPool) -> Option<SexCounts> {
    let mut occupied = SexCounts::default();
    let mut total = 0_u64;
    for entry in &building.employment {
        let count = entry.jobs.get(&pool.job.id).copied().unwrap_or(0);
        total = total.checked_add(count)?;
        let split = entry
            .sex_jobs
            .get(&pool.job.id)
            .cloned()
            .unwrap_or_default();
        occupied.men = occupied.men.checked_add(split.men)?;
        occupied.women = occupied.women.checked_add(split.women)?;
    }
    let open = pool.places.saturating_sub(total);
    if open == 0 {
        return Some(SexCounts::default());
    }
    let max_men = pool.job.sex_max.as_ref().map_or(1000, |m| m.men);
    let max_women = pool.job.sex_max.as_ref().map_or(1000, |m| m.women);
    let cap_men = crate::population::sex_capacity(pool.places, max_men)?;
    let cap_women = crate::population::sex_capacity(pool.places, max_women)?;
    Some(SexCounts {
        men: cap_men.saturating_sub(occupied.men).min(open),
        women: cap_women.saturating_sub(occupied.women).min(open),
    })
}

struct LabourObligation {
    contract_number: u64,
    client_pop_index: usize,
    client_id: u64,
    crop_buildings: Vec<(usize, u32, Vec<crate::JobPool>)>,
    owed_days: u64,
    pending_days: Vec<u8>,
    free: SexCounts,
    had_open_place: bool,
}

/// Hire harvest labour workers on 1 August and 1 September before ordinary hiring (CK-475 §4.3).
///
/// Uses CK-456 §4.5 passes, `HireCarry`, and `sex_max`, does not consume monthly hiring intake
/// budgets, flags each hired worker with its service days, and charges credit on client-caused
/// shortfalls only.
///
/// # Errors
/// Returns a data error on inconsistent census, ownership, employment or contract credit state.
#[expect(
    clippy::too_many_lines,
    reason = "Harvest labour groups obligations by place, runs CK-456 pass 1 across all competing contracts before pass 2, then records shortfalls."
)]
pub(crate) fn hire_harvest_labour(
    rules: &Rules,
    economy: &mut EconomyState,
    named: &[Vec<Population>],
) -> Result<(), DataError> {
    let fail = |problem: &str| missing_data("clientship.labour".into(), problem);
    let contracts: Vec<(u64, u64, u64)> = economy
        .contracts
        .records
        .values()
        .filter(|record| {
            !economy.contracts.estates.contains_key(&record.parties[0])
                && !economy.contracts.estates.contains_key(&record.parties[1])
                && rules
                    .contract_kinds
                    .iter()
                    .find(|kind| kind.id == record.kind)
                    .is_some_and(|kind| kind.has_effect("harvest_labour"))
        })
        .map(|record| (record.number, record.parties[0], record.parties[1]))
        .collect();

    let mut by_place = BTreeMap::<usize, Vec<(u64, usize, usize, u64)>>::new();
    for (contract_number, lord_id, client_id) in contracts {
        let Some((lord_place_index, lord_pop_index)) =
            economy.places.iter().enumerate().find_map(|(pi, place)| {
                place
                    .pops
                    .iter()
                    .position(|pop| pop.id == lord_id)
                    .map(|pop_i| (pi, pop_i))
            })
        else {
            continue;
        };
        let Some((client_place_index, client_pop_index)) =
            economy.places.iter().enumerate().find_map(|(pi, place)| {
                place
                    .pops
                    .iter()
                    .position(|pop| pop.id == client_id)
                    .map(|pop_i| (pi, pop_i))
            })
        else {
            continue;
        };
        // Labour is owed at the lord's owned crop buildings at the client's place.
        if lord_place_index != client_place_index {
            continue;
        }
        by_place.entry(client_place_index).or_default().push((
            contract_number,
            lord_pop_index,
            client_pop_index,
            client_id,
        ));
    }

    for (place_index, place_contracts) in by_place {
        let place = &mut economy.places[place_index];
        let mut obligations = Vec::<LabourObligation>::new();
        for (contract_number, lord_pop_index, client_pop_index, client_id) in place_contracts {
            let client_people = place.pops[client_pop_index]
                .workers
                .checked_add(place.pops[client_pop_index].dependents)
                .ok_or_else(|| fail("client population overflow"))?;
            if client_people == 0 {
                continue;
            }
            let mut crop_buildings = Vec::<(usize, u32, Vec<crate::JobPool>)>::new();
            for building_index in 0..place.buildings.len() {
                let shares = crate::resolve_owner_shares(place, building_index)?;
                if shares.get(lord_pop_index).copied().unwrap_or(0) == 0 {
                    continue;
                }
                let pools = crop_producer_jobs(rules, &place.buildings[building_index])?;
                if !pools.is_empty() {
                    crop_buildings.push((
                        building_index,
                        place.buildings[building_index].levels,
                        pools,
                    ));
                }
            }
            if crop_buildings.is_empty() {
                continue;
            }
            // Largest building first, ties in building order.
            crop_buildings.sort_by_key(|&(index, levels, _)| (std::cmp::Reverse(levels), index));

            let owed_days = client_people.div_ceil(10);
            let worker_count = owed_days.div_ceil(10);
            let pending_days: Vec<u8> = (0..worker_count)
                .map(|j| u8::try_from(10_u64.min(owed_days - 10 * j)).unwrap_or(10))
                .collect();
            let (_, free) = crate::place_ageing::home_workforce(
                rules,
                place,
                client_pop_index,
                &named[place_index][client_pop_index],
            )
            .ok_or_else(|| fail("invalid client workforce"))?;

            obligations.push(LabourObligation {
                contract_number,
                client_pop_index,
                client_id,
                crop_buildings,
                owed_days,
                pending_days,
                free,
                had_open_place: false,
            });
        }

        // CK-456 §4.5 pass order: finish Pass 1 (called sex) across every competing contract and
        // eligible crop building at the place before any fallback Pass 2 hire takes place.
        let mut hired_any = BTreeSet::<usize>::new();
        for pass in 1_u8..=2_u8 {
            for obligation in &mut obligations {
                let mut still_pending = Vec::new();
                for &days in &obligation.pending_days {
                    let mut hired_this = false;
                    'try_building: for &(building_index, _, ref pools) in &obligation.crop_buildings
                    {
                        for pool in pools {
                            let room = job_sex_room(&place.buildings[building_index], pool)
                                .ok_or_else(|| fail("invalid crop job capacity"))?;
                            if room.men == 0 && room.women == 0 {
                                continue;
                            }
                            obligation.had_open_place = true;
                            let target = pool.job.sex_target.as_ref().map(|t| t.women);
                            if pass == 1 && target.is_none() {
                                continue;
                            }
                            let mut carry = place.buildings[building_index]
                                .hire_carries
                                .get(&pool.job.id)
                                .cloned()
                                .unwrap_or_default();
                            if let Some(choice) = crate::place_hiring::choose(
                                &carry,
                                target,
                                pass,
                                &[
                                    SexCounts::default(),
                                    obligation.free.clone(),
                                    SexCounts::default(),
                                ],
                                &room,
                            ) {
                                match choice.sex {
                                    Sex::Man => obligation.free.men -= 1,
                                    Sex::Woman => obligation.free.women -= 1,
                                }
                                let entry = &mut place.buildings[building_index].employment
                                    [obligation.client_pop_index];
                                if !entry.add_labour_shift(
                                    &pool.job.id,
                                    obligation.contract_number,
                                    choice.sex,
                                    days,
                                    1,
                                ) {
                                    return Err(fail("cannot add harvest labour shift"));
                                }
                                place.pops[obligation.client_pop_index].employment
                                    [building_index] = entry.clone();
                                carry.hired(choice.women_share, choice.sex);
                                place.buildings[building_index]
                                    .hire_carries
                                    .insert(pool.job.id.clone(), carry);
                                hired_any.insert(building_index);
                                hired_this = true;
                                break 'try_building;
                            }
                        }
                    }
                    if !hired_this {
                        still_pending.push(days);
                    }
                }
                obligation.pending_days = still_pending;
            }
        }

        for building_index in hired_any {
            crate::resolve_owner_shares(place, building_index)?;
        }

        let mut shortfalls = Vec::<(u64, u64, u64)>::new();
        for obligation in &obligations {
            if !obligation.had_open_place || obligation.owed_days == 0 {
                continue;
            }
            let mut open_slots = 0_u64;
            for &(building_index, _, ref pools) in &obligation.crop_buildings {
                for pool in pools {
                    let room = job_sex_room(&place.buildings[building_index], pool)
                        .ok_or_else(|| fail("invalid crop job capacity"))?;
                    let admit = room.men.saturating_add(room.women);
                    let occupied: u64 = place.buildings[building_index]
                        .employment
                        .iter()
                        .map(|entry| entry.jobs.get(&pool.job.id).copied().unwrap_or(0))
                        .sum();
                    let open = pool.places.saturating_sub(occupied).min(admit);
                    open_slots = open_slots.saturating_add(open);
                }
            }
            let mut unmet_days = 0_u64;
            let mut used = 0_u64;
            for &days in &obligation.pending_days {
                if open_slots > used {
                    used += 1;
                    unmet_days = unmet_days.saturating_add(u64::from(days));
                }
            }
            shortfalls.push((obligation.client_id, unmet_days, obligation.owed_days));
        }
        for (client_id, unmet_days, owed_days) in shortfalls {
            economy
                .contracts
                .record_shortfall(client_id, u128::from(unmet_days), u128::from(owed_days))
                .map_err(fail)?;
        }
    }
    Ok(())
}

/// Release every labour worker whose service has finished (`remaining_days == 0`), straight to the
/// client's free pool without triggering in-building transfers or re-hiring.
///
/// # Errors
/// Returns a data error if an employment record's labour shifts exceed its sex counts.
pub fn release_finished_labour(state: &mut EconomyState) -> Result<(), DataError> {
    release_matching_labour(state, |shift| shift.remaining_days == 0)
}

/// Release every labour worker whose contract is no longer active, straight to the client's free
/// pool without triggering in-building transfers or re-hiring.
///
/// # Errors
/// Returns a data error if an employment record's labour shifts exceed its sex counts.
pub(crate) fn release_ended_contract_labour(
    state: &mut EconomyState,
    book: &ContractBook,
) -> Result<(), DataError> {
    release_matching_labour(state, |shift| !book.records.contains_key(&shift.contract))
}

fn release_matching_labour(
    state: &mut EconomyState,
    predicate: impl Fn(&LabourShift) -> bool,
) -> Result<(), DataError> {
    let fail = || {
        missing_data(
            "clientship.labour".into(),
            "inconsistent labour shift release",
        )
    };
    for place in &mut state.places {
        let mut touched_buildings = Vec::new();
        for (building_index, building) in place.buildings.iter_mut().enumerate() {
            let mut changed = false;
            for (pop_index, entry) in building.employment.iter_mut().enumerate() {
                if entry.labour.is_empty() {
                    continue;
                }
                let removed = entry.remove_labour_where(&predicate).ok_or_else(fail)?;
                if removed > 0 {
                    place.pops[pop_index].employment[building_index] = entry.clone();
                    changed = true;
                }
            }
            if changed {
                touched_buildings.push(building_index);
            }
        }
        for building_index in touched_buildings {
            crate::resolve_owner_shares(place, building_index)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ck821_a_clients_harvest_days_go_to_the_field_hands_of_a_nunnery_and_not_to_its_nuns() {
        let rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 2);
        let nunnery = crate::swap_tests::add_building(&rules, &mut place, "nunnery", 1);
        let def = rules.buildings.iter().find(|def| def.id == "nunnery");
        let building = &mut place.buildings[nunnery];
        let methods = def.unwrap().methods.iter();
        building.method_levels = methods
            .map(|method| u32::from(method.id == "nunnery_farming"))
            .collect();
        crate::tests::sync_levels(&rules, building);
        let jobs = crop_producer_jobs(&rules, building).unwrap();
        let ids: Vec<_> = jobs.iter().map(|pool| pool.job.id.as_str()).collect();
        assert_eq!(ids, ["field_hands"]);
    }
}
