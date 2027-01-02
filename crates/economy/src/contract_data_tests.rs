//! The saved contracts, their codecs, and what they hold back. How contracts are made, paid and ended is tested in `ck-economy-contracts`.

use ck_sim::Canonical;

use crate::{contracts::*, fixtures::noon as date};

mod credit_history;
mod due_stage;
mod estate_settlement;
mod food_reference;
mod herd_payments;
mod loan_schedule;
mod offer_matching;
mod saved_contracts;
mod security_records;
mod stage_shares;
mod stock_reservations;
mod storehouse_estates;
mod supply_views;
