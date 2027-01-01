//! Trade, part C: expeditions (CK-432; trade spec section 7 with rules 11b.3, 11c.2 and 11d.1).
//!
//! An **expedition** is a trade job's stockpile set moving: its vehicles (or none, on foot), its people by pop, its cargo and its
//! supplies, along the two itineraries of a **plan** that part D will produce and the tests give directly. This module holds the data
//! (the rules' numbers, a leg's timing at a pace, the plan and the expedition), the arithmetic that needs no place (what each leg
//! carries and who moves it, the pace of the slowest member, how far an hour takes it) and the saved form of all of them. The trade
//! job that makes an expedition, the swap at its destination and the unloading at home are in `trade.rs` and `swap.rs`.
//!
//! Time is exact: a leg takes the sum of its terms' work over the speed the pace gives, plus its fixed delays, and an expedition's
//! position is the leg it is on and the fraction of that leg done, so the fractions of an hour a leg leaves over are carried to the
//! next (11b.3 rule 8).

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use num_bigint::{BigInt, BigUint, Sign};
use serde::Deserialize;

use std::collections::BTreeMap;

use crate::trade::{self, Job, JobKind, TradeCounters};
use crate::{DataError, PlaceState, Rules, missing_data};

#[cfg(test)]
mod tests;

mod cargo_and_pace;
mod dispatch_and_returns;
mod hourly_travel_and_noon;
mod leg_fit;
mod legs_and_timing;
mod rules_and_ratios;
mod state_and_encoding;
mod validation_and_opening;

pub use cargo_and_pace::Assigned;
pub use cargo_and_pace::Expedition;
pub use cargo_and_pace::ExpeditionVehicle;
pub use cargo_and_pace::Group;
#[cfg(test)]
use cargo_and_pace::Item;
pub use cargo_and_pace::Limiter;
pub use cargo_and_pace::Phase;
pub use cargo_and_pace::Plan;
#[cfg(test)]
use cargo_and_pace::Room;
pub(crate) use cargo_and_pace::advance;
pub(crate) use cargo_and_pace::assign_after_losses;
pub(crate) use cargo_and_pace::assign_leg;
pub(crate) use cargo_and_pace::assign_market_load;
#[cfg(test)]
use cargo_and_pace::first_fit;
pub(crate) use cargo_and_pace::pace_of;
pub(crate) use cargo_and_pace::room_for_more;
pub(crate) use cargo_and_pace::species_of;
pub(crate) use cargo_and_pace::unit_load;
use cargo_and_pace::vehicle_pace;
pub use state_and_encoding::PanelMetrics;

pub(crate) use dispatch_and_returns::MOST_UNITS;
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
pub(crate) use leg_fit::LegFit;

use hourly_travel_and_noon::NOON;
pub(crate) use hourly_travel_and_noon::SUPPER;
#[cfg(test)]
pub(crate) use hourly_travel_and_noon::advance_opening;
pub(crate) use hourly_travel_and_noon::feed;
pub(crate) use hourly_travel_and_noon::feed_one;
use hourly_travel_and_noon::gate_open;
use hourly_travel_and_noon::last_noon_before;
pub(crate) use hourly_travel_and_noon::last_supper_before;
pub(crate) use hourly_travel_and_noon::receive_goods;
pub(crate) use hourly_travel_and_noon::record_loss;
pub(crate) use hourly_travel_and_noon::record_place_loss;
pub(crate) use hourly_travel_and_noon::step;
pub(crate) use hourly_travel_and_noon::supper_count;
use hourly_travel_and_noon::unload;

pub use legs_and_timing::Delays;
pub(crate) use legs_and_timing::HoursTotal;
pub use legs_and_timing::Leg;
pub use legs_and_timing::MOST_LEG_PATH;
pub(crate) use legs_and_timing::MOST_LEGS;
pub use legs_and_timing::Mode;
pub use legs_and_timing::Speed;
pub use legs_and_timing::Term;

pub use rules_and_ratios::DrivenAnimal;
pub use rules_and_ratios::ExpeditionRules;
pub use rules_and_ratios::Hours;
pub(crate) use rules_and_ratios::OpeningRules;
pub(crate) use rules_and_ratios::decode_ratio;
pub(crate) use rules_and_ratios::encode_ratio;
pub(crate) use rules_and_ratios::ratio;
pub(crate) use rules_and_ratios::whole;

use validation_and_opening::slaughter_yield;
pub(crate) use validation_and_opening::validate_expeditions;
pub(crate) use validation_and_opening::{can_be_left, validate_other_job};
