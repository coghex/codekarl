//! What the tests of `ck-economy-market` read of the private parts of this crate. It is in no production build.
//!
//! Each function here makes one call of the function that it is named after, with the same arguments, or reads or sets one field.

pub use crate::building_orders::building_supply_protection;
pub use crate::contracts::run_noon_stage;
pub use crate::culture_targets::record_trial_contacts;
pub use crate::food_targets::tier_target_units;
pub use crate::herd_capacity::herd_standard_level;
pub use crate::rent_collection::rent_basket_milli;
pub use crate::stock_receipts::pop_store_accepts;
pub use crate::storage_capacity::{
    empty_storehouse_accounts, storehouse_group, storehouse_physical_stock,
};
pub use crate::wage_payments::WAGE_HISTORY_MONTHS;

use std::collections::BTreeMap;

use crate::{
    BuildingState, DailyConsumptionLedger, DataError, Date, EconomyState, PlaceState, PopState,
    Rules, contracts::PlaceEstateLocks, daily_ledger::Segment,
};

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
    crate::market_data::live_food_target_units(rules, place, pop_index, good_index)
}

/// The unknown goods of a place that a pop tries.
///
/// # Errors
/// Returns an error for inconsistent culture goods.
pub fn trial_target_goods(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    culture: &[crate::culture_goods::CultureGood],
    present: &[bool],
) -> Result<Vec<usize>, DataError> {
    crate::culture_targets::trial_target_goods(rules, place, pop_index, culture, present)
}

/// Feeds and warms the people of every place for a day, and keeps its ledger.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn run_daily_consumption_with_ledger(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    crate::daily_consumption::run_daily_consumption_with_ledger(rules, state, date)
}

/// Moves what a dead person's estate holds of repair stock to the estate.
///
/// # Errors
/// Names what does not fit.
pub fn apply_estate_capture(
    place: &mut PlaceState,
    book: &crate::contracts::ContractBook,
    dead: u64,
) -> Result<(), &'static str> {
    crate::building_condition::apply_estate_capture(place, book, dead)
}

/// A place's ownership shares and daily allowances against a contract book.
#[must_use]
pub fn snapshot_for_book(
    place: &PlaceState,
    book: &crate::contracts::ContractBook,
) -> Option<crate::contracts::PlaceAssetStage> {
    crate::contracts::PlaceAssetStage::snapshot_for_book(place, book)
}

/// What a unit of a good gives to a group of comforts, or nothing if it is no member.
#[must_use]
pub fn comfort_supply(group: &crate::comfort_groups::ComfortGroup, good: usize) -> Option<u128> {
    group.supply(good)
}

/// What a household keeps of a group of comforts.
#[must_use]
pub fn comfort_group_store(group: &crate::comfort_groups::ComfortGroup) -> u128 {
    group.store
}

/// Whether the open feed of a building fits the rules and its owners.
#[must_use]
pub fn open_feed_valid_in(rules: &Rules, pops: usize, building: &BuildingState) -> bool {
    crate::stored_feed::valid_in(rules, pops, building)
}

/// Feeds and warms the people of every place for a day, at these prices.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "It passes on the arguments of the function it opens."
)]
pub fn run_daily_consumption_at_prices(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    prices: &[Vec<u64>],
    degree_hours: &BTreeMap<String, u64>,
    latitudes: &BTreeMap<String, i32>,
    shelter: &BTreeMap<String, u64>,
    segments: Option<&mut Vec<Segment>>,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    crate::daily_consumption::run_daily_consumption_at_prices(
        rules,
        state,
        date,
        prices,
        degree_hours,
        latitudes,
        shelter,
        segments,
    )
}

/// What a workshop has earned: this quarter, the quarters before, how many of them are filled, and its store.
#[must_use]
pub fn earnings_figures(building: &BuildingState) -> (i64, [i64; 4], u8, u64) {
    building.earnings.figures()
}

/// Holds units of a good in a building for an estate.
#[must_use]
pub fn reserve_building_good(
    locks: &mut PlaceEstateLocks,
    building: usize,
    good: u32,
    physical: u64,
    make: u64,
    units: u64,
) -> Option<()> {
    locks.reserve_building_good(building, good, physical, make, units)
}

/// Holds room in a building's store for units of a good that the day's own work will make.
pub fn hold_room(building: &mut BuildingState, good: u32, units: u64) {
    building.recipe_state.held_room.insert(good, units);
}

/// What all the homes together have free of a good in a building.
#[must_use]
pub fn free_in_lots(
    lots: &crate::food_lots::FoodLots,
    building: usize,
    good: usize,
) -> Option<u64> {
    lots.free(building, good)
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

/// The herds that buildings may have.
pub mod herd_capacity {
    /// The animals that each pop wants for each building.
    ///
    /// # Errors
    /// Returns an error for herds that do not fit the rules.
    pub fn herd_wants(
        rules: &crate::Rules,
        place: &crate::PlaceState,
    ) -> Result<Vec<Vec<Vec<u64>>>, crate::DataError> {
        crate::herd_capacity::herd_wants(rules, place)
    }
}

/// What homes order in a year.
pub mod pop_diets {
    use super::{BTreeMap, DataError, PlaceState, PopState, Rules};
    pub use crate::pop_diets::YearNeeds;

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
            left: &BTreeMap<&str, (crate::fractions::Fraction, u128)>,
            is_fresh: impl Fn(usize) -> bool,
        ) -> Result<Vec<u128>, DataError> {
            self.0.orders(rules, pop, left, is_fresh)
        }
    }
}

/// The status of pops.
pub mod status {
    use super::BTreeMap;
    use crate::status::HerdPlan;

    /// The shares of the living owners of each building.
    #[must_use]
    pub fn owner_shares(
        place: &crate::PlaceState,
        book: &crate::contracts::ContractBook,
    ) -> Option<Vec<Vec<u16>>> {
        crate::status::owner_shares(place, book)
    }

    /// The heads that stay for their owners' standing.
    #[must_use]
    pub fn herd_plan(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        book: &crate::contracts::ContractBook,
        locks: Option<&crate::contracts::PlaceEstateLocks>,
    ) -> Option<HerdPlan> {
        crate::status::herd_plan(rules, place, book, locks)
    }

    /// The heads that each owner's status adds to each building, by species.
    #[must_use]
    pub fn plan_increments(plan: &HerdPlan) -> &[Vec<Vec<u64>>] {
        &plan.increments
    }

    /// Whether the first owner's line has room for more heads, for the ordinary line and the one above it.
    #[must_use]
    pub fn plan_room(plan: &HerdPlan) -> &[[bool; 2]] {
        &plan.room
    }

    /// Whether an owner's line still wants heads, for the ordinary line and the one above it.
    #[must_use]
    pub fn plan_unmet(plan: &HerdPlan) -> &[[bool; 2]] {
        &plan.unmet
    }

    /// The status that holdings give to people of a kind.
    #[must_use]
    pub fn sample(
        profile: &crate::status::Profile,
        kind: &str,
        culture: &str,
        people: u64,
        wanted: u16,
        holdings: &BTreeMap<String, crate::fractions::Fraction>,
        luxuries_pm: u16,
    ) -> Option<Option<crate::status::Snapshot>> {
        crate::status::sample(
            profile,
            kind,
            culture,
            people,
            wanted,
            holdings,
            luxuries_pm,
        )
    }
}

/// Fuel for homes.
pub mod fuel {
    /// What a noon leaves for the looks after it.
    pub mod after_homes {
        pub use crate::fuel::after_homes::forget;
    }
}
