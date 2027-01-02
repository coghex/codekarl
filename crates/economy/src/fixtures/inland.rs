//! A place with no sea.

#![expect(
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use crate::{
    BuildingState, CounterBuckets, PlaceState, PlaceTrade, PlaceWaters, PopState, Rules, food_plan,
    good_market, security,
};

pub fn inland_place(
    rules: &Rules,
    pops: Vec<PopState>,
    mut buildings: Vec<BuildingState>,
) -> PlaceState {
    let goods = rules.goods.len();
    for building in &mut buildings {
        if let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind)
            && !definition.methods.is_empty()
            && building.method_levels.len() != definition.methods.len()
        {
            building.method_levels = vec![0; definition.methods.len()];
            building.method_levels[0] = building.levels;
        }
    }
    PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: crate::state_records::supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "inland".to_owned(),
        pops,
        buildings,
        prices_milli: rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect(),
        prepared_m2: 0,
        development_pm: 0,
        price_drift_carries: vec![0; goods],
        dh_months: vec![0; 12],
        dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
        dh_month_now: 0,
        dh_days_now: 0,
        waters: PlaceWaters::default(),
        last_market_orders: None,
        counters: CounterBuckets::default(),
        trade: PlaceTrade::default(),
        security: security::PlaceRecord::default(),
        dug_ground: Vec::new(),
        opening_food: Vec::new(),
        food_day: food_plan::FoodDay::default(),
        salted_meat_orders: 0,
    }
}
