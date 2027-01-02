//! What the crates above this one need of its private parts. It is no interface for other callers, and `ck-economy-world` does not pass it on.
//!
//! A module here has the name of the module whose items it opens. What `ck-economy` opens is shown along with it.

pub mod consumption;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod consumption_tests;
pub mod contracts;
pub mod day;
pub mod hiring;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod hiring_tests;
pub mod market;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod market_tests;
pub mod opening;
pub mod opening_replay;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod replay_testing;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod testing;
pub mod trade_tests;

pub use crate::wage_payments::pay_committed_wages_with_locks;
pub use ck_economy_herds_upkeep::internal::*;

/// The calendar and the food of a year, as the start and the planner both reckon them.
pub mod start_formulas {
    pub use crate::start_formulas::{Food, FoodYear, Room, YEAR_KCAL, foods};
    pub use ck_economy::internal::start_formulas::*;
}

/// The lamps of churches.
pub mod church_light {
    pub use crate::church_light::lamps;
}

/// The workers present in the morning.
pub mod daily_production {
    pub use crate::daily_production::carry_and_day_yields::TICKS_PER_UNIT;
    pub use crate::daily_production::holds_debits_and_attendance::sample_attendance_crews;
    pub use crate::daily_production::pooled_effective_days;
    pub use crate::daily_production::raw_accrual_and_staffing::{
        accrue_raw_pooled, accrue_raw_pooled_exact,
    };
    pub use ck_economy::internal::daily_production::*;
}

/// The steps of a day's production.
pub mod daily_stage {
    pub use crate::daily_stage::production_ledger::{add_production, production_snapshots};
}

/// The caps of the stores as they stand.
pub mod stores {
    pub use crate::live_caps::LiveCaps;
}

/// Fuel for homes, and what it leaves for work.
pub mod fuel {
    pub use crate::fuel::after_homes::only_spare_fuel;
    pub use ck_economy::internal::fuel::*;

    /// The fuel that homes can spare for work.
    pub mod after_homes {
        pub use crate::fuel::after_homes::asked;
        pub use crate::fuel::after_homes::weighed;
        pub use crate::fuel::after_homes::{
            any_spare, ask_in_the_morning, forget, keep_for_the_looks, spend_upkeep, to_ask,
        };
        pub use ck_economy::internal::fuel::after_homes::*;
    }
}

/// What a building keeps at payday.
pub mod payday_plan {
    pub use crate::payday_plan::month_of_inputs;
}

/// Spoilage.
pub mod spoilage {
    pub use crate::live_caps::spoil_place;
    pub use ck_economy::internal::spoilage::*;
}

/// Work to order.
pub mod to_order {
    pub use crate::to_order::close_month;
    pub use crate::to_order::room::{hold_planned, note_rooms};
    pub use crate::to_order::{judges, judging_type, refuse_real};
    pub use ck_economy::internal::to_order::*;
}

/// The wages that buildings offer.
pub mod wage_offers {
    pub use crate::wage_offers::commit_wage_offers_for_days;
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::wage_offers::{business_value, commit_wage_offers};
    pub use crate::wage_offers::{business_value_at, herd_output, paid_share};
}

/// The workers' part of a building's stock.
pub mod workers_part {
    pub use crate::workers_part::{begin_day, settle_unpaid_draws};
}

/// The inputs of recipes.
pub mod supply {
    pub use crate::supply::targets::yearly_batches;
}

/// The stores of workshops.
pub mod workshop_store {
    pub use crate::workshop_store::crowded;
}

/// The salting of meat and fish.
pub mod salting {
    pub use crate::salting::{Forecast, batches_for, room};
    pub use ck_economy::internal::salting::*;
}

/// The forecasts of a building's year.
pub mod forecast {
    /// What a forecast year receives from outside.
    pub mod allocations {
        pub use crate::forecast::allocations::{Allocations, supplied, takes};
    }

    /// The crew of a forecast.
    pub mod crew_staffing {
        pub use crate::forecast::crew_staffing::{crew_production_staffing, scale_fraction};
    }

    /// The joint year of a building's levels.
    pub mod joint_projection {
        #[cfg(any(test, feature = "test-fixtures"))]
        pub use crate::forecast::joint_projection::joint_projection;
        pub use crate::forecast::joint_projection::{
            JointProjection, LookUpkeep, current_joint_projection, joint_projection_with_upkeep,
            look_month_output,
        };
    }

    /// The months of a forecast.
    pub mod monthly_forecasts {
        pub use crate::forecast::monthly_forecasts::{
            CrewFactors, Span, add_weight_byproducts, method_units, monthly_forecast_values,
            monthly_level_profit,
        };
        pub use crate::forecast::monthly_forecasts::{
            monthly_level_value, normal_forecast_value, prime_forecast_raw,
        };
    }
}

/// The work of recipes.
pub mod recipe {
    pub use crate::recipe::batch_settlement::ForecastTrace;
    pub use crate::recipe::milk_year::MilkMade;
    pub use crate::recipe::monthly_projection::{monthly_recipe_projection, monthly_recipe_values};
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::recipe::pooled_settlement::settle_all_exact;
    pub use crate::recipe::projected_milk_food_cached;
}

/// What comes into stores.
pub mod stock_receipts {
    pub use crate::live_caps::{receive_building, receive_storehouse};
}

/// The checks of saved levels.
pub mod production_validation {
    pub use crate::production_validation::{check_level_records, check_production_carries};
}
