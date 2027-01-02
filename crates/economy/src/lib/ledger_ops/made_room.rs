//! The room that a craft workshop has for what it makes, and the main good that fills it (CK-657).

use crate::building_records::BuildingState;
use crate::core_errors::DataError;
use crate::ledger_ops::requirements;
use crate::method_rules::Recipe;
use crate::ownership_shares::is_craft_workshop;
use crate::rules_data::{Rules, class_ranking, missing_data};
use crate::state_records::supply::Input;
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

/// A workshop has room for this many days of full work by all its standing levels.
pub(crate) const ROOM_DAYS: u128 = 61;

/// The error for a store of a workshop whose amounts overflow.
#[must_use]
pub fn overflow() -> DataError {
    missing_data("workshop.store".into(), "workshop store overflow")
}

/// The units of `good` that `ROOM_DAYS` of full work make, rounded up. Zero for every other building and good.
///
/// # Errors
/// Returns an error for an unknown good or workshop, a recipe without work, or an amount that overflows.
pub fn made_room(rules: &Rules, building: &BuildingState, good: usize) -> Result<u64, DataError> {
    if !is_craft_workshop(&building.kind) {
        return Ok(0);
    }
    let id = &rules
        .goods
        .get(good)
        .ok_or_else(|| missing_data("workshop.store".into(), "unknown good"))?
        .id;
    let definition = rules
        .buildings
        .iter()
        .find(|definition| definition.id == building.kind)
        .ok_or_else(|| missing_data("workshop.store".into(), "unknown workshop"))?;
    let mut room = 0_u64;
    for (method, &levels) in definition.methods.iter().zip(&building.method_levels) {
        let places = method
            .producer
            .as_ref()
            .and_then(|producer| method.jobs.iter().find(|job| &job.id == producer))
            .map_or(0, |job| u128::from(job.places));
        let mut most = 0_u64;
        for recipe in &method.recipes {
            let Some(&output) = recipe.outputs_milli.get(id) else {
                continue;
            };
            // places x 1000 / work_milli batches a day, each of output / 1000 units.
            let made = [u128::from(levels), places, u128::from(output)]
                .into_iter()
                .try_fold(ROOM_DAYS, u128::checked_mul)
                .filter(|_| recipe.work_milli > 0)
                .ok_or_else(overflow)?
                .div_ceil(u128::from(recipe.work_milli));
            most = most.max(u64::try_from(made).map_err(|_| overflow())?);
        }
        room = room.checked_add(most).ok_or_else(overflow)?;
    }
    Ok(room)
}

/// The volume of [`made_room`] for every good that is not stacked outside.
pub(crate) fn made_room_ml(rules: &Rules, building: &BuildingState) -> Result<u128, DataError> {
    if !is_craft_workshop(&building.kind) {
        return Ok(0);
    }
    let mut volume = 0_u128;
    for (index, good) in rules.goods.iter().enumerate() {
        if !good.stacked_outside {
            volume = u128::from(made_room(rules, building, index)?)
                .checked_mul(u128::from(good.volume_ml))
                .and_then(|room| volume.checked_add(room))
                .ok_or_else(overflow)?;
        }
    }
    Ok(volume)
}

/// The recipe's output worth most in one batch at base prices; a tie goes to the earlier good in the rules.
#[must_use]
pub fn main_good(rules: &Rules, recipe: &Recipe) -> Option<(usize, u64)> {
    best_output(rules, recipe, |_| true)
}

/// [`main_good`] among the outputs that `counts`.
pub fn best_output(
    rules: &Rules,
    recipe: &Recipe,
    counts: impl Fn(&crate::Good) -> bool,
) -> Option<(usize, u64)> {
    let mut best: Option<(u128, usize, u64)> = None;
    for (index, good) in rules
        .goods
        .iter()
        .enumerate()
        .filter(|(_, good)| counts(good))
    {
        let Some(&milli) = recipe.outputs_milli.get(&good.id) else {
            continue;
        };
        let worth = u128::from(milli) * u128::from(good.base_price);
        if milli > 0 && best.is_none_or(|(most, _, _)| worth > most) {
            best = Some((worth, index, milli));
        }
    }
    best.map(|(_, index, milli)| (index, milli))
}

/// The workshop's main good, and what the materials of one unit cost at base prices, in milli-price units: each class at its
/// cheapest member, rounded once. It never changes in a game, so a store that fills and empties sums to nothing.
pub(crate) fn main_good_cost(rules: &Rules, kind: &str) -> Result<Option<(usize, u64)>, DataError> {
    let Some((method, recipe)) = rules
        .buildings
        .iter()
        .filter(|definition| definition.id == kind && is_craft_workshop(kind))
        .flat_map(|definition| &definition.methods)
        .find_map(|method| method.recipes.first().map(|recipe| (method, recipe)))
    else {
        return Ok(None);
    };
    let Some((main, milli)) = main_good(rules, recipe) else {
        return Ok(None);
    };
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let mut batch = ExactRatio::ZERO;
    for need in requirements(rules, method, recipe)? {
        batch += match &need.input {
            Input::Good(good) => need.per_batch * BigInt::from(prices[*good]),
            Input::Class { id, quality } => {
                let cheapest = class_ranking(rules, &prices, id, quality, false)?
                    .first()
                    .copied()
                    .ok_or_else(|| missing_data("workshop.store".into(), "empty class"))?;
                let good = &rules.goods[cheapest];
                let supplied = BigInt::from(good.category_supplied(id, 1))
                    * BigInt::from(quality.get(&good.id).copied().unwrap_or(1000));
                need.per_batch * BigInt::from(prices[cheapest])
                    / ExactRatio::new(supplied, 1_000_000.into())
            }
            Input::BuildingClass(_) => {
                return Err(missing_data(
                    "workshop.store".into(),
                    "a recipe uses no building class",
                ));
            }
        };
    }
    // Milli-price for each unit, from the price of a batch of `milli` thousandths.
    let unit = batch * BigInt::from(1_000_000) / BigInt::from(milli);
    let unit = u64::try_from(unit.round().to_integer()).map_err(|_| overflow())?;
    Ok(Some((main, unit)))
}

/// The volume that held room takes in the store.
#[must_use]
pub fn held_ml(rules: &Rules, building: &BuildingState) -> u128 {
    building
        .recipe_state
        .held_room
        .iter()
        .filter_map(|(&good, &units)| {
            let good = rules.goods.get(usize::try_from(good).ok()?)?;
            (!good.stacked_outside).then(|| u128::from(units) * u128::from(good.volume_ml))
        })
        .sum()
}

/// The units of `good` that held room counts as already in the store.
#[must_use]
pub fn held_units(building: &BuildingState, good: usize) -> u64 {
    u32::try_from(good)
        .ok()
        .and_then(|good| building.recipe_state.held_room.get(&good).copied())
        .unwrap_or(0)
}
