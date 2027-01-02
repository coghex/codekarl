//! One plan of the food that a place's homes can count on by each day, and of their grain (CK-894).
//!
//! Grain for people may be marked in the data by naming its food value as `unmilled_kcal` instead of `kcal`. It is then no meal until it is
//! milled: it feeds nobody at an ordinary supper, pays no wage as food and fills no provisions, though it keeps its food value for the last
//! resort and its price for trade. With no good marked nothing here is active, and all food works as it did.

use crate::{DataError, Good, RecipeInput, Rules, missing_data};

pub(crate) mod alms;
mod cover;
mod hold;
pub(crate) mod home;
mod joint;
#[cfg(test)]
pub(crate) mod reader_tests;
pub(crate) mod runs;
pub(crate) mod short;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod work;

pub use crate::state_records::food::Delivery;
pub use crate::state_records::food::Gap;
pub use crate::state_records::food::GrainPlace;
pub use crate::state_records::food::GrainSource;
pub use crate::state_records::food::GrainUse;
pub use crate::state_records::food::UsableGrain;
pub use alms::AlmsDay;
#[cfg(test)]
pub(crate) use hold::{Lot, Wear};
pub use home::HomePlan;
#[cfg(test)]
pub(crate) use home::kept_at;
pub use home::rate_in;
pub use home::{Kept, kept_with};
pub(crate) use home::{keep_grain, kept_after, line};
pub(crate) use short::{short_of_food, short_of_food_at_with_deductions};
pub(crate) use work::HomeWork;
#[cfg(test)]
pub(crate) use work::accept;
pub use work::{FoodDay, MilledBefore};
pub use work::{renew, tell};

/// What is opened in a pantry for ordinary meals, by good in kcal.
pub fn ready_pantry<'a>(rules: &'a Rules, pantry: &'a [u64]) -> impl Iterator<Item = u64> + 'a {
    let rows = rules.goods.iter().zip(pantry);
    rows.map(|(good, &opened)| good.ready_part(opened))
}

/// Whether any grain must be milled before it is eaten, and so whether homes plan their flour and their last resort.
#[must_use]
pub fn milling_active(rules: &Rules) -> bool {
    rules.goods.iter().any(Good::is_unmilled)
}

/// The class of the foods that grain is milled to.
const FLOUR: &str = "flour";

/// Checks that the grains marked with `unmilled_kcal` can be milled and that no diet asks for them: some recipe makes a flour of each that
/// is food and not marked itself, and some diet asks for that flour.
///
/// # Errors
/// Names the good or the diet and what is wrong with it.
pub(crate) fn check_marks(rules: &Rules) -> Result<(), DataError> {
    for good in rules.goods.iter().filter(|good| good.is_unmilled()) {
        let refuse = |problem: &str| {
            Err(missing_data(
                format!("goods.{}.unmilled_kcal", good.id),
                problem,
            ))
        };
        if good.kcal > 0 {
            return refuse("a good names either kcal or unmilled_kcal");
        }
        if !good.tags.iter().any(|tag| tag == "food") {
            return refuse("only food can be marked as unmilled");
        }
        let flours = flours_of(rules, good);
        if flours.is_empty() {
            return refuse("no recipe makes flour of it");
        }
        let mut entries = rules.diet_profiles.values().flat_map(|diet| diet.keys());
        if !entries.any(|entry| flours.iter().any(|flour| asks_for(entry, flour))) {
            return refuse("no diet asks for the flour made of it");
        }
        for (profile, diet) in &rules.diet_profiles {
            if let Some(entry) = diet.keys().find(|entry| asks_for(entry, good)) {
                return Err(missing_data(
                    format!("diet_profiles.{profile}.{entry}"),
                    "a diet cannot ask for a grain that must be milled",
                ));
            }
        }
    }
    Ok(())
}

/// The flours that recipes make of a grain.
fn flours_of<'a>(rules: &'a Rules, grain: &Good) -> Vec<&'a Good> {
    let methods = rules.buildings.iter().flat_map(|kind| &kind.methods);
    let recipes = methods
        .flat_map(|method| &method.recipes)
        .filter(|recipe| matches!(&recipe.input, RecipeInput::Good(id) if *id == grain.id));
    let made = |good: &&Good| {
        let mut recipes = recipes.clone();
        recipes.any(|recipe| recipe.outputs_milli.contains_key(&good.id))
    };
    let flours = rules.goods.iter();
    let flours = flours.filter(|good| good.kcal > 0 && good.category_supplied(FLOUR, 1) > 0);
    flours.filter(made).collect()
}

/// Whether an entry of a diet names a good or a class that it belongs to.
fn asks_for(entry: &str, good: &Good) -> bool {
    good.id == entry || good.category_supplied(entry, 1) > 0
}
