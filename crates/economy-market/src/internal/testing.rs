//! What only the tests of the crates above this one need of its private parts. It is in no production build.

pub use crate::budget::orders_with_views;
pub use crate::budget::{Destination, Want};
pub use crate::market::OwnSupplyLimits;
pub use crate::market::opening_and_dispatch::run_noon_market_traced;
pub use crate::market::prices_and_days::{ParticipantKind, PlacePool};
pub use crate::market::testing::{
    Deal, Given, NoonFlow, NoonGroup, NoonOutcome, NoonPlace, NoonPlan, NoonValuation, NoonVisit,
    Paid, Wish, noon_visits,
};
pub use crate::market_orders::daily_market_orders;
pub use crate::market_prices::update_daily_prices;
pub use crate::swap::run_daily_swaps;
pub use crate::swap::run_noon_exchange;
pub use crate::swap::run_noon_exchange_with_locks;

use std::collections::BTreeMap;

use ck_sim::Date;

use crate::{
    DailyMarketOrders, DataError, PlaceState, PopMarketOrders, Rules, TasteSnapshot,
    contracts::PlaceEstateLocks,
};

/// Applies one day of price drift to a place, and saves the orders it was worked out from.
///
/// # Errors
/// Returns an error for prices or orders that do not fit the place or the goods.
pub fn apply_daily_price_step(
    rules: &Rules,
    place: &mut PlaceState,
    sparse: bool,
    orders: DailyMarketOrders,
    pop_orders: Vec<PopMarketOrders>,
) -> Result<(), DataError> {
    crate::market_prices::apply_daily_price_step(rules, place, sparse, orders, pop_orders)
}

/// The day's orders of a place, and those of each of its pops.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn daily_market_orders_with_pop_orders(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    taste: Option<&TasteSnapshot<'_>>,
    locks: Option<&PlaceEstateLocks>,
) -> Result<(DailyMarketOrders, Vec<PopMarketOrders>), DataError> {
    crate::market_orders::daily_market_orders_with_pop_orders(rules, place, supply, taste, locks)
}

/// Lets each household supply its own buildings before the market, with nothing held by a contract.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn supply_own_buildings(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
) -> Result<(), DataError> {
    let locks = PlaceEstateLocks::default();
    crate::market::supply_own_buildings(rules, place, prices, &locks, None, None).map(|_| ())
}

/// Computes budgeted household orders with food for one place at `prices`.
///
/// # Errors
/// Returns an error if the place state does not fit the rules.
pub fn budget_orders(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
) -> Result<Vec<Vec<Want>>, DataError> {
    crate::budget::test_orders(rules, place, prices)
}

/// Runs `market::supply_own_buildings` and returns `(spare_by_building_pop_good, kept_cover)`.
///
/// # Errors
/// Returns an error if own-supply settlement fails.
#[expect(
    clippy::type_complexity,
    reason = "Returns BuildingParts spare tensor and cover map directly."
)]
pub fn supply_own_buildings_parts(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    locks: &PlaceEstateLocks,
    taste: Option<&TasteSnapshot<'_>>,
    lots: Option<crate::food_lots::FoodLots>,
) -> Result<(Vec<Vec<Vec<u128>>>, BTreeMap<(usize, usize), u128>), DataError> {
    let parts = crate::market::supply_own_buildings(rules, place, prices, locks, taste, lots)?;
    Ok((parts.spare, parts.cover))
}

/// Returns the agreed `price_milli` field of a [`crate::market::MarketFill`].
#[must_use]
pub const fn fill_price_milli(fill: &crate::market::MarketFill) -> u128 {
    fill.price_milli
}

/// Runs `market::run_group_market` on one isolated place with empty visits and default estate locks.
///
/// # Errors
/// Returns an error if the market step fails.
pub fn run_lone_group_market(
    rules: &Rules,
    place: PlaceState,
    opening: bool,
    noon_date: Option<Date>,
) -> Result<PlaceState, DataError> {
    crate::market::run_lone_group_market(rules, place, opening, noon_date)
}

/// Takes what a home gives in a sale or an exchange out of its store and its accounts, and returns its age.
///
/// # Errors
/// Returns an error for a home that holds too little.
pub fn pay_out_of_home(
    rules: &Rules,
    locks: &PlaceEstateLocks,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
) -> Result<crate::spoilage::Ages, DataError> {
    let exchange = crate::swap::Exchange {
        rules,
        estate_locks: Some(locks),
        accounts: true,
        kept: crate::food_plan::Kept::default(),
    };
    exchange.pay_source(place, 0, pop, good, units)
}

/// What a place's pops hold and order as its market opens.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn market_snapshot(
    rules: &Rules,
    place: &PlaceState,
    taste: Option<&TasteSnapshot<'_>>,
    locks: &PlaceEstateLocks,
) -> Result<crate::swap::PlaceMarketSnapshot, DataError> {
    crate::swap::PlaceMarketSnapshot::new(rules, place, taste, locks)
}

/// Each household's part of each good in each building, as the noon market counts it.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn spare_parts(rules: &Rules, place: &PlaceState) -> Result<Vec<Vec<Vec<u128>>>, DataError> {
    crate::swap::BuildingParts::new_with(rules, place, &place.prices_milli, 0)
        .map(|parts| parts.spare)
}

/// The goods that were paid in a deal of the noon market, with their units.
#[must_use]
pub fn fill_payment(fill: &crate::market::MarketFill) -> &[(usize, u64)] {
    &fill.payment
}

/// The price of a deal of the noon market, in thousandths.
#[must_use]
pub const fn fill_price(fill: &crate::market::MarketFill) -> u128 {
    fill.price_milli
}

/// The units of a good that the noon market's orders fund for one pop, for the work of one building, where no culture is known.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn funded_building_input(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    pop: usize,
    building: usize,
    good: usize,
) -> Result<u128, DataError> {
    let wanted = Destination::BuildingInput { building, good };
    let snapshot = crate::swap::PlaceMarketSnapshot::new(rules, place, None, locks)?;
    Ok(snapshot.funded_orders()[pop]
        .iter()
        .filter(|row| row.destination == wanted)
        .map(|row| row.funded)
        .sum())
}

/// The orders of a day's homes by what a culture knows.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn daily_market_orders_with_taste(
    rules: &Rules,
    place: &PlaceState,
    taste: Option<&TasteSnapshot<'_>>,
) -> Result<DailyMarketOrders, DataError> {
    crate::market_orders::daily_market_orders_with_taste(rules, place, taste)
}

/// What the homes of a place can pay for at the opening of a market day.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn funded_at_opening(
    rules: &Rules,
    place: &PlaceState,
    opening: &[u64],
) -> Result<Option<Vec<Vec<Want>>>, DataError> {
    crate::market::PlaceDay::new_with(rules, place, opening, Vec::new()).map(|day| day.book.funded)
}
