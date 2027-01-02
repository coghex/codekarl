//! What the tests of `ck-economy-herds-upkeep` read of the private parts of this crate, beside what the other surfaces show. It is in no
//! production build.

pub use super::hiring_tests::figures;
pub use super::trade::animal_lots::{take_first, worth};
pub use crate::animal_lots::{AnimalLot, Stand};
pub use crate::ore_claims::{OreSite, SavedOreClaim};
pub use crate::trade_data::{Hands, Job, JobKind, Vehicle};

/// The ticks of one gram of feed.
pub const TICKS_PER_G: u128 = crate::state_records::herds::TICKS_PER_G;
