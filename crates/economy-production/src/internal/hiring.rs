//! What `ck-economy-hiring` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use ck_economy_herds_upkeep::internal::hiring::*;
/// Forecasts.
pub mod forecast {
    /// The forecast of a month.
    pub mod monthly_forecasts {
        pub use crate::forecast::monthly_forecasts::monthly_level_profit;
    }
}

/// Fuel.
pub mod fuel {
    /// The fuel that homes leave to work.
    pub mod after_homes {
        pub use crate::fuel::after_homes::weighed;
        pub use ck_economy::internal::hiring::fuel::after_homes::*;
    }
}

/// Recipes.
pub mod recipe {
    pub use crate::recipe::monthly_projection::monthly_recipe_values;
}

/// Work to order.
pub mod to_order {
    pub use crate::to_order::judging_type;
    pub use ck_economy::internal::hiring::to_order::*;
}
