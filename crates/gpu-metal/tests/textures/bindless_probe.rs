//! Bindless residency ledger and live Metal argument-table probe checks.

#[path = "bindless_probe/residency_ledger.rs"]
mod residency_ledger;
#[path = "bindless_probe/table_probe.rs"]
mod table_probe;

pub(super) use residency_ledger::verify_bindless_residency_ledger;
pub(super) use table_probe::verify_bindless_table_probe;
