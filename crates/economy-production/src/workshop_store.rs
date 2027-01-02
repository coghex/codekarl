//! A craft workshop's own store: room for two months of its work, and the main good that fills it (CK-657).

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;

pub(crate) use crate::ledger_ops::made_room::best_output;
pub(crate) use crate::ledger_ops::made_room::main_good;
use crate::ledger_ops::made_room::overflow;
use crate::{
    BuildingState, BuildingType, DataError, Recipe, Rules,
    daily_rounding::Direction,
    fractions::{Fraction, as_rational},
    is_craft_workshop, missing_data,
};

/// The units of `good` that the workshop's own store would take now. Room held for its other goods is taken; room held for
/// this good is its own.
fn own_room(rules: &Rules, building: &BuildingState, good: usize) -> Result<u64, DataError> {
    crate::live_caps::own_make_room(rules, building, good)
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
