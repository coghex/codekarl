//! The part of `ck_economy::internal::market_tests` that came here with its modules, and the rest of it.

pub use crate::building_orders::building_supply_protection;
pub use crate::culture_targets::record_trial_contacts;
pub use crate::food_targets::tier_target_units;
pub use crate::rent_collection::rent_basket_milli;
use ck_economy::{DataError, PlaceState, Rules};
pub use ck_economy_production::internal::market_tests::*;

/// The food that a home means to hold, in calories, and the days that it is for.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn food_total(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<(u128, u64), DataError> {
    crate::food_targets::food_total(rules, place, pop_index)
}

/// The units of a food that people of a kind want for so many days.
///
/// # Errors
/// Returns an error for a diet that does not fit the rules.
pub fn food_target_units(
    rules: &Rules,
    pop_kind: &str,
    people: u64,
    good_index: usize,
    days: u64,
) -> Result<u128, DataError> {
    crate::food_targets::food_target_units(rules, pop_kind, people, good_index, days)
}

/// The units of a food that a home wants to hold.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn live_food_target_units(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    good_index: usize,
) -> Result<u128, DataError> {
    crate::food_targets::live_food_target_units(rules, place, pop_index, good_index)
}

/// The unknown goods of a place that a pop tries.
///
/// # Errors
/// Returns an error for inconsistent culture goods.
pub fn trial_target_goods(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    culture: &[ck_economy::internal::consumption::state_records::culture::CultureGood],
    present: &[bool],
) -> Result<Vec<usize>, DataError> {
    crate::culture_targets::trial_target_goods(rules, place, pop_index, culture, present)
}

/// What is left of a diet's targets and limits for its known entries.
#[must_use]
pub fn known_room(
    entries: &[crate::diet_classes::Entry],
    buying: &[crate::diet_classes::Purchase],
    daily: &[u128],
    spoiling: &[u128],
    limits: &[u128],
) -> Option<crate::diet_classes::KnownRoom> {
    crate::diet_classes::KnownRoom::new(entries, buying, daily, spoiling, limits)
}

/// What homes order in a year.
pub mod pop_diets {
    pub use crate::pop_diets::YearNeeds;
    use ck_economy::{DataError, PlaceState, PopState, Rules};
    use std::collections::BTreeMap;

    /// The diet of a pop.
    pub struct PopDiet(crate::pop_diets::PopDiet);

    impl PopDiet {
        /// The diet of one pop of a place.
        ///
        /// # Errors
        /// Returns an error for a pop that does not fit the rules.
        pub fn new(
            rules: &Rules,
            place: &PlaceState,
            pop_index: usize,
            needs: Option<&YearNeeds>,
        ) -> Result<Self, DataError> {
            crate::pop_diets::PopDiet::new(rules, place, pop_index, needs).map(Self)
        }

        /// The pop's yearly orders beside the fresh food that it eats in its months.
        ///
        /// # Errors
        /// Returns an error for a pop that does not fit the rules.
        pub fn orders(
            &self,
            rules: &Rules,
            pop: &PopState,
            left: &BTreeMap<&str, (ck_economy::fractions::Fraction, u128)>,
            is_fresh: impl Fn(usize) -> bool,
        ) -> Result<Vec<u128>, DataError> {
            self.0.orders(rules, pop, left, is_fresh)
        }
    }
}
