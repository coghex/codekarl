//! What the people of a place can eat of a year's food (CK-715).

use super::{DataError, Rules, missing_data};
use crate::{
    spoilage,
    start_levels::{KEEPS_DAYS, MONTH_DAYS, YEAR_DAYS, by_month},
};

/// The food a person needs in a year.
pub(super) const YEAR_KCAL: u128 = 2400 * YEAR_DAYS;

/// What a trial division of a place makes, as far as its people can eat it, and what they need in a year, in kcal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Division {
    pub(crate) food: u128,
    pub(crate) need: u128,
}

impl Division {
    /// Count the food in `made`, a year's units of every good by its index, for people who need `need`: fresh food in the
    /// month it comes and no further than that month's part of the need, and food that keeps as far as they may hold it.
    pub(crate) fn of(rules: &Rules, made: &[u128], need: u128) -> Result<Self, DataError> {
        let people = need / YEAR_KCAL;
        let (mut food, mut fresh) = (0_u128, [0_u128; 12]);
        for (good, units) in rules.goods.iter().zip(made) {
            if good.kcal == 0 || *units == 0 {
                continue;
            }
            let kcal = u128::from(good.kcal);
            let days = spoilage::keep_days(good.spoil_ppm).ok_or_else(|| {
                missing_data(format!("goods.{}.spoil_ppm", good.id), "invalid rate")
            })?;
            if days.is_some_and(|days| days < KEEPS_DAYS) {
                for (total, units) in fresh.iter_mut().zip(by_month(rules, &good.id, *units)) {
                    *total += units * kcal;
                }
            } else {
                let room = u128::from(good.pop_limit_milli).saturating_mul(people) / 1000;
                food += room.min(*units) * kcal;
            }
        }
        for (fresh, days) in fresh.iter().zip(MONTH_DAYS) {
            food += (need.saturating_mul(u128::from(days)) / YEAR_DAYS).min(*fresh);
        }
        Ok(Self { food, need })
    }

    pub(super) const fn short(self) -> u128 {
        self.need.saturating_sub(self.food)
    }

    /// Whether the levels that lead from the division `last` to this one are kept: the place makes its need, or both are
    /// short and this one by less.
    pub(crate) const fn follows(self, last: Self) -> bool {
        self.short() == 0 || self.short() < last.short()
    }
}

#[cfg(test)]
#[path = "months_food_tests.rs"]
mod tests;
