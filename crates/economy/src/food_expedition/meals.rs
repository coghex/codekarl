//! The suppers that expeditions eat from their supplies.

use super::PackMeal;
use crate::{DataError, PlaceState, Rules, missing_data, trade_data::expedition::Expedition};

/// Meals occur at the start of the evening tick.
pub const SUPPER: u64 = 18;

/// The last completed meal when the clock is about to run `now`.
#[must_use]
pub fn last_supper_before(now: u64) -> Option<u64> {
    now.checked_sub(SUPPER + 1)
        .map(|from| from - from % 24 + SUPPER)
}

/// Count meals strictly after departure and through the actual home tick.
#[must_use]
pub fn supper_count(left: u64, home: u64) -> u64 {
    let through = |hour: u64| hour.checked_sub(SUPPER).map_or(0, |offset| offset / 24 + 1);
    through(home).saturating_sub(through(left))
}

/// Each expedition eats from its supplies at supper: a person-day each, whole goods opened as the pop's own eating does and
/// the part of a day not eaten kept for the next. When nothing to eat is left its supplies are gone, and it goes at half pace (T25).
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn feed(
    rules: &Rules,
    place: &mut PlaceState,
    now: u64,
) -> Result<Vec<(u64, PackMeal)>, DataError> {
    let mut meals = Vec::new();
    for expedition in &mut place.trade.expeditions {
        // A departure in this tick is still at home for the meal.
        if expedition.left >= now {
            continue;
        }
        meals.push((expedition.number, feed_one(rules, expedition, now)?));
    }
    Ok(meals)
}

/// One expedition's eating at the supper `now`.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn feed_one(
    rules: &Rules,
    expedition: &mut Expedition,
    now: u64,
) -> Result<PackMeal, DataError> {
    if now % 24 != SUPPER
        || expedition.left >= now
        || expedition.fed.is_some_and(|last| last >= now)
    {
        return Err(missing_data("trade.feed".into(), "invalid supper boundary"));
    }
    let meal = expedition
        .food
        .feed_traced(rules, &mut expedition.supplies)
        .ok_or_else(|| missing_data("trade.feed".into(), "invalid expedition food ledger"))?;
    expedition.fed = Some(now);
    expedition.refresh_food_pace(rules)?;
    Ok(meal)
}
