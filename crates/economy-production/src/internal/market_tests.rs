//! What the tests of `ck-economy-market` read of the private parts of this crate. It is in no production build.

pub use ck_economy_herds_upkeep::internal::market_tests::*;
/// Fuel for homes.
pub mod fuel {
    /// What a noon leaves for the looks after it.
    pub mod after_homes {
        pub use crate::fuel::after_homes::forget;
    }
}
