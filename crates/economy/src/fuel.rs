//! The fuel that homes leave to work, and who has more than they need.

pub(crate) mod surplus;

pub use crate::ledger_ops::fuel_holding;
pub use crate::ledger_ops::fuel_year_need;
pub use crate::ledger_ops::fuel_year_target;
#[cfg(test)]
pub(crate) use crate::rules_data::cheapest_class_member;
pub use crate::rules_data::class_ranking;
pub use crate::rules_data::compare_effective_rate;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use crate::state_records::fuel::LookFuel;
pub use surplus::{
    Homes, Origin, Rounds, SurplusDay, is_home_fuel, last_round_of, surplus_shares_in,
};
