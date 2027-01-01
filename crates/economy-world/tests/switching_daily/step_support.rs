//! Run the day for the plans of a test.

use super::*;

pub(super) fn step_at(
    rules: &Rules,
    state: &mut EconomyState,
    land: &LandCounts,
    date: Date,
    prices: u64,
) -> crate::ProductionLedger {
    // Settlement witnesses explicitly stage their candidate; cadence is covered separately.
    let place = &mut state.places[0];
    let price_vector = vec![prices; rules.goods.len()];
    for index in 0..place.buildings.len() {
        if place.buildings[index].planned_move.is_some() {
            continue;
        }
        let look = look_in_year_with_test_offers(
            rules,
            place,
            land,
            index,
            date.month,
            Some(date.year),
            &price_vector,
            &BTreeMap::new(),
        )
        .unwrap();
        if let Some(answer) = look.answer {
            let entry = &look.moves[answer];
            let fallback = MovePlan {
                ore_claims: Vec::new(),
                sources: vec![entry.level],
                grounds: vec![entry.ground.clone()],
                feeders: Vec::new(),
            };
            let selected = entry.plan.as_ref().unwrap_or(&fallback);
            let building = &place.buildings[index];
            let sources = selected
                .sources
                .iter()
                .map(|number| {
                    let record = building
                        .level_records
                        .iter()
                        .find(|record| record.number == *number)
                        .unwrap();
                    crate::PlannedSource {
                        number: record.number,
                        method: record.method,
                        ground: record.ground.clone(),
                    }
                })
                .collect();
            place.buildings[index].planned_move = Some(crate::PlannedMove {
                ore_claims: Vec::new(),
                records_version: building.records_version,
                sources,
                target: u32::try_from(entry.method).unwrap(),
                grounds: selected.grounds.clone(),
                feeders: Vec::new(),
                downsize: None,
            });
        }
    }
    apply_plans(rules, state, land, date, prices)
}

pub(super) fn apply_plans(
    rules: &Rules,
    state: &mut EconomyState,
    land: &LandCounts,
    date: Date,
    prices: u64,
) -> crate::ProductionLedger {
    let place_id = state.places[0].id.clone();
    let building_count = state.places[0].buildings.len();
    for pop in &mut state.places[0].pops {
        pop.employment
            .resize(building_count, crate::Employment::default());
    }
    crate::tests::prepare_test_people(&mut state.places[0]);
    let current_prices: Vec<_> = state.places[0]
        .prices_milli
        .iter()
        .zip(&rules.goods)
        .map(|(&price, good)| price.clamp(1, good.base_price * 5000))
        .collect();
    crate::rehydrate_market_prices(rules, state).unwrap();
    state.places[0].prices_milli = current_prices;
    state.places[0].month_opening_prices_milli.fill(prices);
    crate::fixtures::save_fixture_prices(state);
    crate::run_daily_economy_with_land(
        rules,
        state,
        date,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::from([(place_id, land.clone())]),
    )
    .unwrap()
}

pub(super) fn step(
    rules: &Rules,
    state: &mut EconomyState,
    land: &LandCounts,
    date: Date,
) -> crate::ProductionLedger {
    step_at(rules, state, land, date, 1)
}

pub(super) fn held(state: &EconomyState, good: usize) -> u64 {
    let place = &state.places[0];
    place.pops.iter().map(|p| p.stock[good]).sum::<u64>()
        + place.buildings.iter().map(|b| b.stock[good]).sum::<u64>()
}

pub(super) fn methods(state: &EconomyState, building: usize) -> Vec<u32> {
    state.places[0].buildings[building]
        .level_records
        .iter()
        .map(|record| record.method)
        .collect()
}

/// Let nobody eat the herd's milk and meat. The hungry people of the fixture would be fed by them better than by the fish that
/// one of the herd's levels is to move to (CK-781).
pub(super) fn without_herd_food(rules: &mut Rules) {
    for id in ["cow_milk", "beef", "mutton"] {
        let good = good_at(rules, id);
        rules.goods[good].kcal = 0;
    }
}
