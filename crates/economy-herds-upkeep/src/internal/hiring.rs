//! What `ck-economy-hiring` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use ck_economy::internal::hiring::*;
/// The condition of buildings.
pub mod building_condition {
    pub use ck_economy::internal::hiring::building_condition::*;
    /// Change a condition by one month. Returns whether a collapse is due.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    #[inline]
    pub fn apply_month(
        condition: &mut crate::building_condition::StructuralCondition,
        unmet: &ck_sim::exact_ratio::ExactRatio,
        iron: &ck_sim::exact_ratio::ExactRatio,
        makeshift: &ck_sim::exact_ratio::ExactRatio,
    ) -> Result<bool, &'static str> {
        crate::building_condition::apply_month(condition, unmet, iron, makeshift)
    }

    /// Carry out the repair that a building has planned for the month. Returns the whole units opened, by good.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    #[inline]
    pub fn commit_repair_building(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        book: &crate::contracts::ContractBook,
        building_index: usize,
    ) -> Result<Vec<u64>, crate::DataError> {
        crate::building_condition::commit_repair_building(rules, place, book, building_index)
    }
    pub use crate::building_condition::{
        decay_ruins, has_filled_producer, plan_repair_from_classes, prepare_collapse_geometry,
        prepare_downsize_geometry, prepare_place_structural_upkeep, refresh_repair_intent,
        remaining_repair_materials, ruin_has_away_reference, standing_units,
    };
}
