//! The fixture places and rules of the economy's tests, with those that run whole days. Hidden from the documentation: it is for tests.

pub mod meals;
pub mod tallow_homes;

pub use ck_economy_consumption::fixtures::{
    dest_place, dest_place_for_good, home_place, home_place_for_good, settle_the_rest, target,
};
pub use ck_economy_hiring::fixtures::{death_hours, month, return_to_an_abandoned_camp};
pub use ck_economy_market::fixtures::{assert_ck462_shipped_opening_parity, own_shops, position};
pub use ck_economy_test_support::*;

use crate::{EconomyState, Rules};

#[expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]
#[path = "full_day.rs"]
mod full_day;
pub use full_day::{MealMoment, household_meal_life, run_day_on};

/// Historical handoff for a hand-built test state with no opening imports.
#[must_use]
pub fn no_imports(rules: &Rules, state: &mut EconomyState) -> crate::opening_replay::StageAHandoff {
    // Hand-built trading fixtures provide current prices, but formerly did
    // not need a month-opening vector until settling prices. Imports need
    // all three derived vectors before that step, as a Stage A result has.
    for place in &mut state.places {
        if place.month_opening_prices_milli.is_empty() {
            place
                .month_opening_prices_milli
                .clone_from(&place.prices_milli);
        }
    }
    crate::opening_replay::StageAHandoff {
        rule_version: crate::opening_replay::OPENING_STOCKS_RULE_VERSION,
        places: state
            .places
            .iter()
            .map(|place| crate::opening_replay::StageAPlace {
                place_id: place.id.clone(),
                gross_produced: vec![0; rules.goods.len()],
                export_surplus: vec![0; rules.goods.len()],
            })
            .collect(),
        staffing: Vec::new(),
        herds: Vec::new(),
    }
}
