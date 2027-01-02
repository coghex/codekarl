//! What `ck-economy-opening` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::herd_capacity::herd_levels;
pub use ck_economy::internal::opening::*;

/// Parts of `status`.
pub mod status {
    pub use crate::status::sample_place;
}
