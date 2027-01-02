//! Building-local daily raw output and upkeep before the noon exchange.

use crate::BuildingState;
use crate::DataError;
use crate::Rules;
use crate::daily_production;

#[cfg(test)]
mod tests;

pub(crate) mod production_ledger;
mod reservations;

pub use reservations::InputReservation;
pub use reservations::consume_reserved_inputs;
pub use reservations::reserve_inputs;
