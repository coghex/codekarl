//! The part of `ck_economy::internal::opening_replay` that came here with its modules, and the rest of it.

pub use crate::building_orders::building_supply_protection;
pub use crate::building_orders::keep_no_fresh_food_for_keeping;
pub use crate::owner_turn::FreshRights;
pub use crate::owner_turn::OwnerTurn;
pub use crate::owner_turn::TurnPool;
pub use ck_economy_production::internal::opening_replay::*;

/// Parts of `food_energy`.
pub mod food_energy {

    /// Parts of `food_energy::last_helping`.
    pub mod last_helping {
        pub use crate::food_energy::last_helping::Offers;
        pub use crate::food_energy::last_helping::if_hungry;
    }

    /// Parts of `food_energy::last_resort`.
    pub mod last_resort {
        pub use crate::food_energy::last_resort::Bushels;
        pub use crate::food_energy::last_resort::Serving;
        pub use crate::food_energy::last_resort::allowance;
        pub use crate::food_energy::last_resort::servings;
    }

    /// Parts of `food_energy::plate`.
    pub mod plate {
        pub use crate::food_energy::plate::DietShare;
        pub use crate::food_energy::plate::Foods;
        pub use crate::food_energy::plate::HomePlate;
        pub use crate::food_energy::plate::Needs;
        pub use crate::food_energy::plate::usual_plate;
    }
}

/// Parts of `meal_energy`.
pub mod meal_energy {
    pub use ck_economy::internal::opening_replay::meal_energy::*;

    pub use crate::meal_energy::burned_daily;
}

/// Parts of `stored_feed`.
pub mod stored_feed {
    pub use ck_economy_herds_upkeep::internal::opening_replay::stored_feed::*;

    pub use crate::stored_feed::stores::any;
    pub use crate::stored_feed::stores::reserve;
}
