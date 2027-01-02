//! Whole-day tests moved from `ck-economy` (DT-1, CK-924): fuel, herds, clothing, culture goods, soap, recipe capacity, and witnesses.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]

use ck_economy_world::fixtures::*;
use ck_economy_world::*;
use ck_sim::{Canonical, Date, Reader};

mod bone_boiling;
mod building_levels;
mod clothing;
mod culture_goods;
mod dairy_spoilage;
mod fuel_balances;
mod fuel_comfort;
mod fuel_storage;
mod herd_pause_witness;
mod herd_products;
mod herd_work;
mod recipe_capacity;
mod shipped_data;
mod soap;
