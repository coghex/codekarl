//! Contracts and estates beside trade jobs, vehicles and trips.

pub(crate) use ck_economy::internal::contracts::PlaceEstateLocks;
pub(crate) use ck_economy_world::contracts::*;

mod estate_settlement;
mod herd_payments;
mod last_deaths;
mod stock_reservations;
