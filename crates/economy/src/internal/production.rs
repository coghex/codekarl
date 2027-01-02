//! What `ck-economy-production` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.
//!
//! A module here has the name of the module whose items it opens.

pub use crate::building_records::WAGE_HISTORY_MONTHS;
pub use crate::herd_capacity::herd_standard_level;
pub use crate::herd_capacity::herding_care_exact;
pub use crate::herd_capacity::herding_soft_maximums_exact;
pub use crate::ledger_ops::food_postings::record_food_receipt;
pub use crate::ledger_ops::food_postings::record_shared_food_payment;
pub use crate::ledger_ops::no_building_fuel_reserves;
pub use crate::level_records::method_suitability_pm;
pub use crate::method_rules::production_season;
pub use crate::ownership_shares::is_craft_workshop;
pub use crate::ownership_shares::owner_shares_readonly;
pub use crate::ownership_shares::storage_keeper_pool;
pub use crate::rules_data::missing_data;
pub use crate::staffed_production::attributed_job_days_exact;
pub use crate::staffed_production::good_staffing;
pub use crate::staffed_production::manager_factor;
pub use crate::staffed_production::pool_staffing;
pub use crate::staffed_production::standing_job_pools;
pub use crate::state_records::debit_storehouse;
pub use crate::state_records::moves::PendingOverflow;
pub use crate::stock_ledger::mul_div_floor;
pub use crate::stock_receipts::receive_own_make_with_caps;
pub use crate::stock_receipts::receive_pop;
pub use crate::storage_capacity::standing_places;

/// Of `building_condition`.
pub mod building_condition {
    pub use crate::building_condition::building_class_ranking_with_supply;
    pub use crate::building_condition::cheapest_building_class_member;
    pub use crate::building_condition::compare_class_rate;
    pub use crate::building_condition::forecast_annual_maintenance_cost;
    pub use crate::building_condition::repair_economics::standing_units;
    pub use crate::building_condition::reserved_building_pantry;
    pub use crate::rules_data::building_class_supply;
    pub use crate::state_records::condition::RepairIntent;
    pub use crate::state_records::condition::RepairSource;
    pub use crate::state_records::condition::StructuralCondition;
}

/// Of `building_records`.
pub mod building_records {
    pub use crate::building_records::BuildingState;
    pub use crate::building_records::WAGE_HISTORY_MONTHS;
    pub use crate::building_records::keeps_a_month;
    pub use crate::building_records::unclaimed;
}

/// Of `contract_data`.
pub mod contract_data {
    /// Of `contract_data::book`.
    pub mod book {
        pub use crate::contract_data::book::ContractBook;
    }
}

/// Of `core_errors`.
pub mod core_errors {
    pub use crate::core_errors::DataError;
}

/// Of `daily_rounding`.
pub mod daily_rounding {
    pub use crate::daily_rounding::post_daily_container_fraction;
    pub use crate::daily_rounding::post_daily_fraction;
    pub use crate::daily_rounding::post_daily_output_fraction;
    pub use crate::daily_rounding::preview_daily_fraction;
    pub use crate::state_records::work::Direction;
    pub use crate::state_records::work::MonthlyRound;
}

/// Of `food_credit`.
pub mod food_credit {
    pub use crate::food_credit::output_lots;
    pub use crate::food_credit::take_lots;
    pub use crate::state_records::moves::CreditLot;
}

/// Of `food_rules`.
pub mod food_rules {
    pub use crate::food_rules::class_burning_order;
    pub use crate::food_rules::profile_order;
    pub use crate::food_rules::profile_weights;
}

/// Of `fuel`.
pub mod fuel {
    pub use crate::rules_data::cheapest_class_member;
    pub use crate::rules_data::class_ranking_with_effective;
    pub use crate::rules_data::compare_effective_rate;
}

/// Of `ground_capacity`.
pub mod ground_capacity {
    pub use crate::ground_capacity::Usage;
    pub use crate::ground_capacity::capacity_grounds;
    pub use crate::ground_capacity::free_capacity;
}

/// Of `herd`.
pub mod herd {
    pub use crate::herd::ResultStep;
    pub use crate::herd::Step;
    pub use crate::herd::fleece_share;
    pub use crate::herd::grow_fleece;
    pub use crate::herd::step;
}

/// Of `herd_condition`.
pub mod herd_condition {
    pub use crate::herd_condition::Give;
    pub use crate::herd_condition::carcass_milli;
    pub use crate::herd_condition::milk_share;
    pub use crate::herd_condition::net_births;
    pub use crate::herd_condition::share_pm;
    pub use crate::herd_condition::take_heads;
    pub use crate::herd_condition::worth;
    pub use crate::state_records::herds::Conditions;
    pub use crate::state_records::herds::FULL;
}

/// Of `household_rules`.
pub mod household_rules {
    pub use crate::household_rules::Good;
}

/// Of `land_claims`.
pub mod land_claims {
    pub use crate::land_claims::MATERIALS;
}

/// Of `ledger_ops`.
pub mod ledger_ops {
    pub use crate::ledger_ops::DrawSource;
    pub use crate::ledger_ops::JobDays;
    pub use crate::ledger_ops::PresentCrews;
    pub use crate::ledger_ops::debit_building;
    pub use crate::ledger_ops::draw_unlocked;
    pub use crate::ledger_ops::fraction_value;
    pub use crate::ledger_ops::fuel_holding;
    pub use crate::ledger_ops::fuel_margin_allows;
    pub use crate::ledger_ops::fuel_year_target;
    pub use crate::ledger_ops::held;
    pub use crate::ledger_ops::level_staffed_exact;
    pub use crate::ledger_ops::level_staffed_micro;
    pub use crate::ledger_ops::levels;
    pub use crate::ledger_ops::reckon;
    pub use crate::ledger_ops::requirements;
    pub use crate::ledger_ops::retain_locked;
    pub use crate::ledger_ops::set_weighed;
    pub use crate::ledger_ops::spend;
    pub use crate::ledger_ops::spend_tallow;
    pub use crate::ledger_ops::split_fraction;
    pub use crate::ledger_ops::within_spare_for;
    pub use crate::ledger_ops::worked_pay;
    pub use crate::ledger_ops::works_on_spare;
    pub use crate::ledger_ops::zero;

    /// Of `ledger_ops::comfort`.
    pub mod comfort {
        pub use crate::ledger_ops::comfort::comfort_groups;
        pub use crate::ledger_ops::comfort::group_of;
    }

    /// Of `ledger_ops::food_postings`.
    pub mod food_postings {
        pub use crate::ledger_ops::food_postings::record_food_kcal;
        pub use crate::ledger_ops::food_postings::record_food_payment;
        pub use crate::ledger_ops::food_postings::record_food_receipt;
        pub use crate::ledger_ops::food_postings::record_shared_food_payment;
        pub use crate::ledger_ops::food_postings::record_shared_food_receipt;
        pub use crate::ledger_ops::food_postings::take_food_credit;
    }

    /// Of `ledger_ops::made_room`.
    pub mod made_room {
        pub use crate::ledger_ops::made_room::best_output;
        pub use crate::ledger_ops::made_room::held_ml;
        pub use crate::ledger_ops::made_room::held_units;
        pub use crate::ledger_ops::made_room::made_room;
        pub use crate::ledger_ops::made_room::main_good;
        pub use crate::ledger_ops::made_room::overflow;
    }
}

/// Of `level_records`.
pub mod level_records {
    pub use crate::level_records::method_suitability_pm;
    pub use crate::level_records::seasonal_accounts;
}

/// Of `manure`.
pub mod manure {
    pub use crate::manure::good;
    pub use crate::method_rules::MANURE;
}

/// Of `math`.
pub mod math {
    pub use crate::math::herd_draw;
}

/// Of `method_rules`.
pub mod method_rules {
    pub use crate::method_rules::KEEPS_DAYS;
    pub use crate::method_rules::RecipeInput;
    pub use crate::method_rules::has_keeping;
    pub use crate::method_rules::is_fresh;
    pub use crate::method_rules::is_keeping;
    pub use crate::method_rules::judged;
    pub use crate::method_rules::judging;
    pub use crate::method_rules::method_uses_input;
    pub use crate::method_rules::production_season;
    pub use crate::method_rules::salts;
    pub use crate::method_rules::serves;
}

/// Of `ownership_shares`.
pub mod ownership_shares {
    pub use crate::ownership_shares::is_farm_like;
}

/// Of `recruitment`.
pub mod recruitment {}

/// Of `rules_data`.
pub mod rules_data {
    pub use crate::rules_data::GOOD;
    pub use crate::rules_data::Rules;
    pub use crate::rules_data::RulesIdentity;
    pub use crate::rules_data::building_class_supply;
    pub use crate::rules_data::cheapest_class_member;
    pub use crate::rules_data::class_ranking;
    pub use crate::rules_data::class_ranking_with_effective;
    pub use crate::rules_data::good;
    pub use crate::rules_data::is_home_fuel;
    pub use crate::rules_data::is_zero_procurement_input;
    pub use crate::rules_data::is_zero_procurement_recipe_input;
    pub use crate::rules_data::missing_data;
}

/// Of `spoilage`.
pub mod spoilage {
    pub use crate::spoilage::PlaceLoss;
    pub use crate::spoilage::effective_rate;
    pub use crate::spoilage::keep_days;
    pub use crate::spoilage::member_allowance;
    pub use crate::spoilage::multiplier;
    pub use crate::state_records::spoilage::Ages;
    pub use crate::state_records::spoilage::moved_remainder;

    /// Of `spoilage::eaten_early`.
    pub mod eaten_early {
        pub use crate::spoilage::eaten_early::valid;
    }

    /// Of `spoilage::losses`.
    pub mod losses {
        pub use crate::spoilage::losses::spoil_place_with_caps;
    }
}

/// Of `staffed_production`.
pub mod staffed_production {
    pub use crate::staffed_production::definition;
}

/// Of `state_records`.
pub mod state_records {
    pub use crate::state_records::HoldSplit;
    pub use crate::state_records::debit_hold;
    pub use crate::state_records::split_hold;

    /// Of `state_records::evening`.
    pub mod evening {
        pub use crate::state_records::evening::store;
    }

    /// Of `state_records::fuel`.
    pub mod fuel {
        pub use crate::state_records::fuel::LookFuel;
        pub use crate::state_records::fuel::MorningSpare;
        pub use crate::state_records::fuel::Reckoning;
        pub use crate::state_records::fuel::Spare;
        pub use crate::state_records::fuel::SpareFuel;
        pub use crate::state_records::fuel::SpareTallow;
        pub use crate::state_records::fuel::Taken;
    }

    /// Of `state_records::moves`.
    pub mod moves {
        pub use crate::state_records::moves::PendingOverflow;
    }

    /// Of `state_records::supply`.
    pub mod supply {
        pub use crate::state_records::supply::Alternative;
        pub use crate::state_records::supply::BuildingTargets;
        pub use crate::state_records::supply::Cache;
        pub use crate::state_records::supply::CacheState;
        pub use crate::state_records::supply::CachedBuilding;
        pub use crate::state_records::supply::Choice;
        pub use crate::state_records::supply::Input;
        pub use crate::state_records::supply::MilkFoodKey;
        pub use crate::state_records::supply::PlanKey;
        pub use crate::state_records::supply::Purpose;
        pub use crate::state_records::supply::RecipeLot;
        pub use crate::state_records::supply::Requirement;
        pub use crate::state_records::supply::StockPlan;
        pub use crate::state_records::supply::TargetsKey;
        pub use crate::state_records::supply::WithoutKeeping;
    }

    /// Of `state_records::supply_groups`.
    pub mod supply_groups {
        pub use crate::state_records::supply_groups::Alternative;
        pub use crate::state_records::supply_groups::Group;
    }

    /// Of `state_records::work`.
    pub mod work {
        pub use crate::state_records::work::HomeStore;
        pub use crate::state_records::work::Homes;
        pub use crate::state_records::work::Order;
        pub use crate::state_records::work::ToOrder;
        pub use crate::state_records::work::billionths;
        pub use crate::state_records::work::fail;
        pub use crate::state_records::work::saved_quantity;
        pub use crate::state_records::work::split_saved;
    }
}

/// Of `stock_receipts`.
pub mod stock_receipts {
    pub use crate::stock_receipts::HomeSize;
    pub use crate::stock_receipts::ProjectedStock;
    pub use crate::stock_receipts::building_room;
    pub use crate::stock_receipts::ordinary_make_accepts;
    pub use crate::stock_receipts::pop_store_accepts;
    pub use crate::stock_receipts::receive_building_with_caps;
    pub use crate::stock_receipts::receive_storehouse_with_caps;
    pub use crate::stock_receipts::storehouse_room_with_caps;
}

/// Of `storage_capacity`.
pub mod storage_capacity {
    pub use crate::storage_capacity::ReceiptCaps;
    pub use crate::storage_capacity::building_good_cap_with_caps;
    pub use crate::storage_capacity::standing_places;
    pub use crate::storage_capacity::storehouse_good_cap_with_caps;
    pub use crate::storage_capacity::volume_used;
}

/// Of `stored_feed`.
pub mod stored_feed {
    pub use crate::stored_feed::valid_in;
}

/// Of `trade_data`.
pub mod trade_data {
    pub use crate::trade_data::good_index;
}

/// Of `upkeep`.
pub mod upkeep {
    pub use crate::upkeep::level_needs::Period;
    pub use crate::upkeep::level_needs::container_needs;
    pub use crate::upkeep::level_needs::schedule_levels_exact;
    pub use crate::upkeep::monthly_forecast::ForecastMonthUpkeep;
    pub use crate::upkeep::monthly_forecast::forecast_month_upkeep;
    pub use crate::upkeep::monthly_forecast::forecast_month_upkeep_disposable;
    pub use crate::upkeep::monthly_forecast::protect_forecast_reserves;
    pub use crate::upkeep::tool_use::ToolUse;
}

/// Of `water`.
pub mod water {
    pub use crate::water::annual_mean;
    pub use crate::water::day_factor;
    pub use crate::water::spreads;
}

/// Of `workshop_earnings`.
pub mod workshop_earnings {
    pub use crate::state_records::work::WorkshopEarnings;
    pub use crate::workshop_earnings::income;
    pub use crate::workshop_earnings::taken_home;
    pub use crate::workshop_earnings::wages;
}
