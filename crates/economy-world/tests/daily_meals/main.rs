//! Tests of the meals of whole days. They came from test modules of `ck-economy` (CK-926).

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]

mod church_light;
mod clientship_hospitality;
mod contract_data_estate_settlement;
mod culture_goods;
mod daily_food;
mod daily_stage_recipe_reservations;
mod emergency_butchering;
mod inland_diet;
mod owner_turn;
mod satisfaction;
mod step_errors;
mod supply_cache;
mod tallow;
