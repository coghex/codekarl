//! Stored feed for the animals that grazing leaves hungry (CK-887).
//!
//! After the day's grass each group may eat straw and husks, then hay, and last the oats that no home needs for its people. Only stock that
//! is free for any use is offered, and only as it lies in the stores when the animals are fed. What is opened and not eaten stays as feed
//! where it lies.

use crate::state_records::herds::Mass;
use crate::state_records::herds::fail;
use crate::state_records::herds::unit_ticks;

mod grain;
mod offer;
pub(crate) mod stores;

pub(crate) use ck_economy::internal::consumption::stored_feed::left_of;
pub(crate) use ck_economy_herds_upkeep::internal::consumption::stored_feed::ration;
pub use ck_economy_herds_upkeep::stored_feed::*;

pub(crate) use stores::{Reserved, live_free, take_free};
pub use stores::{Used, any, reserve};

#[cfg(test)]
mod tests;
