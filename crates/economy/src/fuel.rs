//! The fuel that homes leave to work, and who has more than they need.

pub(crate) mod after_homes;
pub(crate) mod surplus;

pub use crate::ledger_ops::fuel_holding;
pub use crate::ledger_ops::fuel_year_need;
pub use crate::ledger_ops::fuel_year_target;
pub(crate) use crate::rules_data::cheapest_class_member;
pub use crate::rules_data::class_ranking;
pub(crate) use crate::rules_data::class_ranking_with_effective;
pub use crate::rules_data::compare_effective_rate;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use after_homes::LookFuel;
#[cfg(test)]
pub(crate) use after_homes::SpareFuel;
pub use surplus::{
    Homes, Origin, Rounds, SurplusDay, is_home_fuel, last_round_of, surplus_shares_in,
};
