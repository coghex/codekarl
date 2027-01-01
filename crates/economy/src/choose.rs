//! Trade, part D: choosing a trade (CK-433; trade spec section 8 with rules 11b.4, 11c.3 and 11d.2, and r5 3.5).
//!
//! Each trader keeps the hour it last looked and looks again when it is due: 720 hours after its last look, 12 hours after an expedition
//! of its has unloaded, the hour a vehicle it was building is done, or when it never has (r134). A look **evaluates exactly** every place
//! the network reaches from home but its neighbours (11d.2 rule 3): for each, the plans of rule 12, each worked as the trip would be,
//! with its clipped itineraries out and back at the pace its load gives, the supplies it needs by a fixed point (rule 4), the noon wait,
//! the forecast from the destination's funded demand and day prices, and what the trip gains. The cheapest plan of a destination is
//! kept (T22), the destination with the greatest gain wins, and the trip is made a job if it gains (T4) or a vehicle is built for it if
//! what the vehicle is made of can be had at home (CK-731) and the year's gain pays for it (T13).
//!
//! The network is the application's: this module asks it for itineraries through [`Ways`] and never sees the map.

use num_bigint::BigInt;

#[cfg(test)]
#[path = "choose/ck554_tests.rs"]
mod ck554_tests;
mod forecast;

use std::collections::{BTreeMap, BTreeSet};

use crate::expedition::{
    ExpeditionVehicle, Hours, Leg, LegFit, Mode, Phase, Plan, assign_leg, pace_of, room_for_more,
    species_of, ticks_of, whole,
};
use crate::swap;
use crate::trade::{self, Look, Trip};
use crate::{DataError, EconomyState, PlaceState, Rules, missing_data};

#[cfg(test)]
mod tests;

mod evaluation;
mod journeys;
mod look_cache;
mod look_search;
mod makeable;
mod market_choice;
mod return_loads;
mod trade_looks;

#[cfg(test)]
use evaluation::Timing;
use evaluation::{Evaluation, FoodParty};
#[cfg(test)]
use evaluation::{FoodCount, JourneyCache, perishable_count};

pub use journeys::ConcurrentJourney;
use journeys::Crew;
use journeys::Held;
pub use journeys::Journey;
use journeys::JourneyQuery;
pub use journeys::Modes;
pub use journeys::Paces;
pub use journeys::Party;
use journeys::Shape;
pub use journeys::Way;
pub use journeys::Ways;
pub use journeys::fastest_paces;

use look_cache::CachedPlace;
use look_cache::LookCache;
use look_cache::expected_market_days;

#[cfg(test)]
pub(crate) use look_search::Available;
use look_search::Decision;
use look_search::LookInputs;
pub(crate) use look_search::LookTaste;
use look_search::Looker;
use look_search::Want;
use look_search::Worked;
#[cfg(test)]
use look_search::cargo_goods;
pub(crate) use look_search::look_taste;
use look_search::price;
#[cfg(test)]
pub(crate) use look_search::trips_in_a_year;
pub(crate) use look_search::vehicle_price;
use look_search::worth;

use makeable::Makeable;
use makeable::PlaceStockPreview;
use makeable::PlaceSupply;
pub(crate) use makeable::VehicleParts;
use makeable::heads_for_others_with_supply;

use market_choice::choose_markets;

pub(crate) use return_loads::carrier_bound;
use return_loads::divide_worth;
pub(crate) use return_loads::fit_shares;
use return_loads::pack_return;
pub(crate) use return_loads::share_weight;

#[cfg(test)]
use trade_looks::DestinationEvents;
#[cfg(test)]
use trade_looks::DestinationOutcome;
pub use trade_looks::FirstLooks;
pub use trade_looks::LookEvent;
pub use trade_looks::LookObserver;
pub use trade_looks::LookReport;
pub use trade_looks::LookTrace;
use trade_looks::gather_destinations;
pub(crate) use trade_looks::run_first_looks;
#[cfg(test)]
use trade_looks::run_first_looks_with_cache;
pub(crate) use trade_looks::run_looks;
#[cfg(test)]
use trade_looks::run_looks_with_cache;
use trade_looks::work_destination;
