//! The part of `ck_economy::internal::market` that came here with its modules, and the rest of it.

pub use crate::building_orders::building_market_sells;
pub use crate::building_orders::building_market_sells_with_status;
pub use crate::food_targets::live_food_targets;
pub use crate::food_targets::live_pop_target_units;
pub use crate::food_targets::pop_target_from_food;
pub use ck_economy_production::internal::market::*;

/// The comforts that a class of goods may fill.
pub mod comfort_groups {
    pub use ck_economy::internal::market::comfort_groups::*;

    pub use crate::comfort_groups::{cap_spare, set_member_targets};
}

/// What homes eat.
pub mod food_energy {
    pub use crate::food_energy::burn_and_staffing::{all_home_burn, household_burn};
    pub use crate::food_energy::food_ahead::days_to_harvest;
    pub use crate::food_energy::meals_and_nutrients::table_salt_for_a_year;

    /// What a body is short of.
    pub mod mends {
        pub use crate::food_energy::mends::Mend;
    }

    /// The foods of a meal.
    pub mod plate {
        pub use crate::food_energy::plate::Foods;
    }
}

/// The food of a place by home.
pub mod food_lots {
    pub use ck_economy::internal::market::food_lots::*;

    pub use crate::food_lots::{FoodThen, HomeFood, KeptAgain, PlaceFood, divide_lots};
}

/// What a home keeps to eat.
pub mod food_plan {
    pub use ck_economy::internal::market::food_plan::*;

    pub use crate::food_plan::short::{
        FOOD_DAYS_KEPT, food_and_line, short_of_food, short_of_food_with,
    };
    pub use crate::food_plan::work::tell;

    /// The plan of one home.
    pub mod home {
        #[cfg(any(test, feature = "test-fixtures"))]
        pub use crate::food_plan::home::gaps_in;
        pub use crate::food_plan::home::{feeds_home, most_to_give, plan_of, plan_of_burning};
    }
}

/// How much food a home wants to hold.
pub mod food_targets {
    pub use crate::food_targets::revised_home_food;
}

/// Fuel for homes.
pub mod fuel {
    pub use ck_economy::internal::market::fuel::*;

    pub use crate::fuel::{comfort_heat, comfort_target, fuel_ranking, fuel_spare};

    /// What a home keeps of its fuel.
    pub mod floor {
        pub use crate::fuel::floor::floors;
    }
}

/// What a home holds, by where it lies.
pub mod home_goods {
    pub use crate::home_goods::HomeParts;
}
