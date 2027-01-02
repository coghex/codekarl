//! Available hands and reservation plans.

use super::convert;
use crate::{BuildingState, DataError, PlaceState, Rules, missing_data};
use std::collections::BTreeMap;

/// The anonymous adults at home available for jobs and expeditions, excluding harvest-labour workers.
/// Older test fixtures without disease state use the aggregate pool.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn free_hand_count(place: &PlaceState, pop: usize) -> Result<u64, DataError> {
    let state = &place.pops[pop];
    let labour = crate::employment_records::pop_labour_total(place, pop);
    if let Some(free) = state
        .disease_state
        .home_adults()
        .map_err(|e| missing_data("trade.hands".into(), &e))?
    {
        free.men
            .checked_add(free.women)
            .ok_or_else(|| missing_data("trade.hands".into(), "free count overflow"))
            .map(|total| total.saturating_sub(labour))
    } else {
        Ok(state
            .workers
            .saturating_sub(place.trade.held(pop))
            .saturating_sub(labour))
    }
}

type ReservedHands = (Vec<(u32, u64)>, Vec<crate::away::AwayRow>);

/// Unflagged places this pop's away hands still hold in one job.
///
/// # Errors
/// Returns an error if a count overflows.
pub fn held_job_counts(
    place: &PlaceState,
    building: usize,
    pop: usize,
    job: &str,
) -> Result<crate::SexCounts, DataError> {
    let rows = place
        .trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .filter(|hands| hands.pop as usize == pop)
        .flat_map(|hands| &hands.rows)
        .chain(
            place
                .trade
                .expeditions
                .iter()
                .flat_map(|trip| &trip.groups)
                .filter(|group| group.pop as usize == pop)
                .flat_map(|group| &group.rows),
        );
    let mut held = crate::SexCounts::default();
    for row in rows.filter(|row| {
        row.building.is_some_and(|index| index as usize == building)
            && row.job.as_deref() == Some(job)
    }) {
        let count = row
            .count
            .checked_sub(row.flagged)
            .ok_or_else(|| missing_data("trade.hands".into(), "flags exceed held people"))?;
        let total = match row.sex {
            crate::population::Sex::Man => &mut held.men,
            crate::population::Sex::Woman => &mut held.women,
        };
        *total = total
            .checked_add(count)
            .ok_or_else(|| missing_data("trade.hands".into(), "held people overflow"))?;
    }
    Ok(held)
}

/// Select and reserve anonymous hands, moving their condition states into saved away rows.
struct SelectedHandPlan {
    by_building: Vec<(u32, u64)>,
    selected: Option<Vec<crate::roster::SelectedHands>>,
}

#[expect(
    clippy::too_many_lines,
    reason = "Selection checks held and home employment before reserving complete memberships."
)]
fn select_hands(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    count: u64,
) -> Result<SelectedHandPlan, DataError> {
    use crate::population::Sex;
    let Some(raw_free) = place.pops[pop]
        .disease_state
        .home_adults()
        .map_err(|e| missing_data("trade.hands".into(), &e))?
    else {
        let buildings = hand_buildings(rules, place, pop, count);
        if !buildings.is_empty() {
            return Err(missing_data(
                "trade.hands".into(),
                "employed away hands need a disease census and held-job rows",
            ));
        }
        return Ok(SelectedHandPlan {
            by_building: buildings,
            selected: None,
        });
    };
    let pop_labour = crate::employment_records::pop_labour_counts(place, pop);
    let free = crate::SexCounts {
        men: raw_free
            .men
            .checked_sub(pop_labour.men)
            .ok_or_else(|| missing_data("trade.hands".into(), "labour men exceed home men"))?,
        women: raw_free
            .women
            .checked_sub(pop_labour.women)
            .ok_or_else(|| missing_data("trade.hands".into(), "labour women exceed home women"))?,
    };
    let held = place
        .trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .filter(|hands| hands.pop as usize == pop)
        .flat_map(|hands| &hands.rows)
        .chain(
            place
                .trade
                .expeditions
                .iter()
                .flat_map(|trip| &trip.groups)
                .filter(|group| group.pop as usize == pop)
                .flat_map(|group| &group.rows),
        );
    let mut away = BTreeMap::<(u32, String, u8), u64>::new();
    for row in held {
        if let (Some(building), Some(job)) = (row.building, &row.job) {
            let key = (building, job.clone(), u8::from(row.sex == Sex::Woman));
            let value = away.entry(key).or_default();
            *value = value
                .checked_add(row.count.checked_sub(row.flagged).ok_or_else(|| {
                    missing_data("trade.hands".into(), "flags exceed held people")
                })?)
                .ok_or_else(|| missing_data("trade.hands".into(), "away count overflow"))?;
        }
    }
    let mut jobs = Vec::new();
    for (building_index, building) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .ok_or_else(|| missing_data("trade.hands".into(), "building missing"))?;
        let employment = building
            .employment
            .get(pop)
            .ok_or_else(|| missing_data("trade.hands".into(), "employment missing"))?;
        for (order, pool) in crate::standing_job_pools(definition, building)?
            .into_iter()
            .enumerate()
        {
            let Some(occupied) = employment.sex_jobs.get(&pool.job.id) else {
                continue;
            };
            let building_id = convert(building_index);
            let men_away = away
                .get(&(building_id, pool.job.id.clone(), 0))
                .copied()
                .unwrap_or(0);
            let women_away = away
                .get(&(building_id, pool.job.id.clone(), 1))
                .copied()
                .unwrap_or(0);
            let job_labour = employment.labour_counts(&pool.job.id);
            let people = crate::SexCounts {
                men: occupied
                    .men
                    .checked_sub(men_away)
                    .and_then(|n| n.checked_sub(job_labour.men))
                    .ok_or_else(|| {
                        missing_data("trade.hands".into(), "held men exceed occupancy")
                    })?,
                women: occupied
                    .women
                    .checked_sub(women_away)
                    .and_then(|n| n.checked_sub(job_labour.women))
                    .ok_or_else(|| {
                        missing_data("trade.hands".into(), "held women exceed occupancy")
                    })?,
            };
            jobs.push(crate::roster::AvailableJob {
                building: building_id,
                job: pool.job.id.clone(),
                order: convert(order),
                offer: building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
                manager: pool.job.manager,
                people,
            });
        }
    }
    let selected = crate::roster::select(&free, &jobs, count)
        .ok_or_else(|| missing_data("trade.hands".into(), "inconsistent anonymous roster"))?;
    let mut by_building = BTreeMap::<u32, u64>::new();
    for row in &selected {
        if let Some((building, _)) = &row.job {
            let entry = by_building.entry(*building).or_default();
            *entry = entry
                .checked_add(row.count)
                .ok_or_else(|| missing_data("trade.hands".into(), "building count overflow"))?;
        }
    }
    Ok(SelectedHandPlan {
        by_building: by_building.into_iter().collect(),
        selected: Some(selected),
    })
}

/// Takes `count` workers of a pop from its buildings for a job.
///
/// # Errors
/// Returns an error when the pop has not so many.
pub fn reserve_hands(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    count: u64,
) -> Result<ReservedHands, DataError> {
    let SelectedHandPlan {
        by_building,
        selected: Some(selected),
    } = select_hands(rules, place, pop, count)?
    else {
        return Ok((Vec::new(), Vec::new()));
    };
    let pop = &mut place.pops[pop];
    let rows = crate::away::depart(&mut pop.disease_state, &mut pop.condition_states, &selected)
        .ok_or_else(|| missing_data("trade.hands".into(), "disease membership is inconsistent"))?;
    Ok((by_building, rows))
}

/// Read-only equivalent of [`reserve_hands`] for planning: clones only the target pop's
/// disease/condition state rather than the whole [`PlaceState`] (CK-532).
pub(crate) fn plan_reserve_hands(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    count: u64,
) -> Result<ReservedHands, DataError> {
    let SelectedHandPlan {
        by_building,
        selected: Some(selected),
    } = select_hands(rules, place, pop, count)?
    else {
        return Ok((Vec::new(), Vec::new()));
    };
    let mut disease = place.pops[pop].disease_state.clone();
    let mut conditions = place.pops[pop].condition_states.clone();
    let rows = crate::away::depart(&mut disease, &mut conditions, &selected)
        .ok_or_else(|| missing_data("trade.hands".into(), "disease membership is inconsistent"))?;
    Ok((by_building, rows))
}

fn job_heads(rules: &Rules, building: &BuildingState, pop: usize, manager: bool) -> u64 {
    let Some(definition) = rules.buildings.iter().find(|kind| kind.id == building.kind) else {
        return 0;
    };
    let Some(employment) = building.employment.get(pop) else {
        return 0;
    };
    employment
        .jobs
        .iter()
        .filter(|(id, _)| {
            definition
                .jobs
                .iter()
                .chain(definition.methods.iter().flat_map(|method| &method.jobs))
                .any(|job| job.id == **id && job.manager == manager)
        })
        .fold(0_u64, |sum, (id, count)| {
            sum.saturating_add(count.saturating_sub(employment.labour_total(id)))
        })
}

/// The committed offer of the most-held job at the building from which a hand is drawn.
pub fn pop_wage(rules: &Rules, place: &PlaceState, pop: usize) -> u64 {
    let ordinary = place
        .buildings
        .iter()
        .any(|building| job_heads(rules, building, pop, false) > 0);
    let building = place
        .buildings
        .iter()
        .map(|building| job_heads(rules, building, pop, !ordinary))
        .enumerate()
        .filter(|(_, workers)| *workers > 0)
        .max_by(|(a, left), (b, right)| left.cmp(right).then_with(|| b.cmp(a)))
        .map(|(index, _)| &place.buildings[index]);
    let Some(building) = building else {
        return 0;
    };
    if building.storehouse_accounts.is_some() {
        return building.posted_wage();
    }
    let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind) else {
        return 0;
    };
    let Ok(pools) = crate::level_job_pools(definition, &vec![1; definition.methods.len()]) else {
        return 0;
    };
    let Some(employment) = building.employment.get(pop) else {
        return 0;
    };
    pools
        .iter()
        .enumerate()
        .filter(|(_, pool)| pool.job.manager != ordinary)
        .map(|(index, pool)| {
            (
                index,
                employment.jobs.get(&pool.job.id).copied().unwrap_or(0),
                &pool.job.id,
            )
        })
        .filter(|(_, count, _)| *count > 0)
        .max_by(|(a, left, _), (b, right, _)| left.cmp(right).then_with(|| b.cmp(a)))
        .and_then(|(_, _, id)| building.wage_offers.get(id))
        .copied()
        .unwrap_or(0)
}

/// Allocate hands to ordinary jobs first, or managers when no ordinary job is held.
pub(crate) fn hand_buildings(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    count: u64,
) -> Vec<(u32, u64)> {
    let paid: Vec<u64> = place
        .buildings
        .iter()
        .map(|building| job_heads(rules, building, pop, false))
        .collect();
    let mut left = if paid.iter().any(|workers| *workers > 0) {
        paid
    } else {
        place
            .buildings
            .iter()
            .map(|building| job_heads(rules, building, pop, true))
            .collect()
    };
    // What the pop's hands held by other jobs already take of each building's positions.
    for job in &place.trade.jobs {
        if let Some(hands) = job.hands.as_ref().filter(|hands| hands.pop as usize == pop) {
            for (building, held) in &hands.by_building {
                if let Some(slot) = left.get_mut(*building as usize) {
                    *slot = slot.saturating_sub(*held);
                }
            }
        }
    }
    for group in place
        .trade
        .expeditions
        .iter()
        .flat_map(|expedition| &expedition.groups)
        .filter(|group| group.pop as usize == pop)
    {
        for (building, held) in &group.by_building {
            if let Some(slot) = left.get_mut(*building as usize) {
                *slot = slot.saturating_sub(*held);
            }
        }
    }
    let mut hands = vec![0_u64; left.len()];
    for _ in 0..count {
        let mut best = 0;
        for (index, workers) in left.iter().enumerate() {
            if *workers > left[best] {
                best = index;
            }
        }
        if left.get(best).is_none_or(|workers| *workers == 0) {
            break;
        }
        left[best] -= 1;
        hands[best] += 1;
    }
    hands
        .into_iter()
        .enumerate()
        .filter(|(_, count)| *count > 0)
        .map(|(building, count)| (convert(building), count))
        .collect()
}
