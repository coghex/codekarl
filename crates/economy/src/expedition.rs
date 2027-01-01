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
mod hourly_travel_and_noon;
mod validation_and_opening;

#[cfg(test)]
pub(crate) use crate::food_expedition::feed;
pub(crate) use crate::food_expedition::{SUPPER, feed_one, last_supper_before, supper_count};
#[cfg(test)]
pub(crate) use crate::trade_data::expedition::{
    Assigned, Item, Room, Speed, Term, advance, assign_after_losses, assign_market_load,
    decode_ratio, encode_ratio, first_fit,
};
pub(crate) use crate::trade_data::expedition::{
    Delays, Expedition, ExpeditionVehicle, Group, Hours, HoursTotal, Leg, LegFit, Limiter,
    MOST_LEG_PATH, MOST_LEGS, MOST_UNITS, Mode, OpeningRules, Phase, Plan, assign_leg, gate_open,
    pace_of, ratio, room_for_more, species_of, step, whole,
};

pub(crate) use dispatch_and_returns::complete_return;
pub(crate) use dispatch_and_returns::count_noon_all;
pub(crate) use dispatch_and_returns::count_noon_for;
#[cfg(test)]
use dispatch_and_returns::count_people;
pub(crate) use dispatch_and_returns::move_expeditions;
#[cfg(test)]
pub(crate) use dispatch_and_returns::plan_days;
pub(crate) use dispatch_and_returns::plan_ticks;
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
