//! Whether a home has less food than the days it has to keep.

use crate::{DataError, PlaceState, Rules, missing_data, pop_market_holding};

/// With fewer days of food than this, a household bids for food only, plans trips for food only and pays for no repairs.
pub const FOOD_DAYS_KEPT: u64 = 20;

/// Whether a pop of `place` has less than [`FOOD_DAYS_KEPT`] days of food: what its store and its account hold in the market's
/// `supply` view, and its opened food.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn short_of_food(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
) -> Result<bool, DataError> {
    short_of_food_with(rules, place, supply, pop, None)
}

/// The same with what a stage has left of the home's `lots` in the buildings.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn short_of_food_with(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
    lots: Option<&crate::food_lots::FoodLots>,
) -> Result<bool, DataError> {
    let (food, line) = food_and_line(rules, place, supply, pop, lots)?;
    Ok(food < line)
}

/// The same for a pop whose day's burn is known, after subtracting already-drawn whole units (`deductions`) from the pop's food holdings.
///
/// # Errors
/// Returns an error for a pop that the place has not, or if a total overflows.
pub fn short_of_food_at_with_deductions(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    burn: u64,
    deductions: Option<&[crate::home_goods::HomeParts]>,
) -> Result<bool, DataError> {
    Ok(
        food_held_with_deductions(rules, place, place, pop, deductions)?
            < crate::food_plan::line(rules, place, pop, (burn, FOOD_DAYS_KEPT), None, deductions)?,
    )
}

/// The kcal a pop holds, opened food included, and the [`FOOD_DAYS_KEPT`] days it has to hold.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn food_and_line(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
    lots: Option<&crate::food_lots::FoodLots>,
) -> Result<(u128, u128), DataError> {
    let food = food_held(rules, place, supply, pop)?;
    let burn = crate::food_energy::household_burn(rules, place, pop)
        .ok_or_else(|| missing_data("swap.food".into(), "invalid cohort"))?
        .total;
    let line = crate::food_plan::line(rules, supply, pop, (burn, FOOD_DAYS_KEPT), lots, None)?;
    Ok((food, line))
}

/// The kcal a pop holds, opened food included.
fn food_held(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
) -> Result<u128, DataError> {
    food_held_with_deductions(rules, place, supply, pop, None)
}

fn food_held_with_deductions(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
    deductions: Option<&[crate::home_goods::HomeParts]>,
) -> Result<u128, DataError> {
    let overflow = || missing_data("swap.food".into(), "food total overflow");
    let opened = &place.pops[pop].consumption.pantry_kcal;
    let mut food = crate::food_plan::ready_pantry(rules, opened)
        .map(u128::from)
        .sum::<u128>();
    for (index, good) in rules.goods.iter().enumerate() {
        if good.kcal > 0 {
            let mut held = pop_market_holding(supply, pop, index)?;
            if let Some(drawn) = deductions.and_then(|rows| rows.get(index)) {
                let drawn = u128::from(drawn.units());
                held = held.checked_sub(drawn).ok_or_else(overflow)?;
            }
            food = held
                .checked_mul(u128::from(good.kcal))
                .and_then(|value| food.checked_add(value))
                .ok_or_else(overflow)?;
        }
    }
    Ok(food)
}
