//! The data of expeditions and the reckoning that needs no place (CK-432, CK-912).
//!
//! The rules' numbers, a leg's timing at a pace, the plan and the expedition, what each leg carries and who moves it, the pace of the
//! slowest member, how far an hour takes it, and the saved form of all of them.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use num_bigint::{BigInt, BigUint, Sign};
use serde::Deserialize;

use std::collections::BTreeMap;

use crate::{DataError, Rules, missing_data};

pub(crate) mod cargo_and_pace;
mod leg_fit;
pub(crate) mod legs_and_timing;
mod rules_and_ratios;
mod state_and_encoding;
mod travel;

pub use cargo_and_pace::Assigned;
pub use cargo_and_pace::Expedition;
pub use cargo_and_pace::ExpeditionVehicle;
pub use cargo_and_pace::Group;
#[cfg(test)]
pub(crate) use cargo_and_pace::Item;
pub use cargo_and_pace::Limiter;
pub(crate) use cargo_and_pace::MOST_UNITS;
pub use cargo_and_pace::Phase;
pub use cargo_and_pace::Plan;
#[cfg(test)]
pub(crate) use cargo_and_pace::Room;
pub(crate) use cargo_and_pace::advance;
pub(crate) use cargo_and_pace::assign_after_losses;
pub(crate) use cargo_and_pace::assign_leg;
pub(crate) use cargo_and_pace::assign_market_load;
#[cfg(test)]
pub(crate) use cargo_and_pace::first_fit;
pub(crate) use cargo_and_pace::pace_of;
pub(crate) use cargo_and_pace::room_for_more;
pub use cargo_and_pace::species_of;
pub(crate) use cargo_and_pace::unit_load;
pub(crate) use cargo_and_pace::vehicle_pace;
pub use state_and_encoding::PanelMetrics;

pub(crate) use leg_fit::LegFit;
pub(crate) use travel::gate_open;
pub use travel::step;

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
pub use rules_and_ratios::OpeningRules;
pub(crate) use rules_and_ratios::decode_ratio;
pub(crate) use rules_and_ratios::encode_ratio;
pub use rules_and_ratios::ratio;
pub use rules_and_ratios::whole;
