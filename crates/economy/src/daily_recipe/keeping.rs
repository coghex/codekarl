//! Keeping recipes: those that make food that keeps out of fresh food, which is evening work (CK-792).

use super::Rules;
use crate::{Good, Method, Recipe, RecipeInput, spoilage, start_levels::KEEPS_DAYS};

/// The hour of the day at which stock-backed recipes are planned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hour {
    /// The morning's plan and the pass after the market: every recipe but the keeping ones.
    Noon,
    /// After supper: the keeping recipes alone.
    Evening,
}

impl Hour {
    pub(crate) fn works(self, rules: &Rules, recipe: &Recipe) -> bool {
        is_keeping(rules, recipe) == (self == Self::Evening)
    }
}

/// Whether a recipe's main input from stock is fresh food and it makes food that is not. A by-product does not decide it.
pub(crate) fn is_keeping(rules: &Rules, recipe: &Recipe) -> bool {
    let makes_kept_food = recipe.outputs_milli.keys().any(|id| {
        let made = rules.goods.iter().find(|good| good.id == *id);
        made.is_some_and(|good| good.kcal > 0 && !is_fresh(good))
    });
    if !makes_kept_food {
        return false;
    }
    let mut members = rules
        .goods
        .iter()
        .filter(|good| match &recipe.input {
            RecipeInput::Good(id) => good.id == *id,
            RecipeInput::Class(id) => good.category_supplied(id, 1) > 0,
            _ => false,
        })
        .peekable();
    members.peek().is_some() && members.all(is_fresh)
}

pub(crate) fn has_keeping(rules: &Rules, method: &Method) -> bool {
    method
        .recipes
        .iter()
        .any(|recipe| is_keeping(rules, recipe))
}

/// Food that keeps for fewer than thirty days.
pub(crate) fn is_fresh(good: &Good) -> bool {
    good.kcal > 0
        && matches!(spoilage::keep_days(good.spoil_ppm), Some(Some(days)) if days < KEEPS_DAYS)
}
