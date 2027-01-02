//! What the whole day in `ck-economy-world` needs of the private parts of this crate.

pub use crate::live_caps::LiveCaps;
pub use ck_economy::internal::day::*;

/// The lamps of churches.
pub mod church_light {
    pub use crate::church_light::burn;
}
