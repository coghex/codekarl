//! What `ck-economy-opening-replay` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::live_caps::LiveCaps;
pub use crate::live_caps::replayed_target_cap;
pub use crate::production_validation::check_recipe_state;
pub use crate::start_formulas::burns_only_fuel;
pub use crate::start_formulas::food_shares;
pub use crate::start_formulas::makes_clothing;
pub use ck_economy_herds_upkeep::internal::opening_replay::*;

// What its tests need beside that.
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::live_caps::building_good_cap;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::live_caps::building_target_cap;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::live_caps::storehouse_good_cap;

/// Parts of `church_light`.
pub mod church_light {
    pub use crate::church_light::LIGHT;
    pub use crate::church_light::day_need;
    pub use crate::church_light::kept_by_building;
    pub use crate::church_light::lamps;
    pub use crate::church_light::open;
}

/// Parts of `daily_recipe`.
pub mod daily_recipe {
    /// Parts of `daily_recipe::keeping`.
    pub mod keeping {
        pub use crate::daily_recipe::keeping::Hour;
        pub use crate::daily_recipe::keeping::keeping_main_good;
        pub use crate::daily_recipe::keeping::plan_to_fit;
        pub use ck_economy::internal::opening_replay::daily_recipe::keeping::*;
    }
}

/// Parts of `opening_hands`.
pub mod opening_hands {
    pub use crate::opening_hands::LevelHands;
    pub use crate::opening_hands::crew;
}

/// Parts of `salting`.
pub mod salting {
    pub use crate::salting::batches_for;
    pub use crate::salting::left_of;
    pub use crate::salting::less_batches;
    pub use crate::salting::pounds_open;
    pub use crate::salting::stored;
    pub use ck_economy::internal::opening_replay::salting::*;
}

/// Parts of `spoilage`.
pub mod spoilage {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::live_caps::spoil_place;
    pub use ck_economy::internal::opening_replay::spoilage::*;
}

/// Parts of `supply`.
pub mod supply {
    /// Parts of `supply::reserve`.
    pub mod reserve {
        pub use crate::supply::reserve::YearlyNeeds;
        pub use crate::supply::reserve::boats_and_repairs_lack;
        pub use crate::supply::reserve::craft_lacks;
        pub use crate::supply::reserve::thirty_day_reserve;
        pub use crate::supply::reserve::upkeep_purposes;
        pub use crate::supply::reserve::workshop_lacks;
        pub use crate::supply::reserve::workshop_month;
    }
}
