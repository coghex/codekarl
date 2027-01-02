//! What the crates above this one need of its private parts: the day's step, trade, the planner, and the start of the economy. It is no
//! interface for other callers, and `ck-economy-world` does not pass it on.
//!
//! A module here has the name of the module whose items it opens.

/// What homes pay with and what they want.
pub mod budget {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::budget::orders_with_views;
    pub use crate::budget::{Destination, FundedOrders, Supplies, Want, fuel_loads};
}

/// Which goods a place has prices for.
pub mod good_market {
    pub use crate::good_market::{admit_present, advance_markets, opening_markets};

    /// Puts the goods on the list that came to the place after the day's price step.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn enter_present(
        market: &mut ck_economy::good_market::Market,
        present: &[bool],
        base_milli: &[u64],
    ) -> Option<()> {
        crate::good_market::enter_present(market, present, base_milli)
    }

    /// Makes the day's list of the goods that a place has prices for.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn snapshot(
        market: &mut ck_economy::good_market::Market,
        present: &[bool],
        wanted: &[bool],
        base_milli: &[u64],
        expiry_days: u16,
    ) -> Option<()> {
        crate::good_market::snapshot(market, present, wanted, base_milli, expiry_days)
    }
}

/// The days on which buildings are looked at.
pub mod look_days {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::look_days::own_look_place_id;
    pub use crate::look_days::{look_on_day, weighed_today};
}

/// The noon market.
pub mod market {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::market::{
        group_market::pop_fuel_target_heat,
        opening_and_dispatch::run_noon_market_traced,
        prices_and_days::{MarketFill, ParticipantKind},
    };
    pub use crate::market::{
        opening_and_dispatch::{DUG, NoonDay, run_opening_market},
        prices_and_days::{PlacePool, asking_price, willing_price},
    };

    /// The homes' claims on what their own workshops made.
    pub mod own_workshops {
        pub use crate::market::own_workshops::Claims;
    }
}

/// The prices of the day.
pub mod market_prices {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::market_prices::update_daily_prices;
    pub use crate::market_prices::{
        update_daily_prices_at, update_daily_prices_selected, validate_saved_prices_for_step,
    };
}

/// The noon exchange.
pub mod swap {
    pub use crate::swap::{
        HouseholdMarket, PlaceMarketSnapshot, TraderView, run_noon_exchange_traced,
        trader_view_with_taste,
    };
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::swap::{
        place_totals, place_totals_with_taste, run_daily_swaps, run_noon_exchange,
        run_noon_exchange_with_locks, trader_view,
        visit::{stage_departure, take_spoken},
    };
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::trade_data::expedition::max_fitting;
}

#[cfg(any(test, feature = "test-fixtures"))]
pub mod testing;
