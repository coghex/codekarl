//! The condition of animals: what a day's feed does to it, what it gives, and how it moves with the animals (CK-886).
//!
//! The records stay here, and what all of the core does with them. The rest is in `ck-economy-herds-upkeep`.

pub use crate::ledger_ops::herds::{
    Give, carcasses, herd_of_job, put_heads, record_starved, share_pm,
};
pub use crate::state_records::herds::{
    Condition, Conditions, FULL, Group, HerdTransfer, price_pm, worth_at,
};
