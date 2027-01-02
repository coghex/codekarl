//! The part of `ck_economy::internal::trade` that came here with its modules, and the rest of it.

pub use crate::building_orders::building_market_sells;
pub use crate::dated_alms::receive_goods;
pub use crate::food_targets::live_food_targets;
pub use crate::food_targets::pop_target_from_food;
pub use ck_economy_herds_upkeep::internal::trade::*;

/// The comforts that a home gathers.
pub mod comfort_groups {
    pub use ck_economy::internal::trade::comfort_groups::*;

    pub use crate::comfort_groups::set_member_targets;
}

/// Contracts, and the goods and animals they hold.
pub mod contracts {
    pub use crate::dated_alms::release_vehicles;
}

/// The homes' shares of stored food.
pub mod food_lots {
    pub use ck_economy::internal::trade::food_lots::*;

    pub use crate::food_lots::{FoodStore, PlaceFood};
}

/// What a home keeps to eat.
pub mod food_plan {
    pub use ck_economy::internal::trade::food_plan::*;

    pub use crate::food_plan::home::{kept_at, kept_with};
    pub use crate::food_plan::short::short_of_food;
}

/// Fuel for homes.
pub mod fuel {

    /// Take burned or given fuel off the comfort that a home set aside first.
    #[inline]
    pub fn debit_comfort_first(
        rules: &ck_economy::Rules,
        pop: &mut ck_economy::PopState,
        good: usize,
        units: u64,
    ) {
        crate::fuel::debit_comfort_first(rules, pop, good, units);
    }
}

/// Goods in the homes.
pub mod home_goods {
    pub use crate::home_goods::HomeParts;
}
