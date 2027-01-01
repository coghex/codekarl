//! Shared opening finalizers and the transactional Stage A and cold operations.

use super::{
    BTreeMap, DataError, Date, EconomyState, PlaceState, Rules, ScenarioEconomy, StartLocation,
    clientship, culture_goods, culture_populations, days_in_month, fuel, good_market,
    initialize_cold_coverage, missing_data,
    opening_house_places::{OpeningPeople, fill_house_places, opening_staffing_report},
    security, status,
};
use crate::opening_replay::{PlaceLedger, StageAHandoff, StageAInput, replay_world};

pub(super) fn finish_wages(
    rules: &Rules,
    place: &mut PlaceState,
    location: &StartLocation,
    start_year: u16,
    start_month: u8,
) -> Result<(), DataError> {
    crate::wage_offers::commit_wage_offers_for_days(
        rules,
        place,
        Some(&location.land),
        start_month,
        u64::from(
            days_in_month(start_year, start_month)
                .map_err(|error| missing_data("wages.month".into(), &error.to_string()))?,
        ),
        &crate::FarmlandQuality::of(&location.land)?,
    )?;
    Ok(())
}

pub(super) fn finish_world(
    rules: &Rules,
    data: &ScenarioEconomy,
    state: &mut EconomyState,
    start_date: Date,
) -> Result<(), DataError> {
    for place in &mut state.places {
        status::sample_place(rules, place, &state.contracts)?;
    }
    // Opening contracts (CK-475) are recorded after status and before security.
    clientship::record_opening_contracts(rules, data, state, start_date)?;
    security::sample_world(
        rules,
        state,
        (start_date.year, start_date.month),
        &BTreeMap::new(),
    )?;
    let mut markets = vec![good_market::Market::default(); state.places.len()];
    good_market::advance_markets(rules, state, &mut markets, 0)
        .ok_or_else(|| missing_data("market.opening".into(), "invalid market signals"))?;
    for (place, market) in state.places.iter_mut().zip(markets) {
        place.market = market;
    }
    // The opening takes the first sample of each culture's people (CK-463 section 1.6).
    let populations = culture_populations(state)?;
    state.culture_samples = state
        .culture_goods
        .keys()
        .map(|culture| {
            (
                culture.clone(),
                culture_goods::CultureSample {
                    people: populations.get(culture).copied().unwrap_or(0),
                    year: start_date.year,
                    month: start_date.month,
                },
            )
        })
        .collect();
    Ok(())
}

/// Fill a monastery's empty places from the peasants without work (CK-707), replay the local opening year and finish the startup state,
/// in scenario order. The handoff carries the staffing reports of the final hands. `people` holds the scenario's seed and the
/// named people.
///
/// # Errors
/// Rejects wrong or dirty structural inputs, replay failures and finalizer errors
/// without changing the original state.
pub fn complete_stage_a(
    rules: &Rules,
    data: &ScenarioEconomy,
    locations: &[StartLocation],
    start: Date,
    people: &OpeningPeople<'_>,
    state: &mut EconomyState,
) -> Result<(StageAHandoff, Vec<PlaceLedger>), DataError> {
    let inputs = locations
        .iter()
        .map(|location| StageAInput {
            place_id: &location.id,
            land: &location.land,
            latitude_e4: location.latitude_e4,
        })
        .collect::<Vec<_>>();
    let mut next = state.clone();
    fill_house_places(rules, data, locations, start, people, &mut next)?;
    for place in &mut next.places {
        // Salting goes by this order through the year before the start, and in play until the place's first look (CK-835).
        place.salted_meat_orders = crate::opening_fresh_food::opening_salted_orders(rules, place)?;
        place.opening_food.clear();
    }
    let mut result = replay_world(rules, &mut next, start, &inputs)?;
    result.0.staffing = opening_staffing_report(rules, &next)?;
    for (place, location) in next.places.iter_mut().zip(locations) {
        finish_wages(rules, place, location, start.year, start.month)?;
    }
    finish_world(rules, data, &mut next, Date { hour: 12, ..start })?;
    *state = next;
    Ok(result)
}

/// Assign fuel comfort and initialize cold coverage from the completed holdings.
/// With no explicit weather, use the remainder of each place's normal month.
///
/// # Errors
/// Invalid fuel holdings or arithmetic leave the entire state unchanged.
pub fn finalize_opening_cold(
    rules: &Rules,
    state: &mut EconomyState,
    first_day_degree_hours: Option<&BTreeMap<String, u64>>,
) -> Result<(), DataError> {
    let mut next = state.clone();
    let normal_hours;
    let hours = if let Some(hours) = first_day_degree_hours {
        hours
    } else {
        normal_hours = next
            .places
            .iter()
            .map(|place| {
                let month = place.dh_months.first().copied().unwrap_or(0);
                let days = place.dh_month_days.first().copied().unwrap_or(0);
                let remaining = days.saturating_sub(place.dh_days_now);
                let hours = month
                    .saturating_sub(place.dh_month_now)
                    .checked_div(u64::from(remaining))
                    .unwrap_or(0);
                (place.id.clone(), hours)
            })
            .collect();
        &normal_hours
    };
    let locks = crate::contracts::PlaceEstateLocks::default();
    for place in &mut next.places {
        fuel::assign_comfort_with_locks(rules, place, &locks)?;
    }
    initialize_cold_coverage(rules, &mut next, hours)?;
    *state = next;
    Ok(())
}

#[cfg(test)]
#[path = "opening_operations/tests.rs"]
mod tests;
