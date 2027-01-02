//! Exact structural calculations shared by building upkeep and collapse.
//!
//! The records stay here, and what all of the core does with them. The rest is in `ck-economy-herds-upkeep`.

pub use crate::rules_data::building_class_supply;
pub use crate::state_records::condition::{
    RepairAmount, RepairIntent, RepairPlan, RepairReserveLot, RepairSource, Ruin,
    StructuralCondition, StructuralUpkeepOutcome,
};
