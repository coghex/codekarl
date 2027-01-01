//! Trade, part B: vehicles and jobs (CK-431; trade spec section 6 with rules 11b.2, 11b.1 and 11c.1).
//!
//! A **vehicle** is a kind from the rules, the pop that owns it and whether it is free. A **job** is a temporary one-off building:
//! it has its own stockpile and its own animals, it wants goods the way a pop does, it hires hands when its goods are gathered, and
//! it ends in a vehicle for its trader (a build) or is given up when it was not started in time. This slice builds vehicles from a
//! given build order; deciding when to build is part D's, and the trips are part C's.
//!
//! The order of a game hour is the spec's (11c.1): at noon the economy's daily step first, with the jobs' take before the exchange
//! and the starts after it, before the day's eating; then, every hour, builds that are done complete, ready jobs start in their
//! numbers' order, expired jobs are given up and what a given-up job still holds goes back.

/// The hour of the day the economy's daily step runs.
pub(crate) const NOON: u8 = 12;

pub(crate) mod attendance;
pub(crate) mod lifecycle;
mod replacement;
pub(crate) mod stock;
mod validation;
mod wages;

pub(crate) use crate::trade_data::BuildParts;
pub(crate) use crate::trade_data::Hands;
pub(crate) use crate::trade_data::Job;
pub(crate) use crate::trade_data::JobKind;
pub use crate::trade_data::Look;
pub(crate) use crate::trade_data::MOST_DAYS_AWAY;
pub(crate) use crate::trade_data::TradeCounters;
pub(crate) use crate::trade_data::Trip;
pub(crate) use crate::trade_data::Vehicle;
pub use crate::trade_data::convert;
pub(crate) use crate::trade_data::free_hand_count;
pub(crate) use crate::trade_data::good_index;
pub(crate) use crate::trade_data::in_harness;
pub(crate) use crate::trade_data::is_here;
pub(crate) use crate::trade_data::lacks;
pub(crate) use crate::trade_data::last_hour;
pub(crate) use crate::trade_data::open_market_reports;
pub(crate) use crate::trade_data::place_head;
pub(crate) use crate::trade_data::pop_wage;
pub(crate) use crate::trade_data::reserve_hands;
pub(crate) use crate::trade_data::units_of;

#[cfg(test)]
pub(crate) use crate::trade_data::{Need, let_go, number_held, take_apart};
#[cfg(test)]
pub(crate) use attendance::{accumulate_sick_days, count_days_away, take_days_away};

pub(crate) use stock::fill_job_with_locks;
pub(crate) use stock::own_lots;
#[cfg(test)]
pub(crate) use stock::take;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use stock::take_waiting;
#[cfg(test)]
pub(crate) use stock::take_waiting_with_locks;
#[cfg(test)]
pub(crate) use stock::try_take;
pub(crate) use stock::{preview_take_ages, preview_take_for_vehicle, wants_food};

#[cfg(test)]
pub(crate) use wages::pay_from;
pub(crate) use wages::pay_from_with_locks;
pub(crate) use wages::record_hired_wage;
pub(crate) use wages::{WageOrder, wage_goods_in, wage_goods_with_locks};

#[cfg(test)]
pub(crate) use lifecycle::give_freed_boats;
pub use lifecycle::give_vehicle;
pub use lifecycle::run_trade_hour;
pub use lifecycle::run_trade_hour_with_looks;
pub use lifecycle::run_trade_hour_with_looks_and_quality;
pub use lifecycle::run_trade_hour_with_quality;
pub(crate) use lifecycle::start_new_job;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use lifecycle::start_ready;

pub use validation::validate_trade_state;
pub use validation::validate_trade_state_at;

#[cfg(test)]
mod tests;
