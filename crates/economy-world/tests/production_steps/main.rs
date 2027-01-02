//! Steps of production beside those of another crate, where a test proves both (CK-927).

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]

mod boat_supply;
mod bone_boiling;
mod business_value;
mod cached_draws;
mod camp_opening;
mod cap_table;
mod church_light;
mod collapse_storage;
mod estate_forecasts;
mod estate_release;
mod food_receipts;
mod fuel_stacks;
mod growing_fields;
mod imported_goods;
mod iron_works;
mod last_make;
mod manure_drying;
mod miller_pay;
mod noble_rent;
mod opening_levels;
mod opening_stores;
mod pause_profits;
mod raw_tool_factors;
mod repair_attendance;
mod saved_feed;
mod soap;
mod spoilage_holdings;
mod storage_opening;
mod supply_cache;
mod to_order;
mod trip_food;
mod turf_ranks;
mod upkeep_parity;
mod upkeep_reload;
mod vehicle_builds;
mod workers_part;
mod workers_share;
mod workshop_owners;
mod workshop_stocks;
mod workshop_store;
mod workshop_wood;
