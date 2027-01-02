//! What only the tests of `ck-economy-production` need of the private parts of this crate. It is in no production build.
//!
//! A module here has the name of the module whose items it opens.

/// Of `building_condition`.
pub mod building_condition {
    pub use crate::building_condition::repair_progress::take_daily_repair_work;
}

/// Of `building_records`.
pub mod building_records {
    pub use crate::building_records::WAGE_HISTORY_MONTHS;
    /// Of `building_records`.
    ///
    /// # Errors
    /// Returns an error for bytes that are no level records.
    pub fn decode_level_records(
        input: &mut ck_sim::Reader<'_>,
    ) -> Result<Vec<crate::building_records::LevelRecord>, ck_sim::CanonicalError> {
        crate::building_records::decode_level_records(input)
    }
    /// Of `building_records`.
    ///
    /// # Errors
    /// Returns an error for records that cannot be saved.
    pub fn encode_level_records(
        records: &[crate::building_records::LevelRecord],
        out: &mut Vec<u8>,
    ) -> Result<(), ck_sim::CanonicalError> {
        crate::building_records::encode_level_records(records, out)
    }
}

/// Of `daily_rounding`.
pub mod daily_rounding {
    pub use crate::daily_rounding::post_daily_fraction;
}

/// Of `food_credit`.
pub mod food_credit {
    pub use crate::food_credit::building_recipe_rates;
    pub use crate::food_credit::output_lots;
    pub use crate::food_credit::take_lots;
}

/// Of `fuel`.
pub mod fuel {
    pub use crate::fuel::surplus::days_to_cover;
    pub use crate::fuel::surplus::surplus_shares;
    /// What each home needs, in thousandths of a load of fuel, from this day to the end of each round: this day, this month, each
    /// later month, and the last of the next `days`.
    ///
    /// # Errors
    /// Returns an error if an amount overflows.
    pub fn rounds_of(
        lot_day: &crate::state_records::fuel::SurplusDay<'_>,
        rules: &crate::rules_data::Rules,
        pops: &[crate::household_state::PopState],
        days: u64,
    ) -> Result<Vec<Vec<u128>>, crate::core_errors::DataError> {
        crate::fuel::surplus::rounds_of(lot_day, rules, pops, days)
    }
    /// How many of the `units` each home takes in one round, to the end of which it needs `needs`, and at most its `allowance` where there is
    /// one. The units go into the homes' stocks.
    ///
    /// # Errors
    /// Returns an error when the homes do not match the needs, the good gives no heat, or an amount overflows.
    pub fn share_round(
        rules: &crate::rules_data::Rules,
        homes: &mut crate::state_records::fuel::Homes<'_>,
        needs: &[u128],
        (good, units): (usize, u64),
        allowance: Option<&[u64]>,
    ) -> Result<Vec<u64>, crate::core_errors::DataError> {
        crate::fuel::surplus::share_round(rules, homes, needs, (good, units), allowance)
    }
}

/// Of `herd_capacity`.
pub mod herd_capacity {
    pub use crate::herd_capacity::herd_standard_level;
    pub use crate::herd_capacity::herding_soft_maximums_exact;
}

/// Of `housing_fill`.
pub mod housing_fill {
    pub use crate::housing_fill::give;
}

/// Of `land_limits`.
pub mod land_limits {
    pub use crate::land_limits::choose_terrain;
}

/// Of `ledger_ops`.
pub mod ledger_ops {
    pub use crate::ledger_ops::DrawSource;
    pub use crate::ledger_ops::PresentCrews;
    pub use crate::ledger_ops::debit_building;
    pub use crate::ledger_ops::fraction_value;
    pub use crate::ledger_ops::reckon;
    pub use crate::ledger_ops::split_fraction;
}

/// Of `manure`.
pub mod manure {
    pub use crate::manure::good;
}

/// Of `method_rules`.
pub mod method_rules {
    pub use crate::method_rules::judging;
}

/// Of `overflow_routes`.
pub mod overflow_routes {
    pub use crate::overflow_routes::alms_order;
    pub use crate::overflow_routes::route_pop_surplus;
    pub use crate::overflow_routes::route_pop_surplus_aged;
    pub use crate::overflow_routes::route_pop_surplus_excluding;
    pub use crate::overflow_routes::storehouse_accounts;
}

/// Of `overflow_settlement`.
pub mod overflow_settlement {
    pub use crate::internal::testing::settle_overflow_tracked;
    pub use crate::overflow_settlement::settle_overflow;
    pub use crate::overflow_settlement::settle_overflow_credited;
    pub use crate::overflow_settlement::settle_own_output;
}

/// Of `ownership_shares`.
pub mod ownership_shares {
    pub use crate::ownership_shares::resolve_owner_shares_for;
}

/// Of `rules_data`.
pub mod rules_data {
    pub use crate::rules_data::cheapest_class_member;
    pub use crate::rules_data::missing_data;
}

/// Of `staffed_production`.
pub mod staffed_production {
    pub use crate::staffed_production::pool_staffing;
}

/// Of `state_records`.
pub mod state_records {
    pub use crate::state_records::HoldSplit;
    pub use crate::state_records::body::ClothingState;
    pub use crate::state_records::condition::RepairAmount;
    pub use crate::state_records::condition::RepairIntent;
    pub use crate::state_records::condition::RepairPlan;
    pub use crate::state_records::fuel::Homes;
    pub use crate::state_records::fuel::LookFuel;
    pub use crate::state_records::fuel::MorningSpare;
    pub use crate::state_records::fuel::Origin;
    pub use crate::state_records::fuel::Spare;
    pub use crate::state_records::fuel::SpareFuel;
    pub use crate::state_records::fuel::SurplusDay;
    pub use crate::state_records::fuel::Taken;
    pub use crate::state_records::herds::Holder;
    pub use crate::state_records::herds::OpenFeed;
    pub use crate::state_records::herds::unit_ticks;
    pub use crate::state_records::moves::CreditLot;
    pub use crate::state_records::moves::PendingOverflow;
    pub use crate::state_records::split_hold;
    pub use crate::state_records::supply::Input;
    pub use crate::state_records::supply::Purpose;
    pub use crate::state_records::supply::Requirement;
    pub use crate::state_records::supply_groups::Group;
    pub use crate::state_records::work::BoatWay;
    pub use crate::state_records::work::BoatWear;
    /// The most whole units of a good that a home may have open. No load is larger, and what people bring to a new home comes nowhere near it.
    pub const MOST_UNITS: u64 = crate::state_records::herds::MOST_UNITS;
    /// Apply one day's loss to a holding of which `open` units stand stacked outside and spoil at `open_rate` (CK-686).
    #[must_use]
    pub fn daily_loss_with_stack(
        stock: u64,
        (open, open_rate): (u64, u32),
        remainder: u128,
        rate: u32,
    ) -> Option<(u64, u128)> {
        crate::state_records::spoilage::daily_loss_with_stack(
            stock,
            (open, open_rate),
            remainder,
            rate,
        )
    }
    /// What is under one unit is counted in billionths.
    pub const UNIT: u64 = crate::state_records::work::UNIT;
}

/// Of `stock_receipts`.
pub mod stock_receipts {
    pub use crate::stock_receipts::pop_store_accepts;
    pub use crate::stock_receipts::receive_pop;
}

/// Of `storage_capacity`.
pub mod storage_capacity {
    pub use crate::storage_capacity::empty_storehouse_accounts;
    pub use crate::storage_capacity::open_stack;
    pub use crate::storage_capacity::room_by_cap_and_volume;
}

/// Of `upkeep`.
pub mod upkeep {
    pub use crate::upkeep::allocate;
    pub use crate::upkeep::allocate_building;
    pub use crate::upkeep::daily_tools::DailyNeed;
    pub use crate::upkeep::daily_tools::Need;
    pub use crate::upkeep::daily_tools::allocate_building_daily;
    pub use crate::upkeep::level_needs::Allocation;
    /// Of `upkeep::level_needs`.
    ///
    /// # Errors
    /// Returns an error for a class that upkeep does not use, or an amount below zero.
    pub fn need_order(needs: &[Need]) -> Result<Vec<usize>, crate::core_errors::DataError> {
        crate::upkeep::level_needs::need_order(needs)
    }
}

/// Of `water`.
pub mod water {
    pub use crate::water::spreads;
    /// Of `water`.
    pub const Q: i128 = crate::water::Q;
}

/// Of `body`.
pub mod body {
    pub use crate::internal::consumption::body::production_factors;
}

/// Of `workshop_earnings`.
pub mod workshop_earnings {
    /// Whether a building of this kind can make the good by any of its methods.
    #[must_use]
    pub fn makes(rules: &crate::rules_data::Rules, kind: &str, good: usize) -> bool {
        crate::workshop_earnings::makes(rules, kind, good)
    }
}

/// The food in a lot, in kcal.
#[must_use]
pub fn lot_kcal(lot: &crate::food_credit::CreditLot) -> Option<u64> {
    lot.kcal()
}

/// Leaves the workers' part of a good at what the building has free.
pub fn clip(part: &mut crate::WorkersPart, good: u32, free: u64) {
    part.clip(good, free);
}

/// Opened feed as a save may have it, with amounts that no step leaves.
#[must_use]
pub fn saved_feed(good: u32, ticks: u64, age: u128) -> crate::state_records::herds::OpenFeed {
    let mut feed = crate::state_records::herds::OpenFeed::default();
    feed.ticks.insert(good, ticks);
    feed.ages.set(good, age);
    feed
}
