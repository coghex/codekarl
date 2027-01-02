//! Trade between places: vehicles and the jobs that build them, the trips of traders, and how a trader chooses one.

#![deny(unsafe_code)]

#[cfg(test)]
use std::{collections::BTreeMap, error::Error, fs, path::Path};

#[cfg(test)]
use ck_sim::{CanonicalError, Date};

use ck_economy::internal::trade::{
    HomeSize, TasteSnapshot, clientship, herd, herd_draw, herd_levels, is_craft_workshop,
    last_person_assets, live_species, missing_data, ownership_shares, pop_market_holding,
    pop_occupied_stock, pop_store_accepts, receive_pop, stored_feed, workshop_earnings,
};
#[cfg(test)]
use ck_economy::internal::trade_tests::empty_storehouse_accounts;
#[cfg(test)]
use ck_economy::internal::trade_tests::leave_allowance;
#[cfg(test)]
use ck_economy::internal::trade_tests::owner_shares_readonly;
#[cfg(test)]
use ck_economy::internal::trade_tests::pop_store_limits;
#[cfg(test)]
use ck_economy::internal::trade_tests::total_stored_goods;
#[cfg(test)]
use ck_economy::*;
use ck_economy::{
    Assigned, BuildingState, DataError, EconomyState, FarmlandQuality, Good, HerdSpecies,
    PlaceState, Rules, SupperState, VehicleKind, away, deaths, disease, population,
    rehydrate_market_prices, resolve_owner_shares,
};
#[cfg(test)]
use ck_economy::{
    Employment, Job, JobKind, PlaceTrade, TradeCounters, Vehicle, fractions, good_market,
    initialize_supper,
};
#[cfg(test)]
use ck_economy_consumption::clothing;
use ck_economy_consumption::culture_goods;
use ck_economy_consumption::internal::trade::{
    building_market_sells, comfort_groups, food_lots, home_goods, live_food_targets,
    pop_target_from_food, receive_goods,
};
use ck_economy_hiring::internal::worker_settlement;
use ck_economy_market::internal::budget;
#[cfg(test)]
use ck_economy_market::internal::testing::daily_market_orders;
use ck_economy_production::daily_production;
#[cfg(test)]
use ck_economy_test_support as fixtures;

mod choose;
mod expedition;
pub mod internal;
mod trade;

#[cfg(test)]
mod choose_tests;
#[cfg(test)]
mod expedition_tests;
#[cfg(test)]
mod tide_tests;
#[cfg(test)]
mod trade_tests;

pub use choose::{
    ConcurrentJourney, FirstLooks, Journey, LookEvent, LookObserver, LookReport, LookTrace, Modes,
    Paces, Party, Way, Ways, fastest_paces,
};
pub use trade::{
    TradeOrders, run_trade_hour, run_trade_hour_with_looks, run_trade_hour_with_looks_and_quality,
    run_trade_hour_with_quality, validate_trade_state, validate_trade_state_at,
};

/// What this crate takes of `animal_lots`: what it shows to everyone and its internal parts.
mod animal_lots {
    pub(crate) use ck_economy::animal_lots::{AnimalLot, Stand};
    pub(crate) use ck_economy::internal::trade::animal_lots::{heads, remove, take_first, worth};
}
/// What this crate takes of `contracts`: what it shows to everyone and its internal parts.
mod contracts {
    #[cfg(test)]
    pub(crate) use ck_economy::contracts::*;
    pub(crate) use ck_economy::contracts::{ContractBook, PlaceEstateLocks, Resource};
    pub(crate) use ck_economy_consumption::internal::trade::contracts::release_vehicles;
}
/// What this crate takes of `food_energy`: what it shows to everyone and its internal parts.
mod food_energy {
    #[cfg(test)]
    pub(crate) use ck_economy::food_energy::*;
    pub(crate) use ck_economy::internal::trade::food_energy::{nearest, shortage_fraction};
}
/// What this crate takes of `food_expedition`: what it shows to everyone and its internal parts.
mod food_expedition {
    pub(crate) use ck_economy::food_expedition::{FoodRoster, dispatched_roster, planning_roster};
    pub(crate) use ck_economy::internal::trade::food_expedition::{
        SUPPER, fresh_supplies_feed, last_supper_before, supper_count,
    };
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) use ck_economy::internal::trade_tests::food_expedition::*;
}
/// What this crate takes of `food_plan`: what it shows to everyone and its internal parts.
mod food_plan {
    pub(crate) use ck_economy::internal::trade::food_plan::Kept;
    pub(crate) use ck_economy_consumption::internal::trade::food_plan::{
        kept_at, kept_with, short_of_food,
    };
    #[cfg(test)]
    pub(crate) use ck_economy_consumption::internal::trade_tests::food_plan::*;
}
/// What this crate takes of `fuel`: what it shows to everyone and its internal parts.
mod fuel {
    #[cfg(test)]
    pub(crate) use ck_economy::fuel::*;
    pub(crate) use ck_economy_consumption::internal::trade::fuel::debit_comfort_first;
}
/// What this crate takes of `grazing`: what it shows to everyone and its internal parts.
mod grazing {
    #[cfg(test)]
    pub(crate) use ck_economy::grazing::*;
    #[cfg(test)]
    pub(crate) use ck_economy::internal::trade_tests::grazing::*;
}
/// What this crate takes of `herd_condition`: what it shows to everyone and its internal parts.
mod herd_condition {
    #[cfg(test)]
    pub(crate) use ck_economy::herd_condition::*;
    pub(crate) use ck_economy::herd_condition::{Conditions, HerdTransfer};
    pub(crate) use ck_economy::internal::trade::herd_condition::{
        Group, carcasses, herd_of_job, record_starved, take_heads, validate,
    };
}
/// What this crate takes of `market`: what it shows to everyone and its internal parts.
mod market {
    #[cfg(test)]
    pub(crate) use ck_economy_market::internal::market::pop_fuel_target_heat;
    pub(crate) use ck_economy_market::internal::market::{
        PlacePool, asking_price, own_workshops, willing_price,
    };
}
/// What this crate takes of `spoilage`: what it shows to everyone and its internal parts.
mod spoilage {
    pub(crate) use ck_economy::internal::trade::spoilage::{
        forecast_market_payment, forecast_market_receipts, forecast_survivors, moved_remainder,
        transfer_remainders,
    };
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) use ck_economy::internal::trade_tests::spoilage::*;
    pub(crate) use ck_economy::spoilage::Ages;
}
/// What this crate takes of `status`: what it shows to everyone and its internal parts.
mod status {
    pub(crate) use ck_economy::internal::trade::status::herd_plan_with_locks;
    #[cfg(test)]
    pub(crate) use ck_economy::status::*;
}
/// What this crate takes of `swap`: what it shows to everyone and its internal parts.
mod swap {
    #[cfg(test)]
    pub(crate) use ck_economy_market::internal::swap::*;
    pub(crate) use ck_economy_market::internal::swap::{
        HouseholdMarket, PlaceMarketSnapshot, TraderView,
    };
}
/// The data of trade, which lie in `ck-economy`.
mod trade_data {
    pub(crate) use ck_economy::internal::trade::trade_data::{
        BuildParts, Hands, Job, JobKind, Look, MOST_DAYS_AWAY, TradeCounters, Trip, Vehicle,
        convert, free_hand_count, give_up, good_index, in_harness, is_here, lacks, last_hour,
        open_market_reports, place_head, place_held_animals, pop_wage, reserve_hands, return_goods,
        slaughter_held, units_of, valid_taken_apart, validate_market_reports, vehicle_price,
    };
    #[cfg(test)]
    pub(crate) use ck_economy::internal::trade_tests::trade_data::*;

    /// The data of trips.
    pub(crate) mod expedition {
        pub(crate) use ck_economy::internal::trade::trade_data::expedition::{
            Delays, Expedition, ExpeditionVehicle, Group, Hours, HoursTotal, Leg, LegFit, Limiter,
            MOST_LEG_PATH, MOST_LEGS, MOST_UNITS, Mode, Phase, Plan, assign_leg, gate_open,
            pace_of, room_for_more, species_of, step, whole,
        };
        #[cfg(any(test, feature = "test-fixtures"))]
        pub(crate) use ck_economy::internal::trade_tests::trade_data::expedition::*;
    }
}
/// What the tests read of `place_ageing`.
#[cfg(test)]
mod place_ageing {
    pub(crate) use ck_economy::internal::trade_tests::place_ageing::*;
    pub(crate) use ck_economy::place_ageing::*;
}
/// What the tests read of `place_deaths`.
#[cfg(test)]
mod place_deaths {
    pub(crate) use ck_economy::place_deaths::*;
}
