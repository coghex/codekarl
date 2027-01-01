//! Trade, part C: expeditions (CK-432; trade spec section 7 with rules 11b.3, 11c.2 and 11d.1).
//!
//! An **expedition** is a trade job's stockpile set moving: its vehicles (or none, on foot), its people by pop, its cargo and its
//! supplies, along the two itineraries of a **plan** that part D will produce and the tests give directly. The data, the
//! arithmetic that needs no place and the saved form of both are in [`crate::trade_data::expedition`]. This module starts a trip, moves
//! it by the hour and brings it home. The trade job that makes an expedition, the swap at its destination and the unloading at home are in `trade.rs` and `swap.rs`.
//!
//! Time is exact: a leg takes the sum of its terms' work over the speed the pace gives, plus its fixed delays, and an expedition's
//! position is the leg it is on and the fraction of that leg done, so the fractions of an hour a leg leaves over are carried to the
//! next (11b.3 rule 8).

use std::collections::BTreeMap;

use crate::trade::{self, Job, JobKind, TradeCounters};
use crate::{DataError, PlaceState, Rules, missing_data};

#[cfg(test)]
mod tests;

mod dispatch_and_returns;
pub(crate) mod hourly_travel_and_noon;
mod validation_and_opening;

pub use crate::food_expedition::SUPPER;
#[cfg(test)]
pub(crate) use crate::food_expedition::feed;
pub use crate::food_expedition::feed_one;
pub(crate) use crate::food_expedition::last_supper_before;
pub(crate) use crate::food_expedition::supper_count;
pub(crate) use crate::trade_data::expedition::Delays;
pub(crate) use crate::trade_data::expedition::Expedition;
pub(crate) use crate::trade_data::expedition::ExpeditionVehicle;
pub(crate) use crate::trade_data::expedition::Group;
pub use crate::trade_data::expedition::Hours;
pub(crate) use crate::trade_data::expedition::HoursTotal;
pub(crate) use crate::trade_data::expedition::Leg;
pub(crate) use crate::trade_data::expedition::LegFit;
pub(crate) use crate::trade_data::expedition::Limiter;
pub(crate) use crate::trade_data::expedition::MOST_LEG_PATH;
pub(crate) use crate::trade_data::expedition::MOST_LEGS;
pub(crate) use crate::trade_data::expedition::MOST_UNITS;
pub(crate) use crate::trade_data::expedition::Mode;
pub use crate::trade_data::expedition::OpeningRules;
pub use crate::trade_data::expedition::Phase;
pub(crate) use crate::trade_data::expedition::Plan;
pub(crate) use crate::trade_data::expedition::assign_leg;
pub(crate) use crate::trade_data::expedition::gate_open;
pub(crate) use crate::trade_data::expedition::pace_of;
pub use crate::trade_data::expedition::ratio;
pub(crate) use crate::trade_data::expedition::room_for_more;
pub use crate::trade_data::expedition::species_of;
pub use crate::trade_data::expedition::step;
pub use crate::trade_data::expedition::whole;
#[cfg(test)]
pub(crate) use crate::trade_data::expedition::{
    Assigned, Item, Room, Speed, Term, advance, assign_after_losses, assign_market_load,
    decode_ratio, encode_ratio, first_fit,
};

pub use dispatch_and_returns::complete_return;
pub(crate) use dispatch_and_returns::count_noon_all;
pub(crate) use dispatch_and_returns::count_noon_for;
#[cfg(any(test, feature = "test-fixtures"))]
use dispatch_and_returns::count_people;
pub(crate) use dispatch_and_returns::move_expeditions;
#[cfg(test)]
pub(crate) use dispatch_and_returns::plan_days;
pub use dispatch_and_returns::plan_ticks;
pub(crate) use dispatch_and_returns::start_trade;
pub(crate) use dispatch_and_returns::ticks_of;
use hourly_travel_and_noon::NOON;
#[cfg(test)]
pub(crate) use hourly_travel_and_noon::advance_opening;
use hourly_travel_and_noon::last_noon_before;
use hourly_travel_and_noon::unload;

use validation_and_opening::slaughter_yield;
pub(crate) use validation_and_opening::validate_expeditions;
pub(crate) use validation_and_opening::{can_be_left, validate_other_job};
