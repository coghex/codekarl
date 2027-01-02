//! What `ck-economy-opening-replay` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::building_orders::building_supply_protection;
pub use crate::building_orders::keep_no_fresh_food_for_keeping;
pub use crate::food_draw::debit_storehouse;
pub use crate::overflow_routes::Reach;
pub use crate::overflow_routes::Reckoned;
pub use crate::overflow_routes::Rooms;
pub use crate::overflow_routes::Route;
pub use crate::overflow_routes::Surplus;
pub use crate::overflow_routes::alms_order;
pub use crate::overflow_routes::give_away;
pub use crate::overflow_routes::needs_draw_order;
pub use crate::overflow_routes::open_to_surplus;
pub use crate::overflow_routes::place_surplus;
pub use crate::overflow_routes::storehouses;
pub use crate::owner_turn::FreshRights;
pub use crate::owner_turn::OwnerTurn;
pub use crate::owner_turn::TurnPool;
pub use crate::ownership_shares::is_craft_workshop;
pub use crate::ownership_shares::owner_shares_readonly;
pub use crate::production_validation::check_recipe_state;
pub use crate::rules_data::missing_data;
pub use crate::satisfaction::apportion_food;
pub use crate::seasonal_accounts::method_suitability_pm;
pub use crate::seasonal_accounts::production_season;
pub use crate::staffed_production::good_staffing;
pub use crate::staffed_production::manager_factor;
pub use crate::staffed_production::pool_staffing;
pub use crate::start_formulas::burns_only_fuel;
pub use crate::start_formulas::food_shares;
pub use crate::start_formulas::makes_clothing;
pub use crate::stock_ledger::mul_div_floor;
pub use crate::stock_receipts::HomeSize;
pub use crate::stock_receipts::building_room;
pub use crate::stock_receipts::pop_store_accepts;
pub use crate::stock_receipts::receive_building_with_caps;
pub use crate::stock_receipts::receive_pop;
pub use crate::stock_receipts::receive_storehouse_with_caps;
pub use crate::stock_receipts::storehouse_physical_stock_checked;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::storage_capacity::LiveCaps;
pub use crate::storage_capacity::ReceiptCaps;
pub use crate::storage_capacity::building_good_cap_with_caps;
pub use crate::storage_capacity::kept_capacity_ml;
pub use crate::storage_capacity::open_stack;
pub use crate::storage_capacity::replayed_target_cap;
pub use crate::storage_capacity::standing_places;

// What its tests need beside that.
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::storage_capacity::building_good_cap;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::storage_capacity::building_target_cap;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::storage_capacity::empty_storehouse_accounts;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::storage_capacity::storehouse_good_cap;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::storage_capacity::storehouse_group;

/// Parts of `building_records`.
pub mod building_records {
    pub use crate::building_records::keeps_a_month;
    pub use crate::building_records::unclaimed;
}

/// Parts of `church_light`.
pub mod church_light {
    pub use crate::church_light::LIGHT;
    pub use crate::church_light::day_need;
    pub use crate::church_light::kept_by_building;
    pub use crate::church_light::lamps;
    pub use crate::church_light::open;
}

/// Parts of `comfort_groups`.
pub mod comfort_groups {
    pub use crate::comfort_groups::classes;
    pub use crate::comfort_groups::comfort_groups;
    pub use crate::comfort_groups::group_of;
}

/// Parts of `daily_recipe`.
pub mod daily_recipe {

    /// Parts of `daily_recipe::keeping`.
    pub mod keeping {
        pub use crate::daily_recipe::keeping::Hour;
        pub use crate::daily_recipe::keeping::has_keeping;
        pub use crate::daily_recipe::keeping::is_fresh;
        pub use crate::daily_recipe::keeping::is_keeping;
        pub use crate::daily_recipe::keeping::keeping_main_good;
        pub use crate::daily_recipe::keeping::plan_to_fit;
    }
}

/// Parts of `digging`.
pub mod digging {
    pub use crate::digging::DugGood;
    pub use crate::digging::DugGround;
    pub use crate::digging::add_dug;
    pub use crate::digging::charge;
    pub use crate::digging::dug_in_year;
    pub use crate::digging::ground_limit;
    pub use crate::digging::month_open;
    pub use crate::digging::most_units;
    pub use crate::digging::same_owners;
}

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

/// Parts of `herd`.
pub mod herd {
    pub use crate::herd::fleece_share;
    pub use crate::herd::opening_fleece;
}

/// Parts of `manure`.
pub mod manure {
    pub use crate::manure::Drying;
    pub use crate::manure::MANURE;
    pub use crate::manure::day_parts;
    pub use crate::manure::good;
    pub use crate::manure::may_gather;
    pub use crate::manure::yearly_milli;
}

/// Parts of `meal_energy`.
pub mod meal_energy {
    pub use crate::meal_energy::burned_daily;
    pub use crate::meal_energy::class_burning_order;
}

/// Parts of `night_soil`.
pub mod night_soil {
    pub use crate::night_soil::output;
    pub use crate::night_soil::whole_units;
}

/// Parts of `opening_hands`.
pub mod opening_hands {
    pub use crate::opening_hands::LevelHands;
    pub use crate::opening_hands::crew;
}

/// Parts of `salting`.
pub mod salting {
    pub use crate::salting::batches_for;
    pub use crate::salting::good;
    pub use crate::salting::left_of;
    pub use crate::salting::less_batches;
    pub use crate::salting::pounds_open;
    pub use crate::salting::salts;
    pub use crate::salting::stored;
}

/// Parts of `spoilage`.
pub mod spoilage {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::spoilage::losses::spoil_place;

    /// Whether nothing that a building opened for its work has an age. The replay only asks this, so the record stays closed.
    #[inline]
    #[must_use]
    pub fn no_opened_input_ages(recipe: &crate::RecipeState) -> bool {
        recipe.pantry_spoilage.is_empty()
    }

    /// Parts of `spoilage::eaten_early`.
    pub mod eaten_early {
        pub use crate::spoilage::eaten_early::EatenEarly;
        pub use crate::spoilage::eaten_early::NightLoss;
        pub use crate::spoilage::eaten_early::night_loss;
    }
}

/// Parts of `stock_receipts`.
pub mod stock_receipts {
    pub use crate::stock_receipts::ProjectedStock;
    pub use crate::stock_receipts::storehouse_stock_with_communal;
}

/// Parts of `stored_feed`.
pub mod stored_feed {
    pub use crate::stored_feed::Eater;
    pub use crate::stored_feed::Home;
    pub use crate::stored_feed::any;
    pub use crate::stored_feed::forget;
    pub use crate::stored_feed::reserve;
    pub use crate::stored_feed::spoil_all;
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

/// Parts of `to_order`.
pub mod to_order {
    pub use crate::to_order::judged;
}

/// Parts of `trade_data`.
pub mod trade_data {
    pub use crate::trade_data::good_index;

    /// Parts of `trade_data::expedition`.
    pub mod expedition {
        pub use crate::trade_data::expedition::species_of;
    }
}

/// Parts of `water`.
pub mod water {
    pub use crate::water::annual_mean;
}

/// Parts of `workshop_store`.
pub mod workshop_store {
    pub use crate::workshop_store::main_good;
}

/// Parts of `storage_capacity`.
pub mod storage_capacity {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::storage_capacity::room_by_places;
}
