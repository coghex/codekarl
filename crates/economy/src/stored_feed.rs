//! Stored feed for the animals that grazing leaves hungry (CK-887).
//!
//! The records stay here, and what all of the core does with them. The rest is in `ck-economy-herds-upkeep`.

pub use crate::herd_rules::{AnimalFeed, Table};
pub(crate) use crate::ledger_ops::open_feed::{follow, has_open, left_of};
pub use crate::ledger_ops::open_feed::{spoil_all, valid_in};
pub(crate) use crate::state_records::herds::FedUnits;
pub use crate::state_records::herds::{Eater, Holder, Home, OpenFeed, OpenHere};
