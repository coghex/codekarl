//! Steps of herds and upkeep beside those of another crate, where a test proves both (CK-928).

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]

mod boat_wear;
mod fed_animals;
mod footprints;
mod market_herds;
mod month_rows;
mod shared_rows;
mod status_herds;
mod storehouse_upkeep;
mod upkeep_schedules;
