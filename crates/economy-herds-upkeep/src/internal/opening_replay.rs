//! What `ck-economy-opening-replay` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use ck_economy::internal::opening_replay::*;
/// Parts of `manure`.
pub mod manure {
    pub use crate::manure::day_parts;
    pub use crate::manure::may_gather;
    pub use crate::manure::yearly_milli;
    pub use ck_economy::internal::opening_replay::manure::*;
}

/// Parts of `stored_feed`.
pub mod stored_feed {
    pub use crate::stored_feed::forget;
    pub use ck_economy::internal::opening_replay::stored_feed::*;
}
