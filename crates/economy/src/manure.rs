//! Manure that herders gather from living herds, and its drying at the building (CK-739).
//!
//! The records stay here, and what all of the core does with them. The rest is in `ck-economy-herds-upkeep`.

pub use crate::herd_rules::good;
pub(crate) use crate::herd_rules::{other_source, validate};
pub use crate::method_rules::MANURE;
pub use crate::state_records::herds::Drying;
