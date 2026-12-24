//! What a term payment lacks, made up in the payer's other food (CK-718).

use super::{Direction, Resource, SettlementHost};

/// Units a term item still lacks, with the payer's value of one unit.
pub(super) struct Lacking {
    pub(super) resource: Resource,
    pub(super) units: u64,
    pub(super) value: u128,
}

const OVERFLOW: &str = "contract value overflow";

fn worth(units: u64, value: u128) -> Result<u128, &'static str> {
    u128::from(units).checked_mul(value).ok_or(OVERFLOW)
}

/// Makes up by value what `lacking` names, from the direction's value ahead and then from the payer's food, the one it holds most of
/// first. Returns the value no food covered: the arrears' value less the value ahead, and nothing where all is covered.
///
/// Where all is covered the last unit of food may go past it, and the rest is kept ahead. Where the food does not reach, it goes for
/// whole named units only, in the contract's order of items. So the value ahead stays under one unit of one food.
pub(super) fn make_up<H: SettlementHost>(
    assets: &mut H,
    payer: u64,
    receiver: u64,
    direction: &mut Direction,
    lacking: &[Lacking],
) -> Result<u128, &'static str> {
    let total = sum(lacking.iter().map(|item| worth(item.units, item.value)))?;
    if total == 0 {
        return Ok(0);
    }
    let ahead = direction.value_ahead;
    let mut foods = Vec::new();
    if ahead < total {
        for (resource, units) in assets.foods(payer)? {
            let value = assets.unit_value(payer, resource)?;
            if units > 0 && value > 0 {
                foods.push((resource, units, value, worth(units, value)?));
            }
        }
    }
    // The sort is stable, so equal values stay in the rules' order.
    foods.sort_by_key(|food| std::cmp::Reverse(food.3));
    let reach = sum(foods.iter().map(|food| Ok(food.3)))?
        .checked_add(ahead)
        .ok_or(OVERFLOW)?;
    let covered = if reach >= total {
        for item in lacking {
            settle(direction, item.resource, item.units)?;
        }
        total
    } else {
        let mut left = reach;
        for item in lacking {
            let units = u64::try_from(left / item.value).map_or(item.units, |n| n.min(item.units));
            settle(direction, item.resource, units)?;
            left -= worth(units, item.value)?;
        }
        reach - left
    };
    let mut given = 0_u128;
    let from_food = covered.saturating_sub(ahead);
    for (resource, units, value, _) in foods {
        if given >= from_food {
            break;
        }
        let wanted = (from_food - given).div_ceil(value);
        let units = u64::try_from(wanted).map_or(units, |n| n.min(units));
        if assets.transfer(payer, receiver, resource, units)? != units {
            return Err("contract food payment differs from what can be drawn");
        }
        given = given.checked_add(worth(units, value)?).ok_or(OVERFLOW)?;
    }
    direction.given_value = direction.given_value.checked_add(given).ok_or(OVERFLOW)?;
    direction.value_ahead = ahead
        .checked_add(given)
        .and_then(|value| value.checked_sub(covered))
        .ok_or(OVERFLOW)?;
    Ok(if covered == total {
        0
    } else {
        total - covered - direction.value_ahead
    })
}

fn sum(mut values: impl Iterator<Item = Result<u128, &'static str>>) -> Result<u128, &'static str> {
    values.try_fold(0_u128, |total, value| {
        total.checked_add(value?).ok_or(OVERFLOW)
    })
}

fn settle(direction: &mut Direction, resource: Resource, units: u64) -> Result<(), &'static str> {
    let item = direction
        .term
        .get_mut(resource)
        .ok_or("contract term missing")?;
    item.arrears = item
        .arrears
        .checked_sub(units)
        .ok_or("contract arrears overflow")?;
    Ok(())
}
