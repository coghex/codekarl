//! What `ck-economy-market` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::live_caps::building_good_cap;
pub use crate::live_caps::receive_building;
pub use crate::live_caps::storehouse_good_cap;
pub use ck_economy_herds_upkeep::internal::market::*;

/// Light for churches.
pub mod church_light {
    pub use crate::church_light::{lamps, orders};
}

/// Batches of a recipe.
pub mod recipe_batch {
    pub use crate::recipe_batch::makes;
    pub use ck_economy::internal::market::recipe_batch::*;
}

/// What a store takes in.
pub mod stock_receipts {
    pub use crate::live_caps::receipt_room;
}

/// The room of stores.
pub mod storage_capacity {
    pub use crate::live_caps::BuildingRoomContext;
}

/// The inputs of recipes.
pub mod supply {
    pub use crate::supply::planning::{
        credit_repair_reserve, keeps_a_year, month_of_work_tools, plan_order_view_with_reserve,
        repairs_first, work_tool,
    };
    pub use crate::supply::{
        cached_plan_arc_for_building, choose_payer, fill, recipe_supplies, workshop_materials,
    };
    pub use ck_economy::internal::market::supply::*;

    /// The month of a recipe.
    pub mod recipe_month {
        pub use crate::supply::recipe_month::RecipeMonth;
    }

    /// What a workshop holds back.
    pub mod reserve {
        pub use crate::supply::reserve::{WorkshopMonth, workshop_month};
    }
}
