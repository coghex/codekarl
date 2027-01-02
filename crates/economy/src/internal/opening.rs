//! What `ck-economy-opening` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::building_records::WAGE_HISTORY_MONTHS;
pub use crate::economy_state::allocate_pop_id;
pub use crate::herd_capacity::herd_levels;
pub use crate::household_state::make_pop;
pub use crate::household_state::merge_into_cohort;
pub use crate::land_limits::choose_terrain;
pub use crate::level_records::seasonal_accounts;
pub use crate::math::herd_draw;
pub use crate::method_rules::production_season;
pub use crate::ownership_shares::is_craft_workshop;
pub use crate::ownership_shares::is_workshop_or_camp;
pub use crate::ownership_shares::opening_recipe_culture;
pub use crate::ownership_shares::owner_shares_readonly;
pub use crate::ownership_shares::resolve_owner_shares_for;
pub use crate::rules_data::missing_data;
pub use crate::stock_receipts::HomeSize;
pub use crate::stock_receipts::pop_store_accepts;
pub use crate::stock_receipts::receive_pop;
pub use crate::stock_receipts::storehouse_physical_stock_checked;
pub use crate::storage_capacity::empty_storehouse_accounts;
pub use crate::storage_capacity::room_by_cap_and_volume;
pub use crate::storage_capacity::storehouse_group;
pub use crate::storage_capacity::storehouse_group_levels;
pub use crate::storage_capacity::storehouse_physical_stock;

pub use crate::contracts::PlaceAssetStage;
pub use crate::contracts::Resource;
pub use crate::food_energy::rules_and_ledgers::YearFood;
pub use crate::food_expedition::meals::feed;
pub use crate::level_records::method_suitability_pm;
pub use crate::local_employment::JobBudget;
pub use crate::local_employment::fill_monthly_hiring;
pub use crate::local_employment::hiring_cap;
pub use crate::manure::Drying;
pub use crate::named_population::select_provisional_release;
pub use crate::overflow_routes::route_pop_surplus;
pub use crate::staffed_production::good_staffing;
pub use crate::state_records::fuel::Origin;
pub use crate::state_records::supply_groups::Alternative;
pub use crate::state_records::supply_groups::Group;
pub use crate::stock_receipts::ProjectedStock;
pub use crate::stock_receipts::pop_store_limits;
pub use crate::stock_receipts::receive_building_with_caps;
pub use crate::stock_receipts::receive_own_make_with_caps;
pub use crate::stock_receipts::receive_storehouse_with_caps;
pub use crate::storage_capacity::ReceiptCaps;
pub use crate::storage_capacity::standing_places;
pub use crate::trade_data::expedition::cargo_and_pace::room_for_more;
pub use crate::trade_data::expedition::legs_and_timing::Delays;
pub use crate::trade_data::expedition::legs_and_timing::Leg;
pub use crate::trade_data::expedition::legs_and_timing::Mode;
pub use crate::water::spread;

/// Parts of `building_condition`.
pub mod building_condition {
    pub use crate::building_condition::StructuralCondition;
}

/// Parts of `building_records`.
pub mod building_records {
    pub use crate::building_records::recipe_state_at_start;
    pub use crate::building_records::unclaimed;
}

/// Parts of `contracts`.
pub mod contracts {
    pub use crate::contracts::ContractBook;
    pub use crate::contracts::PlaceEstateLocks;
    pub use crate::contracts::month_food_reference;
}

/// Parts of `daily_recipe`.
pub mod daily_recipe {
    /// Parts of `daily_recipe::keeping`.
    pub mod keeping {
        pub use crate::method_rules::is_keeping;
    }
}

/// Parts of `expedition`.
pub mod expedition {
    pub use crate::food_expedition::SUPPER;
    pub use crate::food_expedition::feed_one;
    pub use crate::trade_data::expedition::Hours;
    pub use crate::trade_data::expedition::OpeningRules;
    pub use crate::trade_data::expedition::Phase;
    pub use crate::trade_data::expedition::ratio;
    pub use crate::trade_data::expedition::species_of;
    pub use crate::trade_data::expedition::step;
    pub use crate::trade_data::expedition::whole;
}

/// Parts of `food_energy`.
pub mod food_energy {
    pub use crate::food_energy::FoodHistory;
}

/// Parts of `food_plan`.
pub mod food_plan {
    pub use crate::food_plan::FoodDay;
}

/// Parts of `fuel`.
pub mod fuel {
    pub use crate::ledger_ops::fuel_holding;
    pub use crate::ledger_ops::fuel_year_need;
    pub use crate::ledger_ops::fuel_year_target;
}

/// Parts of `herd`.
pub mod herd {
    pub use crate::herd::opening_fleece;
}

/// Parts of `land_claims`.
pub mod land_claims {
    pub use crate::land_claims::LandBudget;
    pub use crate::land_claims::TerrainClaims;
}

/// Parts of `meal_energy`.
pub mod meal_energy {
    pub use crate::food_rules::class_burning_order;
}

/// Parts of `ownership_shares`.
pub mod ownership_shares {
    pub use crate::ownership_shares::owner_kind;
}

/// Parts of `local_employment`.
pub mod local_employment {
    pub use crate::local_employment::{Idle, most_idle};
}

/// Parts of `population_moves`.
pub mod population_moves {
    pub use crate::population_moves::append_pop;
}

/// Parts of `salting`.
pub mod salting {
    pub use crate::rules_data::good;
}

/// Parts of `spoilage`.
pub mod spoilage {
    pub use crate::spoilage::effective_rate;
    pub use crate::spoilage::forecast_survivors;
    pub use crate::spoilage::keep_days;
    pub use crate::spoilage::member_allowance;
    pub use crate::spoilage::moved_remainder;
    pub use crate::spoilage::multiplier;
    pub use crate::spoilage::spoil_expedition;
}

/// Parts of `status`.
pub mod status {
    pub use crate::status::sample_place;
}

/// Parts of `storage_capacity`.
pub mod storage_capacity {
    pub use crate::storage_capacity::room_by_places;
}

/// Parts of `to_order`.
pub mod to_order {
    pub use crate::method_rules::judged;
}

/// Parts of `trade`.
pub mod trade {
    pub use crate::trade_data::Look;
    pub use crate::trade_data::convert;
}

/// Parts of `upkeep`.
pub mod upkeep {
    pub use crate::upkeep::ShearMonth;
}
