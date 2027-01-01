//! Away days, sickness, and building attendance accounting.

use super::convert;
use crate::{DataError, PlaceState, Rules, missing_data};
use std::collections::BTreeMap;

/// Counts the noon just spent on one job's hands as a day away from the other work of each, in the building that hand works in (r5
/// 3.6): it counts towards the building's next payday. A hand of a given building that `counted` says a build has just released was
/// counted at this noon in that build, so each such absence is matched once and not counted again.
pub(super) fn count_job(
    place: &mut PlaceState,
    index: usize,
    counted: &mut BTreeMap<(u32, u32), u64>,
) {
    let mut add: Vec<((u32, u32), u64)> = Vec::new();
    if let Some(hands) = &place.trade.jobs[index].hands {
        for (building, count) in &hands.by_building {
            let key = (*building, hands.pop);
            let matched = counted.get_mut(&key).map_or(0, |free| {
                let matched = (*free).min(*count);
                *free -= matched;
                matched
            });
            if *count > matched {
                add.push((key, *count - matched));
            }
        }
    }
    for (key, count) in add {
        let days = place.trade.days_away.entry(key).or_insert(0);
        *days = days.saturating_add(count);
    }
}

/// Accumulate today's lost anonymous person-days for each staffed building.
/// Away people are already charged as absences and do not add a sick loss.
///
/// # Errors
/// Returns an error for inconsistent employment.
#[expect(
    clippy::too_many_lines,
    reason = "The hourly accounting handles the related resident and away cohorts together."
)]
pub fn accumulate_sick_days(rules: &Rules, place: &mut PlaceState) -> Result<(), DataError> {
    use crate::population::{Sex, Stage};
    let fail = || {
        missing_data(
            "sick_work".into(),
            "inconsistent condition, roster, or arithmetic overflow",
        )
    };
    let mut away = BTreeMap::<(u32, u32), u64>::new();
    let mut add_rows = |pop: u32, rows: &[crate::away::AwayRow]| -> Result<(), DataError> {
        for row in rows {
            if let Some(building) = row.building {
                let count = row.count.checked_sub(row.flagged).ok_or_else(fail)?;
                let value = away.entry((building, pop)).or_default();
                *value = value.checked_add(count).ok_or_else(fail)?;
            }
        }
        Ok(())
    };
    for hands in place.trade.jobs.iter().filter_map(|job| job.hands.as_ref()) {
        add_rows(hands.pop, &hands.rows)?;
    }
    for group in place.trade.expeditions.iter().flat_map(|trip| &trip.groups) {
        add_rows(group.pop, &group.rows)?;
    }
    let mut next = place.trade.clone();
    let mut sick_shares = vec![0; place.pops.len()];
    for (pop_index, pop) in place.pops.iter().enumerate() {
        let Some(home) = pop.disease_state.home_adults().map_err(|_| fail())? else {
            continue;
        };
        let adults = home.men.checked_add(home.women).ok_or_else(fail)?;
        let male = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        let female = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
        let mut factors = Vec::new();
        for row in &rules.diseases.disease {
            if row.work_penalty_pm == 0 {
                continue;
            }
            if let Some(track) = pop.disease_state.diseases.get(&row.id) {
                let sick = track.cells[male]
                    .infected
                    .checked_add(track.cells[female].infected)
                    .ok_or_else(fail)?;
                factors.push((sick, row.work_penalty_pm));
            }
        }
        if let Some(conditions) = &pop.condition_states {
            let affected = |id: &str, state: usize| -> Result<Option<u64>, DataError> {
                let Ok(index) = conditions
                    .ids()
                    .binary_search_by(|item| item.as_str().cmp(id))
                else {
                    return Ok(None);
                };
                let count = |cell: usize| -> Option<u64> {
                    conditions
                        .cell(cell)?
                        .states()
                        .nth(index)?
                        .get(state)
                        .copied()
                };
                Ok(Some(
                    count(male)
                        .and_then(|a| count(female).and_then(|b| a.checked_add(b)))
                        .ok_or_else(fail)?,
                ))
            };
            if let Some(sick) = affected("scurvy", 1)? {
                factors.push((sick, rules.food_energy.scurvy_work_penalty_pm));
            }
            if let Some(sick) = affected("haemochromatosis", 2)? {
                factors.push((sick, rules.diseases.haemochromatosis_work_penalty_pm));
            }
            for row in &rules.diseases.environmental {
                if row.work_penalty_pm > 0
                    && let Some(sick) = affected(&row.id, 1)?
                {
                    factors.push((sick, row.work_penalty_pm));
                }
            }
        }
        if adults > 0 {
            // The shortage is read exactly from the whole store (CK-538 rule 17): the one rounding is the work consumer's.
            // Both sexes read the pop's one store, so the mean over the adults is the shortage times the penalty.
            let (deficit, threshold) = crate::food_energy::shortage_fraction(
                pop.consumption.nutrients.millionths(2),
                rules.food_energy.anaemia_threshold_pm,
            )
            .ok_or_else(fail)?;
            let penalty = deficit
                .checked_mul(i128::from(rules.food_energy.anaemia_work_pm))
                .and_then(|scaled| crate::food_energy::nearest(scaled, threshold))
                .and_then(|value| u16::try_from(value).ok())
                .ok_or_else(fail)?;
            if penalty > 0 {
                factors.push((adults, penalty));
            }
        }
        let share = crate::disease::work_share_ppm(adults, &factors).ok_or_else(fail)?;
        sick_shares[pop_index] = 1_000_000 - share;
        for (building_index, building) in place.buildings.iter().enumerate() {
            let workers = building.employment.get(pop_index).ok_or_else(fail)?.workers;
            let held = away
                .get(&(convert(building_index), convert(pop_index)))
                .copied()
                .unwrap_or(0);
            let working = workers.checked_sub(held).ok_or_else(fail)?;
            let loss = working
                .checked_mul(u64::from(1_000_000 - share))
                .ok_or_else(fail)?;
            if !next.accrue_sick_days(building_index, pop_index, loss) {
                return Err(fail());
            }
        }
    }
    place.trade = next;
    for (pop, sick_share) in place.pops.iter_mut().zip(sick_shares) {
        pop.consumption.sick_share_millionths = sick_share;
    }
    Ok(())
}

/// Counts the noon just spent on every started build (the daily step, after the day's starts).
pub fn count_days_away(place: &mut PlaceState) {
    for index in 0..place.trade.jobs.len() {
        count_job(place, index, &mut BTreeMap::new());
    }
    crate::expedition::count_noon_all(place);
}

/// The days a building's workers were away since its last payday, by pop, and clears them (the payday has counted them).
#[must_use]
pub fn take_days_away(place: &mut PlaceState, building: usize) -> Vec<u64> {
    let mut away = vec![0_u64; place.pops.len()];
    let keys: Vec<(u32, u32)> = place
        .trade
        .days_away
        .range((convert(building), 0)..=(convert(building), u32::MAX))
        .map(|(key, _)| *key)
        .collect();
    for key in keys {
        if let Some(days) = place.trade.days_away.remove(&key)
            && let Some(slot) = away.get_mut(key.1 as usize)
        {
            *slot = days;
        }
    }
    let sick_keys: Vec<_> = place
        .trade
        .sick_days_millionths
        .range((convert(building), 0)..=(convert(building), u32::MAX))
        .map(|(key, _)| *key)
        .collect();
    for key in sick_keys {
        if let Some(millionths) = place.trade.sick_days_millionths.remove(&key)
            && let Some(slot) = away.get_mut(key.1 as usize)
        {
            *slot = slot.saturating_add(millionths / 1_000_000);
        }
    }
    away
}
