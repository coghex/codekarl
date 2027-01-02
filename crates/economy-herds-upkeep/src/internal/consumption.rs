//! What `ck-economy-consumption` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::herd_capacity::herd_levels;
pub use ck_economy::internal::consumption::*;

/// The grass of the day.
pub mod grazing {
    pub use crate::grazing::Grass;

    /// Feed every group at a place once from its grass, and let the weakest starve. The animals that the morning's butchers took
    /// have gone by now, and their part of the grass feeds the rest of their group.
    ///
    /// # Errors
    /// Returns an error for grass of another place or impossible herds.
    #[inline]
    pub fn feed(
        rules: &crate::rules_data::Rules,
        place: &mut crate::economy_state::PlaceState,
        grass: &Grass,
        date: ck_sim::Date,
    ) -> Result<crate::grazing::Hunger, crate::DataError> {
        crate::grazing::feed(rules, place, grass, date)
    }
}

/// The condition of animals.
pub mod herd_condition {
    pub use crate::herd_condition::take_heads;
    pub use ck_economy::internal::consumption::herd_condition::*;

    /// Forgets the condition of a species that a building no longer keeps.
    #[inline]
    pub fn clear_empty_herd(building: &mut crate::BuildingState, species: usize) {
        crate::herd_condition::clear_empty_herd(building, species);
    }
}

/// Parts of `manure`.
pub mod manure {
    pub use crate::manure::{day_parts, may_gather, yearly_milli};
    pub use ck_economy::internal::consumption::manure::*;
}

/// Prices, orders and wants.
pub mod market_data {
    pub use crate::resident_signals::resident_signals;
    pub use ck_economy::internal::consumption::market_data::*;
}

/// Feed from the stores.
pub mod stored_feed {
    pub use ck_economy::internal::consumption::stored_feed::*;
    /// How stored feed is divided among the animals that grazing leaves hungry, to the last whole tick of its weight (CK-887).
    pub mod ration {
        pub use crate::stored_feed::ration::{Ask, Lack, divide, eat};
        pub use ck_economy::internal::consumption::stored_feed::ration::*;
    }
}

/// Tools and upkeep.
pub mod upkeep {
    pub use crate::upkeep::daily_tools::{
        DailyNeed, allocate_building_daily, forestry_own_wood_daily,
    };
    pub use crate::upkeep::tool_use::ToolUse;
    pub use crate::upkeep::{finish_daily, schedule_daily, schedule_daily_exact};
    pub use ck_economy::internal::consumption::upkeep::*;
}
