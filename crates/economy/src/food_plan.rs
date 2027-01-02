//! One plan of the food that a place's homes can count on by each day, and of their grain (CK-894).
//!
//! Grain for people may be marked in the data by naming its food value as `unmilled_kcal` instead of `kcal`. It is then no meal until it is
//! milled: it feeds nobody at an ordinary supper, pays no wage as food and fills no provisions, though it keeps its food value for the last
//! resort and its price for trade. With no good marked nothing here is active, and all food works as it did.

use crate::{DataError, Good, RecipeInput, Rules, missing_data};
use ck_sim::exact_ratio::ExactRatio;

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

pub use alms::AlmsDay;
#[cfg(test)]
pub(crate) use hold::{Lot, Wear};
pub use home::HomePlan;
#[cfg(test)]
pub(crate) use home::kept_at;
pub use home::rate_in;
pub(crate) use home::{Kept, keep_grain, kept_after, kept_with, line};
pub(crate) use short::{
    FOOD_DAYS_KEPT, food_and_line, short_of_food, short_of_food_at_with_deductions,
    short_of_food_with,
};
#[cfg(test)]
pub(crate) use work::accept;
pub use work::{FoodDay, MilledBefore};
pub(crate) use work::{HomeWork, renew, tell};

/// Food that a home lacks on some days on end, evenly: what its ordinary food does not cover, with the flour that is on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    /// The first day whose meals lack it, counted from today as 0.
    pub from: u32,
    /// How many days lack it.
    pub days: u32,
    /// The kcal of all these days together.
    pub kcal: u128,
}

/// Where a home's grain lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GrainPlace {
    /// Its own store.
    Store,
    /// Its account in this storehouse.
    Account(usize),
    /// Its share of what this building has to spare, or of a storehouse's common stock.
    Share(usize),
}

/// Whole units of a grain that lie together, and whose they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GrainSource {
    /// The slot of the pop that they belong to.
    pub pop: usize,
    /// Where they lie.
    pub at: GrainPlace,
    /// The good's index.
    pub good: usize,
}

/// What may be used of a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsableGrain {
    /// Where it lies.
    pub source: GrainSource,
    /// Whole units that are free for any use.
    pub free: u64,
    /// Whole units that are held for the home's last resort. They may be used for nothing but its own food in time.
    pub own_food_only: u64,
    /// What the lot loses a day, in millionths. The lot that loses most is used first.
    pub loses_ppm: u32,
}

/// Grain that a delivery takes from a source, in units of the good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrainUse {
    /// Where it is taken.
    pub source: GrainSource,
    /// How much of it. Work to order divides its inputs as finely as it needs.
    pub units: ExactRatio,
}

/// Whole bags of flour that a mill can finish for a home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// The slot of the pop that they are for.
    pub pop: usize,
    /// The flour's index.
    pub good: usize,
    /// How many bags.
    pub bags: u64,
    /// The first day whose meals can use them, counted from today as 0.
    pub by: u32,
    /// What they are ground from.
    pub grain: Vec<GrainUse>,
}

impl Good {
    /// Whether it is grain for people that must be milled before it is a meal.
    #[must_use]
    pub const fn is_unmilled(&self) -> bool {
        self.unmilled_kcal > 0
    }

    /// The kcal that a unit holds, whether or not it can be eaten at an ordinary meal. One of the two is always nothing.
    #[must_use]
    pub const fn food_value(&self) -> u64 {
        if self.is_unmilled() {
            self.unmilled_kcal
        } else {
            self.kcal
        }
    }

    /// The kcal that ordinary meals may count of what is opened of it: nothing of a grain that must be milled. What a last resort leaves of a
    /// bushel lies in the same pantry, but only the next last resort may eat it (CK-895).
    #[must_use]
    pub const fn ready_part(&self, opened: u64) -> u64 {
        if self.is_unmilled() { 0 } else { opened }
    }
}

impl Rules {
    /// What is opened in a pantry for ordinary meals, by good in kcal.
    pub(crate) fn ready_pantry<'a>(&'a self, pantry: &'a [u64]) -> impl Iterator<Item = u64> + 'a {
        let rows = self.goods.iter().zip(pantry);
        rows.map(|(good, &opened)| good.ready_part(opened))
    }

    /// Whether any grain must be milled before it is eaten, and so whether homes plan their flour and their last resort.
    #[must_use]
    pub fn milling_active(&self) -> bool {
        self.goods.iter().any(Good::is_unmilled)
    }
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
