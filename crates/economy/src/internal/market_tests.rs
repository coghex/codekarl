//! What the tests of `ck-economy-market` read of the private parts of this crate. It is in no production build.
//!
//! Each function here makes one call of the function that it is named after, with the same arguments, or reads or sets one field.

pub use crate::herd_capacity::herd_standard_level;
pub use crate::stock_receipts::pop_store_accepts;
pub use crate::storage_capacity::{
    empty_storehouse_accounts, storehouse_group, storehouse_physical_stock,
};
pub use crate::wage_payments::WAGE_HISTORY_MONTHS;

use crate::BuildingState;
use crate::PlaceState;
use crate::Rules;
use crate::contracts::PlaceEstateLocks;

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
pub fn comfort_supply(
    group: &crate::ledger_ops::comfort::ComfortGroup,
    good: usize,
) -> Option<u128> {
    group.supply(good)
}

/// What a household keeps of a group of comforts.
#[must_use]
pub fn comfort_group_store(group: &crate::ledger_ops::comfort::ComfortGroup) -> u128 {
    group.store
}

/// Whether the open feed of a building fits the rules and its owners.
#[must_use]
pub fn open_feed_valid_in(rules: &Rules, pops: usize, building: &BuildingState) -> bool {
    crate::stored_feed::valid_in(rules, pops, building)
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
    lots: &crate::state_records::food::FoodLots,
    building: usize,
    good: usize,
) -> Option<u64> {
    lots.free(building, good)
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

/// The status of pops.
pub mod status {
    use crate::status::HerdPlan;
    use std::collections::BTreeMap;

    /// The shares of the living owners of each building.
    #[must_use]
    pub fn owner_shares(
        place: &crate::PlaceState,
        book: &crate::contracts::ContractBook,
    ) -> Option<Vec<Vec<u16>>> {
        crate::status::owner_shares(place, book)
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
