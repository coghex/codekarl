//! What the hungry ate out of a building before it could spoil, for the one night until the next pass of spoilage (CK-832).
//!
//! The units are gone from the store. The next pass still reckons the loss of the whole that lay there in the evening, and of that loss
//! they are a part that has already left. So the owners and the workers lose no more by it than they would have.

use super::{daily_loss_with_stack, effective_rate, multiplier};
use crate::daily_recipe::keeping::is_fresh;
pub use crate::state_records::spoilage::EatenEarly;
pub(crate) use crate::state_records::spoilage::Opened;
#[cfg(test)]
use ck_sim::{Canonical, Reader, encode_length};

/// Whether every row is of a fresh food, with units and no more age than they can have.
pub(crate) fn valid(eaten: &EatenEarly, goods: &[crate::Good]) -> bool {
    eaten.0.iter().all(|(&good, opened)| {
        let good = usize::try_from(good).ok().and_then(|good| goods.get(good));
        good.is_some_and(is_fresh) && opened.possible()
    })
}

/// One pass of spoilage over a building's own units of a good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NightLoss {
    /// The units that lay there with those that were eaten early.
    pub whole: u64,
    /// The loss that is reckoned on them.
    pub reckoned: u64,
    /// The units that leave the store now.
    pub lost: u64,
    /// The age of what is left.
    pub age: u128,
}

/// The loss of `stock` units of this age beside what was eaten early of them. `pile` belongs to both together.
#[must_use]
pub fn night_loss(
    stock: u64,
    pile: (u64, u32),
    age: u128,
    rate: u32,
    early: Opened,
) -> Option<NightLoss> {
    let whole = stock.checked_add(early.units)?;
    let all_age = age.checked_add(early.age)?;
    let (reckoned, rest) = daily_loss_with_stack(whole, pile, all_age, rate)?;
    let lost = reckoned.saturating_sub(early.units);
    let nothing_left = reckoned < early.units || lost == stock;
    Some(NightLoss {
        whole,
        reckoned,
        lost,
        age: if nothing_left { 0 } else { rest },
    })
}

/// What the next pass of spoilage would take, as things stand, of the units of a good that a building holds as its own. The caps are those
/// that the pass itself goes by.
pub(crate) fn coming_loss(
    rules: &crate::Rules,
    building: &crate::BuildingState,
    definition: &crate::BuildingType,
    good: usize,
    caps: &impl crate::ReceiptCaps,
) -> Option<u64> {
    let key = u32::try_from(good).ok()?;
    let recipe = &building.recipe_state;
    let (stock, age) = match &building.storehouse_accounts {
        Some(accounts) => (*accounts.communal.get(good)?, &recipe.communal_spoilage),
        None => (*building.stock.get(good)?, &recipe.stock_spoilage),
    };
    let early = recipe.eaten_early.get(key);
    let rate = effective_rate(
        rules.goods[good].spoil_ppm,
        multiplier(&definition.spoil_pm, &rules.goods[good]).ok()?,
        building.condition.value,
    )?;
    let pile = crate::open_stack(rules, building, good, early.units, caps).ok()?;
    Some(night_loss(stock, pile, age.get(key), rate, early)?.lost)
}

#[cfg(test)]
#[path = "eaten_early_tests.rs"]
mod tests;
