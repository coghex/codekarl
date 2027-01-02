//! A craft workshop's own store: room for two months of its work, and the main good that fills it (CK-657).

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

use crate::{
    BuildingState, BuildingType, DataError, Recipe, Rules,
    daily_rounding::Direction,
    fractions::{Fraction, as_rational},
    is_craft_workshop, missing_data,
};

/// A workshop has room for this many days of full work by all its standing levels.
const ROOM_DAYS: u128 = 61;

fn overflow() -> DataError {
    missing_data("workshop.store".into(), "workshop store overflow")
}

/// The units of `good` that [`ROOM_DAYS`] of full work make, rounded up. Zero for every other building and good.
pub(crate) fn made_room(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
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
pub(crate) fn best_output(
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
    for need in crate::recipe_batch::requirements(rules, method, recipe)? {
        batch += match &need.input {
            crate::supply::Input::Good(good) => need.per_batch * BigInt::from(prices[*good]),
            crate::supply::Input::Class { id, quality } => {
                let cheapest =
                    crate::rules_data::class_ranking(rules, &prices, id, quality, false)?
                        .first()
                        .copied()
                        .ok_or_else(|| missing_data("workshop.store".into(), "empty class"))?;
                let good = &rules.goods[cheapest];
                let supplied = BigInt::from(good.category_supplied(id, 1))
                    * BigInt::from(quality.get(&good.id).copied().unwrap_or(1000));
                need.per_batch * BigInt::from(prices[cheapest])
                    / ExactRatio::new(supplied, 1_000_000.into())
            }
            crate::supply::Input::BuildingClass(_) => {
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

/// The units of `good` that the workshop's own store would take now. Room held for its other goods is taken; room held for
/// this good is its own.
fn own_room(rules: &Rules, building: &BuildingState, good: usize) -> Result<u64, DataError> {
    crate::stock_receipts::own_make_room(rules, building, good)
}

/// The thousandths of `good` that the workshop may still plan to make: its room, less the carried fractions of the workshop
/// and of each level, and what is `planned` already.
pub(crate) fn room_left_milli(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
    planned: &BTreeMap<u32, u64>,
) -> Result<Fraction, DataError> {
    let id = key(good)?;
    let taken = u128::from(carried(rules, building, good))
        + u128::from(planned.get(&id).copied().unwrap_or(0));
    let left = (u128::from(own_room(rules, building, good)?) * 1000).saturating_sub(taken);
    let unposted = unposted(building, id)?;
    Ok(Fraction::integer(left)
        .sub(&unposted)
        .unwrap_or_else(|| Fraction::integer(0)))
}

/// The thousandths of each main good that the forecast of the coming month, for pay and pausing, may add to the store of a
/// craft workshop; empty for any other building. What the forecast has set aside from the stock still takes its room.
pub(crate) fn forecast_room(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
) -> Result<BTreeMap<usize, ExactRatio>, DataError> {
    let mut room = BTreeMap::new();
    if !is_craft_workshop(&building.kind) {
        return Ok(room);
    }
    let aside = building
        .recipe_state
        .held_room
        .iter()
        .map(|(&good, &units)| Some((good, units.checked_mul(1000)?)))
        .collect::<Option<BTreeMap<_, _>>>()
        .ok_or_else(overflow)?;
    for (good, _) in definition
        .methods
        .iter()
        .flat_map(|method| &method.recipes)
        .filter_map(|recipe| main_good(rules, recipe))
    {
        let left = room_left_milli(rules, building, good, &aside)?;
        room.insert(good, as_rational(&left));
    }
    Ok(room)
}

fn key(good: usize) -> Result<u32, DataError> {
    u32::try_from(good).map_err(|_| overflow())
}

/// What each level has made of a good past its last whole thousandth, together.
fn unposted(building: &BuildingState, good: u32) -> Result<Fraction, DataError> {
    building
        .recipe_state
        .monthly_outputs
        .values()
        .filter_map(|goods| goods.get(&good))
        .try_fold(Fraction::integer(0), |sum, level| {
            level.unposted().map(|part| sum.add(&part))
        })
        .ok_or_else(overflow)
}

/// The thousandths of a good that the building has made and not delivered yet: less than a unit, and each level's odd part.
pub(crate) fn undelivered(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<Fraction, DataError> {
    let carried = Fraction::integer(u128::from(carried(rules, building, good)));
    Ok(carried.add(&unposted(building, key(good)?)?))
}

/// The least whole number that is not under `value`.
pub(crate) fn rounded_up(value: &Fraction) -> Result<u64, DataError> {
    let (whole, rest) = value.numerator.divmod(&value.denominator);
    whole
        .to_u128()
        .and_then(|whole| u64::try_from(whole).ok())
        .and_then(|whole| whole.checked_add(u64::from(!rest.is_zero())))
        .ok_or_else(overflow)
}

fn carried(rules: &Rules, building: &BuildingState, good: usize) -> u64 {
    building
        .recipe_state
        .output_milli
        .get(&rules.goods[good].id)
        .copied()
        .unwrap_or(0)
}

/// The day's work that the room for the recipe's main good allows; `None` for a building that is not a craft workshop.
pub(crate) fn work_for_room(
    rules: &Rules,
    building: &BuildingState,
    recipe: &Recipe,
    planned: &BTreeMap<u32, u64>,
) -> Result<Option<Fraction>, DataError> {
    if !is_craft_workshop(&building.kind) {
        return Ok(None);
    }
    let Some((good, milli)) = main_good(rules, recipe) else {
        return Ok(None);
    };
    let left = room_left_milli(rules, building, good, planned)?;
    Ok(Some(left.mul(&Fraction::ratio(
        u128::from(recipe.work_milli),
        u128::from(milli) * 1000,
    ))))
}

/// Add the main good of `batches` to `planned`, in thousandths rounded up.
pub(crate) fn add_planned(
    rules: &Rules,
    recipe: &Recipe,
    batches: &Fraction,
    planned: &mut BTreeMap<u32, u64>,
) -> Result<(), DataError> {
    let Some((good, milli)) = main_good(rules, recipe) else {
        return Ok(());
    };
    let made = batches.mul(&Fraction::integer(u128::from(milli)));
    let whole = rounded_up(&made)?;
    let total = planned.entry(key(good)?).or_default();
    *total = total.checked_add(whole).ok_or_else(overflow)?;
    Ok(())
}

/// Hold the room that the `planned` main goods will need when they are delivered: `outputs`, the thousandths that each level
/// makes, are posted with the level's own rounding, as the delivery will do. Shortages can only make them fewer.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn hold_room(
    rules: &Rules,
    building: &mut BuildingState,
    planned: &BTreeMap<u32, u64>,
    outputs: &BTreeMap<u32, BTreeMap<String, Fraction>>,
) -> Result<(), DataError> {
    let mut held = BTreeMap::new();
    for &good in planned.keys() {
        let index = usize::try_from(good).map_err(|_| overflow())?;
        let id = &rules.goods[index].id;
        let mut milli = carried(rules, building, index);
        for (level, goods) in outputs {
            let Some(amount) = goods.get(id) else {
                continue;
            };
            let mut round = building
                .recipe_state
                .monthly_outputs
                .get(level)
                .and_then(|goods| goods.get(&good))
                .cloned()
                .unwrap_or_default();
            milli = round
                .add_fraction(amount, Direction::Down)
                .and_then(|posted| milli.checked_add(posted))
                .ok_or_else(overflow)?;
        }
        let units = milli / 1000;
        if units > 0 {
            held.insert(good, units);
        }
    }
    building.recipe_state.held_room = held;
    Ok(())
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

/// Whether less than half the room for the main good of any of its working methods is free, so that no level is added.
///
/// # Errors
/// Returns an error if the building or its method does not fit the rules, or a total overflows.
pub fn crowded(rules: &Rules, building: &BuildingState) -> Result<bool, DataError> {
    if !is_craft_workshop(&building.kind) {
        return Ok(false);
    }
    let definition = rules
        .buildings
        .iter()
        .find(|definition| definition.id == building.kind)
        .ok_or_else(|| missing_data("workshop.store".into(), "unknown workshop"))?;
    for (method, _) in definition
        .methods
        .iter()
        .zip(&building.method_levels)
        .filter(|(_, levels)| **levels > 0)
    {
        for recipe in &method.recipes {
            let Some((good, _)) = main_good(rules, recipe) else {
                continue;
            };
            let cap = crate::daily_capacity::good_cap(rules, building, good)?;
            if u128::from(own_room(rules, building, good)?) * 2 < u128::from(cap) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
