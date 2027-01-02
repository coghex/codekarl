//! What the whole day in `ck-economy-world` needs of the private parts of this crate.
//!
//! A module here has the name of the module whose items it opens.

pub use crate::counter_records::{add_counter_units, prepare_place_counters};
pub use crate::ledger_ops::daily_ownership;
pub use crate::market_data::TasteSnapshot;
pub use crate::overflow_routes::route_pop_surplus_aged;
pub use crate::rules_data::missing_data;
pub use crate::state_records::ledgers::add_daily_good;
pub use crate::stock_ledger::{total_state_herds, total_state_stored_goods, total_stored_goods};
pub use crate::stock_receipts::{HomeSize, pop_occupied_stock, pop_store_limits};
pub use crate::storage_capacity::{LiveCaps, volume_used};

/// The lamps of churches.
pub mod church_light {
    pub use crate::church_light::burn;
}

/// The goods of other cultures.
pub mod culture_goods {
    pub use crate::state_records::culture::CultureGood;
}

/// The state of a place.
pub mod economy_state {
    pub use crate::economy_state::set_clock;
}

/// The food of people on a trip.
pub mod food_expedition {
    pub use crate::food_expedition::meals::feed;
}

/// The suppers that a noon left to be eaten.
pub mod supper_state {
    pub use crate::supper_state::{PendingSupper, SupperPlace, pantry_interval};
}

/// The data of trade.
pub mod trade_data {
    pub use crate::trade_data::number_held;
}
