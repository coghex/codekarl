//! What `ck-economy-trade` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.
//!
//! A module here has the name of the module whose items it opens.

pub use crate::building_orders::building_market_sells;
pub use crate::food_targets::live_food_targets;
pub use crate::herd_capacity::{herd_levels, live_species};
pub use crate::market_orders::{TasteSnapshot, pop_market_holding, pop_target_from_food};
pub use crate::overflow_settlement::receive_goods;
pub use crate::ownership_shares::is_craft_workshop;
pub use crate::rules_data::missing_data;
pub use crate::start_formulas::herd_draw;
pub use crate::stock_receipts::{HomeSize, pop_occupied_stock, pop_store_accepts, receive_pop};

/// Animals as they stand, by where they come from.
pub mod animal_lots {

    /// How many animals there are.
    #[inline]
    #[must_use]
    pub fn heads(lots: &[crate::animal_lots::AnimalLot]) -> u128 {
        crate::animal_lots::heads(lots)
    }

    /// Takes `gone` out of the lots where they stood, as far as there are so many.
    #[inline]
    pub fn remove(
        lots: &mut Vec<crate::animal_lots::AnimalLot>,
        gone: &[crate::animal_lots::AnimalLot],
    ) {
        crate::animal_lots::remove(lots, gone);
    }

    /// Takes the first `most` heads away, or as many as there are, and gives them back.
    #[inline]
    pub fn take_first(
        lots: &mut Vec<crate::animal_lots::AnimalLot>,
        most: u128,
    ) -> Vec<crate::animal_lots::AnimalLot> {
        crate::animal_lots::take_first(lots, most)
    }

    /// What they are worth, from the price of a healthy animal.
    #[inline]
    #[must_use]
    pub fn worth(lots: &[crate::animal_lots::AnimalLot], price: u128) -> u128 {
        crate::animal_lots::worth(lots, price)
    }
}

/// What homes pay with and what they want.
pub mod budget {
    pub use crate::budget::{Destination, FundedOrders, Supplies, Want, fuel_loads};
}

/// Labour owed to lords.
pub mod clientship {

    /// Total labour workers of `pop` across every building at `place`.
    #[inline]
    #[must_use]
    pub fn pop_labour_total(place: &crate::PlaceState, pop: usize) -> u64 {
        crate::clientship::pop_labour_total(place, pop)
    }
}

/// The comforts that a home gathers.
pub mod comfort_groups {
    pub use crate::comfort_groups::{comfort_groups, group_of, set_member_targets};
}

/// Contracts, and the goods and animals they hold.
pub mod contracts {
    pub use crate::contracts::estate_settlement::release_vehicles;
}

/// The arithmetic of meals.
pub mod food_energy {
    pub use crate::food_energy::burn_and_staffing::nearest;
    pub use crate::food_energy::meals_and_nutrients::shortage_fraction;
}

/// The food of people on a trip.
pub mod food_expedition {
    pub use crate::food_expedition::meals::{SUPPER, last_supper_before, supper_count};

    /// Whether freshly packed single-good supplies feed each supper through home.
    #[inline]
    #[must_use]
    pub fn fresh_supplies_feed(
        good: &crate::Good,
        units: u64,
        left: u64,
        home: u64,
        burn: u64,
    ) -> Option<bool> {
        crate::food_expedition::fresh_supplies_feed(good, units, left, home, burn)
    }
}

/// The homes' shares of stored food.
pub mod food_lots {
    pub use crate::food_lots::{FoodStore, PlaceFood, is_market_food};
}

/// What a home keeps to eat.
pub mod food_plan {
    pub use crate::food_plan::home::{Kept, kept_at, kept_with};
    pub use crate::food_plan::short::short_of_food;
}

/// Fuel for homes.
pub mod fuel {

    /// Take burned or given fuel off the comfort that a home set aside first.
    #[inline]
    pub fn debit_comfort_first(
        rules: &crate::Rules,
        pop: &mut crate::PopState,
        good: usize,
        units: u64,
    ) {
        crate::fuel::debit_comfort_first(rules, pop, good, units);
    }
}

/// The monthly step of a herd.
pub mod herd {
    pub use crate::herd::fleece_share;
}

/// The condition of animals.
pub mod herd_condition {
    pub use crate::herd_condition::Group;

    /// What these animals give when they are cut up at once, by good, in whole units: the yields of their kind in their condition, and the
    /// wool that has grown on them, whatever their condition (CK-886).
    ///
    /// # Errors
    /// Returns an error for a good that the rules do not know and for an amount beyond the numbers.
    #[inline]
    pub fn carcasses(
        rules: &crate::Rules,
        species: usize,
        animals: &crate::herd_condition::HerdTransfer,
    ) -> Result<Vec<(usize, u64)>, crate::DataError> {
        crate::herd_condition::carcasses(rules, species, animals)
    }

    /// Animals that starved as they joined others on a movement count as lost at the place, and to the pop that received them if it lives
    /// there. The day's own hunger and the payday's are in the production ledger instead.
    ///
    /// # Errors
    /// Returns an error if a total overflows.
    #[inline]
    pub fn record_starved(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop: Option<usize>,
        species: usize,
        dead: u64,
    ) -> Result<(), crate::DataError> {
        crate::herd_condition::record_starved(rules, place, pop, species, dead)
    }

    /// Refuse a saved economy with animals that cannot stand as it says. With the game hour `now` all animals at home must have been fed
    /// at the last noon before it, or have come since; without it no day of feeding is compared with the clock.
    ///
    /// # Errors
    /// Names the first place where they are.
    #[inline]
    pub fn validate(
        rules: &crate::Rules,
        state: &crate::EconomyState,
        now: Option<u64>,
    ) -> Result<(), crate::DataError> {
        crate::herd_condition::validate(rules, state, now)
    }
}

/// Goods in the homes.
pub mod home_goods {
    pub use crate::home_goods::HomeParts;
}

/// What the last person of a home leaves.
pub mod last_person_assets {
    pub use crate::last_person_assets::nobody_left;
}

/// The prices and the money of the market.
pub mod market {
    pub use crate::market::prices_and_days::{PlacePool, asking_price, willing_price};

    /// The homes' claims on what their own workshops made.
    pub mod own_workshops {
        pub use crate::market::own_workshops::Claims;
    }
}

/// Who owns what part of a building.
pub mod ownership_shares {
    pub use crate::ownership_shares::{
        OwnershipRead, ReadonlyMemo, owner_shares_readonly_all, owner_shares_readonly_all_into,
        wide_shares,
    };
}

/// Spoilage.
pub mod spoilage {

    /// Forecast evenly spread payments from the outbound balance through the stay.
    #[inline]
    #[must_use]
    pub fn forecast_market_payment(
        stock: u64,
        age: u128,
        payment: u64,
        rate: u32,
        market_noons: u64,
    ) -> Option<(u64, u128)> {
        crate::spoilage::forecast_market_payment(stock, age, payment, rate, market_noons)
    }

    /// Forecast receipts spread over market noons, then through the homeward passes.
    #[inline]
    #[must_use]
    pub fn forecast_market_receipts(
        receipts: u64,
        rate: u32,
        market_noons: u64,
        homeward_days: u64,
    ) -> Option<(u64, u128)> {
        crate::spoilage::forecast_market_receipts(receipts, rate, market_noons, homeward_days)
    }

    /// Forecast the same daily passes used by live travelling holdings.
    #[inline]
    #[must_use]
    pub fn forecast_survivors(
        stock: u64,
        remainder: u128,
        rate: u32,
        days: u64,
    ) -> Option<(u64, u128)> {
        crate::spoilage::forecast_survivors(stock, remainder, rate, days)
    }

    /// Split a holding's saved age in proportion to a whole-unit outflow.
    #[inline]
    #[must_use]
    pub fn moved_remainder(stock: u64, remainder: u128, moved: u64) -> Option<u128> {
        crate::spoilage::moved_remainder(stock, remainder, moved)
    }

    /// Move age with stock, converting the stock and its age to the destination units.
    #[inline]
    #[must_use]
    pub fn transfer_remainders(
        stock: (u64, u128),
        destination_stock: (u64, u128),
        moved: u64,
        units_per_good: u64,
    ) -> Option<(u128, u128)> {
        crate::spoilage::transfer_remainders(stock, destination_stock, moved, units_per_good)
    }
}

/// The standing of homes.
pub mod status {

    /// Rebuild the claim at a reader that carries the place's estate snapshot.
    #[inline]
    #[must_use]
    pub fn herd_plan_with_locks(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
        unlocked: bool,
    ) -> Option<crate::status::HerdPlan> {
        crate::status::herd_plan_with_locks(rules, place, locks, unlocked)
    }
}

/// Feed from the stores.
pub mod stored_feed {

    /// What each owner of a building has of `free` units of a good there, by their `shares`. What animals ate this noon comes off the part of
    /// their owner alone.
    ///
    /// # Errors
    /// Names what does not fit.
    #[inline]
    pub fn parts_of(
        building: &crate::BuildingState,
        good: usize,
        free: u128,
        shares: &[u64],
    ) -> Result<Vec<u128>, &'static str> {
        crate::stored_feed::parts_of(building, good, free, shares)
    }
}

/// The noon exchange.
pub mod swap {
    pub use crate::swap::{HouseholdMarket, PlaceMarketSnapshot, TraderView};
}

/// The data of trade.
pub mod trade_data {
    pub use crate::trade_data::{
        BuildParts, Hands, Job, JobKind, Look, MOST_DAYS_AWAY, TradeCounters, Trip, Vehicle,
        convert, free_hand_count, give_up, good_index, in_harness, is_here, lacks, last_hour,
        open_market_reports, place_head, place_held_animals, pop_wage, reserve_hands, return_goods,
        slaughter_held, units_of, valid_taken_apart, validate_market_reports, vehicle_price,
    };

    /// The data of trips, and the arithmetic that needs no place.
    pub mod expedition {
        pub use crate::trade_data::expedition::{
            Delays, Expedition, ExpeditionVehicle, Group, Hours, HoursTotal, Leg, LegFit, Limiter,
            MOST_LEG_PATH, MOST_LEGS, MOST_UNITS, Mode, Phase, Plan, assign_leg, gate_open,
            pace_of, room_for_more, species_of, step, whole,
        };
    }
}

/// The way back to work.
pub mod worker_settlement {
    pub use crate::worker_settlement::{ReturnsTogether, offer_each_return, offer_flagged_returns};
}

/// The earnings of workshops.
pub mod workshop_earnings {

    /// Units of a product that left for pay: sold, loaded for a trip, or paid as a wage or under a contract.
    ///
    /// # Errors
    /// Returns an error if a total overflows.
    #[inline]
    pub fn income(
        rules: &crate::Rules,
        building: &mut crate::BuildingState,
        good: usize,
        units: u64,
        price_milli: u64,
    ) -> Result<(), crate::DataError> {
        crate::workshop_earnings::income(rules, building, good, units, price_milli)
    }
}
