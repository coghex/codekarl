//! Exact status components and deterministic placement of herd targets.
//!
//! The records stay here, and what all of the core does with them. The rest is in `ck-economy-herds-upkeep`.

pub use crate::state_records::status::Snapshot;
pub use crate::status_rules::{Profile, resolve};
