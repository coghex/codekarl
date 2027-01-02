//! Places with workshops and farms at work, for the tests of several crates. Hidden from the documentation: it is for tests only.

#![expect(
    missing_docs,
    clippy::must_use_candidate,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

pub mod boilers;
pub mod bone_boiling;
pub mod camps;
#[cfg(any(test, feature = "legacy-hunger"))]
pub mod capacity_review;
pub mod evening_keeping;
pub mod farm_plans;
pub mod home_fuel;
pub mod imported_goods;
pub mod indebted_monastery;
pub mod mill_farms;
pub mod mixed_rows;
pub mod opening_hands;
pub mod owner_order;
pub mod owner_shares;
pub mod payday_levels;
pub mod payday_month;
pub mod querns;
pub mod repeated_rows;
pub mod salters;
pub mod supply_support;

pub use ck_economy::fixtures::*;

use ck_economy::{PlaceState, Rules};

/// Sum the live date-keyed daily water draws for a short fixture interval.
#[expect(
    clippy::too_many_arguments,
    reason = "The fixture keeps the live draw's complete key."
)]
pub fn daily_water_factor_sum(
    seed: u64,
    place: &str,
    building: usize,
    level: u32,
    year: u16,
    month: u8,
    days: u64,
    good: &str,
    sigma: u16,
    good_sigma: u16,
    rough: u16,
) -> u128 {
    (1..=days)
        .map(|day| {
            crate::daily_production::carry_and_day_yields::catch_factor(
                seed,
                place,
                building,
                level,
                ck_sim::Date {
                    year,
                    month,
                    day: u8::try_from(day).unwrap(),
                    hour: 0,
                },
                good,
                sigma,
                good_sigma,
                rough,
            )
        })
        .sum()
}

/// What a building's plan keeps and wants at the place's prices.
pub fn building_wants(
    rules: &Rules,
    place: &PlaceState,
    building: usize,
) -> crate::state_records::supply::StockPlan {
    let mut view = place.clone();
    crate::supply::building_plan(rules, place, &mut view, building, &place.prices_milli)
        .unwrap()
        .unwrap()
}

/// How many handles a smithy still needs for its year, in thousandths rounded up.
pub fn handles_needed(rules: &Rules, place: &PlaceState, shop: usize) -> u64 {
    let plan = building_wants(rules, place, shop);
    let need = plan
        .choices
        .first()
        .map(|choice| &choice.need * num_bigint::BigInt::from(1000));
    need.map_or(0, |need| u64::try_from(need.ceil().to_integer()).unwrap())
}

/// Leaves a smithy with so little wood and bone that it needs this many handles, or less than one fewer.
pub fn handles_short(rules: &Rules, place: &mut PlaceState, shop: usize, handles: u64) {
    let [wood, bone] = ["hardwood", "bone"].map(|id| good(rules, id));
    place.buildings[shop].stock[wood] = 0;
    place.buildings[shop].stock[bone] = 0;
    while handles_needed(rules, place, shop) > (handles + 20) * 1000 {
        place.buildings[shop].stock[wood] += 1;
    }
    while handles_needed(rules, place, shop) > handles * 1000 {
        place.buildings[shop].stock[bone] += 2;
    }
    let needed = handles_needed(rules, place, shop);
    assert!(needed > (handles - 1) * 1000, "{needed}");
}
