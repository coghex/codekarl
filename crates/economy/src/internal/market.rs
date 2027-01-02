//! What `ck-economy-market` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.
//!
//! A module here has the name of the module whose items it opens.

pub use crate::building_orders::building_market_sells;
pub use crate::building_orders::building_market_sells_with_status;
pub use crate::counter_records::add_counter_units;
pub use crate::food_targets::live_food_targets;
pub use crate::herd_capacity::herd_levels;
pub use crate::herd_capacity::herd_wants_with_status;
pub use crate::herd_capacity::live_species;
pub use crate::market_data::TasteSnapshot;
pub use crate::market_data::live_pop_target_units;
pub use crate::market_data::pop_market_holding;
pub use crate::market_data::pop_target_from_food;
pub use crate::ownership_shares::is_craft_workshop;
pub use crate::ownership_shares::owner_shares_readonly;
pub use crate::rules_data::missing_data;
pub use crate::satisfaction::drift_value;
pub use crate::stock_ledger::mul_div_floor;
pub use crate::stock_ledger::total_stored_goods;
pub use crate::stock_receipts::HomeSize;
pub use crate::stock_receipts::pop_occupied_stock;
pub use crate::stock_receipts::pop_store_limits;
pub use crate::stock_receipts::receive_building;
pub use crate::stock_receipts::receive_pop;
pub use crate::storage_capacity::building_good_cap;
pub use crate::storage_capacity::storehouse_good_cap;
pub use crate::storage_capacity::volume_used;

/// Light for churches.
pub mod church_light {
    pub use crate::church_light::{lamps, orders};
}

/// The comforts that a class of goods may fill.
pub mod comfort_groups {
    pub use crate::comfort_groups::{
        ComfortGroup, cap_spare, comfort_groups, group_of, set_member_targets,
    };
}

/// Digging for clay, peat and the like.
pub mod digging {
    pub use crate::digging::{
        add_dug, charge, dug_in_year, ground_limit, month_open, most_units, same_owners,
    };
}

/// What homes eat.
pub mod food_energy {
    pub use crate::food_energy::food_ahead::days_to_harvest;
    pub use crate::food_energy::{all_home_burn, household_burn, table_salt_for_a_year};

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
    pub use crate::food_lots::{
        FoodLots, FoodThen, HomeFood, KeptAgain, PlaceFood, divide_lots, is_market_food,
    };
}

/// What a home keeps to eat.
pub mod food_plan {
    pub use crate::food_plan::home::Kept;
    pub use crate::food_plan::short::{
        FOOD_DAYS_KEPT, food_and_line, short_of_food, short_of_food_with,
    };
    pub use crate::food_plan::work::tell;
    pub use crate::food_plan::{GrainPlace, HomePlan, milling_active, ready_pantry};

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
    pub use crate::fuel::{
        comfort_heat, comfort_target, compare_effective_rate, fuel_holding, fuel_ranking,
        fuel_spare, fuel_year_target,
    };

    /// What a home keeps of its fuel.
    pub mod floor {
        pub use crate::fuel::floor::floors;
    }
}

/// What a home holds, by where it lies.
pub mod home_goods {
    pub use crate::home_goods::HomeParts;
}

/// Prices, orders and wants.
pub mod market_data {
    pub use crate::market_data::{
        Destination, Market, Want, resident_signals_with_estates, visitor_signals,
    };

    /// The goods that are present in a place, and those that its people want, without its estates.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn resident_signals(
        rules: &crate::Rules,
        place: &crate::PlaceState,
    ) -> Option<(Vec<bool>, Vec<bool>)> {
        crate::market_data::resident_signals(rules, place)
    }
}

/// Who owns what part of a building.
pub mod ownership_shares {
    pub use crate::ownership_shares::{
        ReadonlyMemo, owner_shares_readonly_cached, single_owner_index, wide_shares,
    };
}

/// Batches of a recipe.
pub mod recipe_batch {
    pub use crate::recipe_batch::{makes, requirements};
}

/// Spoilage.
pub mod spoilage {
    pub use crate::spoilage::{Ages, spoil_expedition};
}

/// The staffing of job pools.
pub mod staffed_production {
    pub use crate::staffed_production::definition;
}

/// The standing of homes.
pub mod status {
    pub use crate::status::{funded_status_rows, herd_plan_with_locks};
}

/// What a store takes in.
pub mod stock_receipts {
    pub use crate::stock_receipts::receipt_room;
}

/// The room of stores.
pub mod storage_capacity {
    pub use crate::storage_capacity::BuildingRoomContext;
}

/// Feed from the stores.
pub mod stored_feed {
    pub use crate::stored_feed::parts_of;
}

/// The inputs of recipes.
pub mod supply {
    pub use crate::supply::planning::{
        credit_repair_reserve, keeps_a_year, month_of_work_tools, plan_order_view_with_reserve,
        repairs_first, work_tool,
    };
    pub use crate::supply::{
        Choice, Input, StockPlan, cached_plan_arc_for_building, choose_payer, fill,
        recipe_supplies, workshop_materials,
    };

    /// The month of a recipe.
    pub mod recipe_month {
        pub use crate::supply::recipe_month::RecipeMonth;
    }

    /// What a workshop holds back.
    pub mod reserve {
        pub use crate::supply::reserve::{WorkshopMonth, workshop_month};
    }
}

/// The data of trade.
pub mod trade_data {
    pub use crate::trade_data::jobs::{deliver_good, lack_of};
    pub use crate::trade_data::{lacks, last_hour};

    /// The data of trips.
    pub mod expedition {
        pub use crate::trade_data::expedition::{
            Expedition, MOST_UNITS, max_fitting, species_of, step,
        };
    }
}

/// What workshops earn.
pub mod workshop_earnings {
    pub use crate::workshop_earnings::{PaymentPart, income, payment, sold};
}

/// The stores of workshops.
pub mod workshop_store {
    pub use crate::workshop_store::{held_ml, held_units};
}
