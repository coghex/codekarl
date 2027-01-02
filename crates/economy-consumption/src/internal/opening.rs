//! The part of `ck_economy::internal::opening` that came here with its modules, and the rest of it.

pub use crate::culture_targets::culture_populations;
pub use crate::food_targets::projected_pop_orders;
pub use ck_economy_production::internal::opening::*;
// What its tests need beside that.
pub use crate::building_orders::building_supply_protection;
pub use crate::food_targets::live_food_targets;
pub use crate::food_targets::tier_target_units;
pub use crate::food_targets::tier_target_units_for_days;
pub use crate::fuel::fuel_daily_need_at;
pub use crate::fuel::fuel_spare;
pub use crate::fuel::initial_cold_coverage;
pub use crate::home_goods::HomeParts;
pub use crate::rent_collection::rent_basket_milli;

/// Parts of `food_energy`.
pub mod food_energy {
    pub use ck_economy::internal::opening::food_energy::*;

    pub use crate::food_energy::meals_and_nutrients::is_table_salt;
    pub use crate::food_energy::meals_and_nutrients::sun_millionths;
    pub use crate::food_energy::meals_and_nutrients::table_salt_for_a_year;
}

/// Parts of `fresh_food`.
pub mod fresh_food {
    pub use crate::fresh_food::FreshWants;
    pub use crate::fresh_food::household_wants;
}

/// Parts of `fuel`.
pub mod fuel {
    pub use ck_economy::internal::opening::fuel::*;

    pub use crate::fuel::assign_comfort_with_locks;
    pub use crate::fuel::comfort_target;
}
