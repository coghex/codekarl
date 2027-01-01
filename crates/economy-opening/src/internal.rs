//! What the crates above this one need of its private parts. It is no interface for other callers: `ck-economy-world` does not pass it on.

pub use crate::opening::{OpeningVisitor, draw, place_outbound_histories};
pub use crate::opening_buildings::place_camp;
pub use crate::opening_employment::fill_starting_employment;
pub use crate::opening_free_ground::FreeGround;
pub use crate::opening_fresh_food::opening_salted_orders;
pub use crate::start_levels::StartDemand;
pub use crate::storage_opening::opening_storage;

/// What only the tests of the crates above need. It is in no production build.
#[cfg(any(test, feature = "test-fixtures"))]
pub mod testing {
    pub use crate::opening_level_selection::assign_building_levels;
}
