//! What `ck-economy-contracts` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::live_caps::receive_building;
pub use crate::live_caps::receive_storehouse;
pub use ck_economy_herds_upkeep::internal::contracts::*;
