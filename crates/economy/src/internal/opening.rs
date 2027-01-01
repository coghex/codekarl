//! What `ck-economy-opening` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::culture_targets::culture_populations;
pub use crate::economy_state::allocate_pop_id;
pub use crate::food_targets::projected_pop_orders;
pub use crate::herd_capacity::herd_levels;
pub use crate::household_state::make_pop;
pub use crate::household_state::merge_into_cohort;
pub use crate::land_limits::choose_terrain;
pub use crate::market_prices::update_daily_prices_selected;
pub use crate::ownership_shares::is_craft_workshop;
pub use crate::ownership_shares::is_workshop_or_camp;
pub use crate::ownership_shares::opening_recipe_culture;
pub use crate::ownership_shares::owner_shares_readonly;
pub use crate::ownership_shares::resolve_owner_shares_for;
pub use crate::rules_data::missing_data;
pub use crate::seasonal_accounts::production_season;
pub use crate::seasonal_accounts::seasonal_accounts;
pub use crate::seasonal_accounts::seed_unpaid_work;
pub use crate::start_formulas::BuildingAssignment;
pub use crate::start_formulas::LevelOutput;
pub use crate::start_formulas::Short;
pub use crate::start_formulas::burns_only_fuel;
pub use crate::start_formulas::camp_building;
pub use crate::start_formulas::carried;
pub use crate::start_formulas::food_shares;
pub use crate::start_formulas::fuel_credit;
pub use crate::start_formulas::herd_draw;
pub use crate::start_formulas::makes_clothing;
pub use crate::start_formulas::opening_output_for_records;
pub use crate::start_formulas::opening_output_of_herds;
pub use crate::start_formulas::starting_method_output;
pub use crate::stock_receipts::HomeSize;
pub use crate::stock_receipts::pop_store_accepts;
pub use crate::stock_receipts::receive_building;
pub use crate::stock_receipts::receive_pop;
pub use crate::stock_receipts::receive_storehouse;
pub use crate::stock_receipts::storehouse_physical_stock_checked;
pub use crate::storage_capacity::building_good_cap;
pub use crate::storage_capacity::building_target_cap;
pub use crate::storage_capacity::empty_storehouse_accounts;
pub use crate::storage_capacity::room_by_cap_and_volume;
pub use crate::storage_capacity::storehouse_good_cap;
pub use crate::storage_capacity::storehouse_group;
pub use crate::storage_capacity::storehouse_group_levels;
pub use crate::storage_capacity::storehouse_physical_stock;
pub use crate::wage_payments::WAGE_HISTORY_MONTHS;

// What its tests need beside that.
pub use crate::budget::Want;
pub use crate::building_orders::building_supply_protection;
pub use crate::choose::journeys::Journey;
pub use crate::choose::journeys::Modes;
pub use crate::choose::journeys::Way;
pub use crate::choose::look_cache::CachedPlace;
pub use crate::choose::look_cache::LookCache;
pub use crate::choose::look_search::Available;
pub use crate::choose::look_search::Decision;
pub use crate::choose::look_search::Looker;
pub use crate::choose::makeable::VehicleParts;
pub use crate::choose::trade_looks::LookReport;
pub use crate::contracts::asset_stage::PlaceAssetStage;
pub use crate::contracts::contract_records::Resource;
pub use crate::food_energy::rules_and_ledgers::YearFood;
pub use crate::food_expedition::meals::feed;
pub use crate::food_targets::live_food_targets;
pub use crate::food_targets::tier_target_units;
pub use crate::food_targets::tier_target_units_for_days;
pub use crate::fuel::fuel_daily_need_at;
pub use crate::fuel::fuel_spare;
pub use crate::fuel::initial_cold_coverage;
pub use crate::fuel::surplus::Origin;
pub use crate::home_goods::HomeParts;
pub use crate::local_employment::JobBudget;
pub use crate::local_employment::fill_monthly_hiring;
pub use crate::local_employment::hiring_cap;
pub use crate::manure::Drying;
pub use crate::market::prices_and_days::MarketFill;
pub use crate::market::prices_and_days::ParticipantKind;
pub use crate::named_population::select_provisional_release;
pub use crate::opening_recipes::project_herds;
pub use crate::opening_replay::OPENING_STOCKS_RULE_VERSION;
pub use crate::opening_replay::PlaceLedger;
pub use crate::opening_replay::ReplayEnd;
pub use crate::opening_replay::caps::BuildingCapSource;
pub use crate::opening_replay::caps::BuildingCaps;
pub use crate::opening_replay::caps::CapTable;
pub use crate::opening_replay::consumption::Households;
pub use crate::opening_replay::error;
pub use crate::opening_replay::food_made::FoodMade;
pub use crate::opening_replay::food_pay::FoodPay;
pub use crate::opening_replay::production::Production;
pub use crate::opening_replay::protection::household::Household;
pub use crate::opening_replay::receipts::Receipts;
pub use crate::opening_replay::recipes::household_need;
pub use crate::opening_replay::replay_place;
pub use crate::opening_replay::replay_place_inner;
pub use crate::opening_replay::stage_a::carry_goods;
pub use crate::opening_replay::stage_a::export_surplus;
pub use crate::opening_replay::stage_a::persist_balances;
pub use crate::opening_replay::stage_a::validate_holdings;
pub use crate::opening_replay::workers_part::WorkersPart as ReplayWorkersPart;
pub use crate::overflow_routes::route_pop_surplus;
pub use crate::place_deaths::remove_with_estates;
pub use crate::recipe::monthly_projection::MonthlyRecipeProjection;
pub use crate::recipe::monthly_projection::monthly_recipe_projection;
pub use crate::rent_collection::rent_basket_milli;
pub use crate::seasonal_accounts::method_suitability_pm;
pub use crate::staffed_production::good_staffing;
pub use crate::stock_receipts::ProjectedStock;
pub use crate::stock_receipts::pop_store_limits;
pub use crate::stock_receipts::receive_building_with_caps;
pub use crate::stock_receipts::receive_own_make_with_caps;
pub use crate::stock_receipts::receive_storehouse_with_caps;
pub use crate::storage_capacity::LiveCaps;
pub use crate::storage_capacity::ReceiptCaps;
pub use crate::storage_capacity::standing_places;
pub use crate::supply::group::Alternative;
pub use crate::supply::group::Group;
pub use crate::supply::group::groups;
pub use crate::swap::PlaceMarketSnapshot;
pub use crate::trade::attendance::count_days_away;
pub use crate::trade::lifecycle::run_trade_hour;
pub use crate::trade::lifecycle::run_trade_hour_with_looks;
pub use crate::trade::lifecycle::start_new_job;
pub use crate::trade_data::expedition::cargo_and_pace::room_for_more;
pub use crate::trade_data::expedition::legs_and_timing::Delays;
pub use crate::trade_data::expedition::legs_and_timing::Leg;
pub use crate::trade_data::expedition::legs_and_timing::Mode;
pub use crate::wage_offers::paid_share;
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

/// Parts of `choose`.
pub mod choose {
    pub use crate::choose::FirstLooks;
    pub use crate::choose::LookObserver;
    pub use crate::choose::LookTaste;
    pub use crate::choose::Party;
    pub use crate::choose::Ways;
    pub use crate::choose::look_taste;
    pub use crate::choose::run_first_looks;
}

/// Parts of `clientship`.
pub mod clientship {
    pub use crate::clientship::record_opening_contracts;
}

/// Parts of `contracts`.
pub mod contracts {
    pub use crate::contracts::ContractBook;
    pub use crate::contracts::PlaceEstateLocks;
    pub use crate::contracts::month_food_reference;
    pub use crate::contracts::opening_credit;
}

/// Parts of `daily_recipe`.
pub mod daily_recipe {
    pub use crate::daily_recipe::recipe_order;

    /// Parts of `daily_recipe::keeping`.
    pub mod keeping {
        pub use crate::daily_recipe::keeping::is_keeping;
    }
}

/// Parts of `expedition`.
pub mod expedition {
    pub use crate::expedition::Hours;
    pub use crate::expedition::OpeningRules;
    pub use crate::expedition::Phase;
    pub use crate::expedition::SUPPER;
    pub use crate::expedition::complete_return;
    pub use crate::expedition::feed_one;
    pub use crate::expedition::plan_ticks;
    pub use crate::expedition::ratio;
    pub use crate::expedition::species_of;
    pub use crate::expedition::step;
    pub use crate::expedition::whole;
}

/// Parts of `food_energy`.
pub mod food_energy {
    pub use crate::food_energy::FoodHistory;
    pub use crate::food_energy::is_table_salt;
    pub use crate::food_energy::sun_millionths;
    pub use crate::food_energy::table_salt_for_a_year;
}

/// Parts of `food_plan`.
pub mod food_plan {
    pub use crate::food_plan::FoodDay;
}

/// Parts of `fresh_food`.
pub mod fresh_food {
    pub use crate::fresh_food::FreshWants;
    pub use crate::fresh_food::household_wants;
}

/// Parts of `fuel`.
pub mod fuel {
    pub use crate::fuel::assign_comfort_with_locks;
    pub use crate::fuel::comfort_target;
    pub use crate::fuel::fuel_holding;
    pub use crate::fuel::fuel_year_need;
    pub use crate::fuel::fuel_year_target;
}

/// Parts of `good_market`.
pub mod good_market {
    pub use crate::good_market::opening_markets;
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

/// Parts of `market`.
pub mod market {
    pub use crate::market::run_opening_market;
}

/// Parts of `meal_energy`.
pub mod meal_energy {
    pub use crate::meal_energy::class_burning_order;
}

/// Parts of `opening_hands`.
pub mod opening_hands {
    pub use crate::opening_hands::Crew;
    pub use crate::opening_hands::FreeHands;
    pub use crate::opening_hands::JobHands;
    pub use crate::opening_hands::LevelHands;
    pub use crate::opening_hands::Levels;
    pub use crate::opening_hands::crew;
    pub use crate::opening_hands::work_output;
    pub use crate::opening_hands::working_crew;
}

/// Parts of `opening_replay`.
pub mod opening_replay {
    pub use crate::opening_replay::StageAInput;
    pub use crate::opening_replay::replay_world;
    pub use crate::opening_replay::seen_by;
    pub use crate::opening_replay::without_pans;
    pub use crate::opening_replay::year_before;
    pub use crate::opening_replay::year_clip;
}

/// Parts of `ownership_shares`.
pub mod ownership_shares {
    pub use crate::ownership_shares::owner_kind;
}

/// Parts of `place_hiring`.
pub mod place_hiring {
    pub use crate::place_hiring::Idle;
    pub use crate::place_hiring::most_idle;
}

/// Parts of `population_moves`.
pub mod population_moves {
    pub use crate::population_moves::append_pop;
}

/// Parts of `recipe`.
pub mod recipe {
    pub use crate::recipe::Candidate;
    pub use crate::recipe::allocate;
}

/// Parts of `salting`.
pub mod salting {
    pub use crate::salting::good;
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

/// Parts of `start_formulas`.
pub mod start_formulas {
    pub use crate::start_formulas::Division;
    pub use crate::start_formulas::FOOD;
    pub use crate::start_formulas::FUEL;
    pub use crate::start_formulas::LevelOutput;
    pub use crate::start_formulas::MONTH_DAYS;
    pub use crate::start_formulas::YEAR_DAYS;
    pub use crate::start_formulas::YEAR_KCAL;
    pub use crate::start_formulas::contribution;
    pub use crate::start_formulas::fresh_goods;
    pub use crate::start_formulas::from_herds;
    pub use crate::start_formulas::fuel_credit;
    pub use crate::start_formulas::month_part;
}

/// Parts of `status`.
pub mod status {
    pub use crate::status::sample_place;
}

/// Parts of `storage_capacity`.
pub mod storage_capacity {
    pub use crate::storage_capacity::room_by_places;
}

/// Parts of `supply`.
pub mod supply {
    pub use crate::supply::Walked;
    pub use crate::supply::walk_purposes;
}

/// Parts of `swap`.
pub mod swap {
    pub use crate::swap::TraderView;
    pub use crate::swap::trader_view_with_taste;
}

/// Parts of `to_order`.
pub mod to_order {
    pub use crate::to_order::judged;
}

/// Parts of `trade`.
pub mod trade {
    pub use crate::trade::Look;
    pub use crate::trade::convert;
    pub use crate::trade::give_vehicle;
}

/// Parts of `upkeep`.
pub mod upkeep {
    pub use crate::upkeep::ShearMonth;
}

/// Parts of `wage_offers`.
pub mod wage_offers {
    pub use crate::wage_offers::commit_wage_offers_for_days;
}
