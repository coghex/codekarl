//! What `ck-economy-contracts` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use ck_economy::internal::contracts::*;
/// The condition of animals.
pub mod herd_condition {
    pub use crate::herd_condition::take_heads;
    pub use ck_economy::internal::contracts::herd_condition::*;
}

/// The standing of homes.
pub mod status {
    pub use crate::status::herd_plan;
}
