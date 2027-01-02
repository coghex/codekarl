//! Market M1: the noon market core for every participant (CK-473).
//!
//! Each noon, places connected through direct `< 4000` m neighbours form an independent market
//! group. Staging takes arriving caravans from their home places; each group runs its rounds side
//! by side with Rayon; hand-off loads unsold cargo, gives away what does not fit, starts caravans
//! home, and reinserts each once into its home list.

use std::collections::{BTreeMap, VecDeque};

use rayon::prelude::*;

use crate::budget::{Destination, Route, Want};
use crate::contracts::PlaceEstateLocks;
use crate::swap::{
    BuildingParts, Exchange, HerdWants, MarketStockFlow, RoutedReceipt, Visit, capacity_bound,
    max_fitting,
};
use crate::{
    DataError, EconomyState, NearbyPlace, PlaceState, Rules, TasteSnapshot, building_good_cap,
    fuel, largest_remainder, live_species, missing_data, mul_div_floor, pop_store_limits,
    receipt_capacity_ml, volume_used,
};

#[cfg(test)]
mod tests;

mod digging;
mod fair_payment;
mod group_dispatch_and_finishing;
pub(crate) mod group_market;
pub(crate) mod opening_and_dispatch;
mod own_supply;
#[cfg(any(test, feature = "test-fixtures"))]
pub use own_supply::TestLimits as OwnSupplyLimits;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use own_supply::supply_own_buildings;
pub(crate) mod own_workshops;
pub(crate) mod prices_and_days;
mod repair_orders;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) mod testing;

use digging::DigDay;
use digging::PlaceDigging;
use group_dispatch_and_finishing::GroupInput;
use group_dispatch_and_finishing::GroupOutcome;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use group_dispatch_and_finishing::can_stay;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use group_dispatch_and_finishing::finish_place_visitors;
use group_dispatch_and_finishing::finish_place_visitors_with_mode;
#[cfg(test)]
pub(crate) use group_dispatch_and_finishing::give_unsold;
use group_dispatch_and_finishing::run_group_market;

use group_market::GroupMarket;
pub(crate) use group_market::pop_fuel_target_heat;
#[cfg(test)]
pub(crate) use opening_and_dispatch::DUG;
pub(crate) use opening_and_dispatch::NoonDay;

pub(crate) use opening_and_dispatch::run_noon_market;
#[cfg(test)]
pub(crate) use opening_and_dispatch::run_noon_market_traced;
#[cfg(test)]
pub(crate) use opening_and_dispatch::run_opening_market;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use opening_and_dispatch::stage_visits;

use prices_and_days::Bid;
pub(crate) use prices_and_days::MarketFill;
use prices_and_days::Participant;
pub(crate) use prices_and_days::ParticipantKind;
pub(crate) use prices_and_days::PlaceDay;
pub(crate) use prices_and_days::PlacePool;
use prices_and_days::Sale;
pub(crate) use prices_and_days::asking_price;
pub(crate) use prices_and_days::willing_price;
pub(crate) use repair_orders::extra_demand_with_supply_and_plans;

/// Runs [`run_group_market`] on one isolated place with empty visits, default estate locks, and optional noon-day tables.
///
/// # Errors
/// Returns an error if the market step fails.
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) fn run_lone_group_market(
    rules: &Rules,
    place: PlaceState,
    opening: bool,
    noon_date: Option<crate::Date>,
) -> Result<PlaceState, DataError> {
    let (lands, qualities) = (BTreeMap::new(), BTreeMap::new());
    let day = noon_date.map(|date| {
        NoonDay::new(
            rules,
            std::slice::from_ref(&place),
            date,
            &lands,
            &qualities,
        )
    });
    let opening_prices = vec![place.prices_milli.clone()];
    let input = GroupInput {
        place_indices: vec![0],
        opening_prices,
        locks: vec![PlaceEstateLocks::default()],
        presence: Vec::new(),
        places: vec![place],
        visits: vec![Vec::new()],
        local_adj: vec![vec![false]],
        beside: vec![Vec::new()],
    };
    let mut outcome = run_group_market(rules, &BTreeMap::new(), input, day.as_ref(), opening)?;
    Ok(outcome.places.remove(0))
}
