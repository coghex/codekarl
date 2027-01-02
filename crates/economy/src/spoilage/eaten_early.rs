//! What the hungry ate out of a building before it could spoil, for the one night until the next pass of spoilage (CK-832).
//!
//! The units are gone from the store. The next pass still reckons the loss of the whole that lay there in the evening, and of that loss
//! they are a part that has already left. So the owners and the workers lose no more by it than they would have.

use super::{SCALE, daily_loss_with_stack, effective_rate, multiplier};
use crate::daily_recipe::keeping::is_fresh;
use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use std::collections::BTreeMap;

/// Units of a good that were opened in the evening, and the spoilage age that went with them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Opened {
    pub units: u64,
    pub(crate) age: u128,
}

/// What was opened of a building's own fresh food since the last pass of spoilage, by good. It is no stock: it has no worth and takes no
/// room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EatenEarly(BTreeMap<u32, Opened>);

impl EatenEarly {
    /// Whether nothing was opened.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What was opened of a good. Nothing if there is no record of it.
    #[inline]
    #[must_use]
    pub fn get(&self, good: u32) -> Opened {
        self.0.get(&good).copied().unwrap_or_default()
    }

    /// Add units of a good and their age. None if a sum overflows, which leaves the record as it was.
    pub fn add(&mut self, good: u32, units: u64, age: u128) -> Option<()> {
        if units > 0 {
            let opened = self.get(good);
            let opened = Opened {
                units: opened.units.checked_add(units)?,
                age: opened.age.checked_add(age)?,
            };
            self.0.insert(good, opened);
        }
        Some(())
    }

    /// Whether every row is of a fresh food, with units and no more age than they can have.
    pub(crate) fn valid(&self, goods: &[crate::Good]) -> bool {
        self.0.iter().all(|(&good, opened)| {
            let good = usize::try_from(good).ok().and_then(|good| goods.get(good));
            good.is_some_and(is_fresh) && opened.possible()
        })
    }
}

impl Opened {
    fn possible(self) -> bool {
        self.units > 0 && self.age <= (u128::from(self.units) + 1) * SCALE
    }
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

impl Canonical for EatenEarly {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        encode_length(self.0.len(), out)?;
        for (&good, opened) in &self.0 {
            if !opened.possible() {
                return Err(bad_row());
            }
            good.encode(out)?;
            opened.units.encode(out)?;
            opened.age.encode(out)?;
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let mut rows = BTreeMap::new();
        for _ in 0..input.length()? {
            let good = u32::decode(input)?;
            let opened = Opened {
                units: u64::decode(input)?,
                age: u128::decode(input)?,
            };
            let ordered = rows.last_key_value().is_none_or(|(&last, _)| last < good);
            if !ordered || !opened.possible() {
                return Err(bad_row());
            }
            rows.insert(good, opened);
        }
        Ok(Self(rows))
    }
}

fn bad_row() -> CanonicalError {
    CanonicalError::BadTag {
        ty: "food eaten early",
        tag: 0,
    }
}

#[cfg(test)]
#[path = "eaten_early_tests.rs"]
mod tests;
