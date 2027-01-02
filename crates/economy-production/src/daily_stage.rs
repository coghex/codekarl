//! What a day sets aside and counts.

pub(crate) mod production_ledger;
mod reservations;

pub use reservations::{InputReservation, consume_reserved_inputs, reserve_inputs};

use crate::{BuildingState, DataError, Rules, daily_production};
