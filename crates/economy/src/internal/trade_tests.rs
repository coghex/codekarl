//! What the tests of `ck-economy-trade` read of the private parts of this crate, beside what the crate itself needs.

#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::food_draw::butcher_emergency;
pub use crate::local_employment::fill_monthly_hiring;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::local_employment::leave_allowance;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::market_orders::daily_market_orders;
pub use crate::market_orders::live_pop_target_units;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::method_rules::ordinary_places_per_level;
pub use crate::named_population::select_provisional_release;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::population_moves::ensure_pop;
pub use crate::storage_capacity::empty_storehouse_accounts;

pub use crate::ownership_shares::owner_shares_readonly;
pub use crate::stock_ledger::total_stored_goods;
pub use crate::stock_receipts::pop_store_limits;

/// The food of people on a trip.
pub mod food_expedition {
    pub use crate::food_expedition::meals::{feed, feed_one};
}

/// What a home keeps to eat.
pub mod food_plan {
    pub use crate::food_plan::short::{FOOD_DAYS_KEPT, short_of_food_at_with_deductions};
}

/// Fuel for homes.
/// The grass of the day.
pub mod grazing {

    /// Give out the day's grass at a place, from the animals as the morning finds them. The teams of vehicles at home and the animals held to
    /// pull one graze the ground of their owner's buildings first, up to the owner's part of it. Then a herd grazes what is left of the
    /// ground that its building claims, and other animals held for a job graze what the herds leave, again up to the owner's part.
    ///
    /// # Errors
    /// Returns an error for levels, species or owners that do not fit the rules.
    #[inline]
    pub fn allot(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        date: ck_sim::Date,
        access: &crate::grazing::GrazingAccess,
    ) -> Result<crate::grazing::Grass, crate::DataError> {
        crate::grazing::allot(rules, place, date, access)
    }

    /// Feed every group at a place once from its grass, and let the weakest starve. The animals that the morning's butchers took
    /// have gone by now, and their part of the grass feeds the rest of their group.
    ///
    /// # Errors
    /// Returns an error for grass of another place or impossible herds.
    #[inline]
    pub fn feed(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        grass: &crate::grazing::Grass,
        date: ck_sim::Date,
    ) -> Result<crate::grazing::Hunger, crate::DataError> {
        crate::grazing::feed(rules, place, grass, date)
    }
}

/// The prices and the money of the market.
pub mod market {
    pub use crate::market::group_market::pop_fuel_target_heat;
}

/// The noon exchange.
pub mod swap {
    pub use crate::swap::visit::max_fitting;
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::swap::visit::{stage_departure, take_spoken};
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::swap::{
        place_totals, place_totals_with_taste, run_daily_swaps, run_noon_exchange, trader_view,
    };
}

/// The data of trade.
pub mod trade_data {
    pub use crate::trade_data::{Need, let_go, number_held, take_apart};

    /// The data of trips, and the arithmetic that needs no place.
    pub mod expedition {
        pub use crate::trade_data::expedition::{
            Assigned, OpeningRules, Speed, Term, advance, assign_after_losses, assign_market_load,
            decode_ratio, encode_ratio, ratio,
        };
    }
}

/// Spoilage.
pub mod spoilage {
    pub use crate::spoilage::losses::spoil_expedition;
}

/// The workers present in the morning.
pub mod daily_production {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::daily_production::holds_debits_and_attendance::sample_attendance;
}

/// The arithmetic of meals.
pub mod food_energy {
    /// What a home does when it has nothing else to eat.
    pub mod last_resort {
        pub use crate::food_energy::last_resort::emergency_half;
    }
}

/// The condition of animals.
pub mod herd_condition {
    /// A day as one number that grows with time.
    #[inline]
    #[must_use]
    pub fn day_number(date: ck_sim::Date) -> u32 {
        crate::herd_condition::day_number(date)
    }
}

/// The ageing of homes.
pub mod place_ageing {
    /// The jobs of a pop's women and men with those who hold them, or `None` for an inconsistent place.
    #[inline]
    #[must_use]
    pub fn rosters(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        pop: usize,
    ) -> Option<[Vec<crate::population::EmploymentJob>; 2]> {
        crate::place_ageing::rosters(rules, place, pop)
    }
}

/// The way back to work.
pub mod worker_settlement {
    pub use crate::worker_settlement::InternalMove;
}
