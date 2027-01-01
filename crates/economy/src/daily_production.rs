//! Whole-number carry arithmetic for daily production (CK-519 §5.1).
//!
//! One saved tick is a fixed fraction of a unit, independent of the month or
//! staffing. A caller supplies the exact non-negative daily amount as a ratio.

#[cfg(test)]
mod tests;

pub(crate) mod carry_and_day_yields;
pub(crate) mod holds_debits_and_attendance;
pub(crate) mod raw_accrual_and_staffing;

pub use carry_and_day_yields::CatchDay;
pub use carry_and_day_yields::MilkDay;
pub use carry_and_day_yields::RawYield;
pub use carry_and_day_yields::TICKS_PER_UNIT;
pub use carry_and_day_yields::accrue;
pub use carry_and_day_yields::accrue_factors;
pub use carry_and_day_yields::accrue_fraction;
pub use carry_and_day_yields::accrue_unpaid_daily;
pub use carry_and_day_yields::accrue_unpaid_daily_exact;
pub use carry_and_day_yields::catch_factor;

pub use holds_debits_and_attendance::DrawSource;
pub use holds_debits_and_attendance::HoldSplit;
pub use holds_debits_and_attendance::debit_building;
pub use holds_debits_and_attendance::debit_hold;
pub use holds_debits_and_attendance::debit_reserved_building;
pub use holds_debits_and_attendance::draw_unlocked;
pub use holds_debits_and_attendance::receive_own_make;
pub use holds_debits_and_attendance::retain_locked;
#[cfg(test)]
pub(crate) use holds_debits_and_attendance::sample_attendance;
#[cfg(test)]
pub(crate) use holds_debits_and_attendance::sample_attendance_crews;
pub use holds_debits_and_attendance::split_hold;
pub(crate) use holds_debits_and_attendance::worked_pay;

pub(crate) use raw_accrual_and_staffing::CarryScale;
pub(crate) use raw_accrual_and_staffing::JobDays;
pub(crate) use raw_accrual_and_staffing::PresentCrews;
pub use raw_accrual_and_staffing::accrue_raw_good;
pub(crate) use raw_accrual_and_staffing::accrue_raw_pooled;
pub use raw_accrual_and_staffing::accrue_raw_pooled_exact;
pub use raw_accrual_and_staffing::effective_manager_factor;
pub use raw_accrual_and_staffing::herd_soft_limits;
pub use raw_accrual_and_staffing::level_staffed_exact;
pub use raw_accrual_and_staffing::level_staffed_micro;
pub use raw_accrual_and_staffing::pooled_effective_days;
pub use raw_accrual_and_staffing::production_days;
pub use raw_accrual_and_staffing::production_days_exact;
pub use raw_accrual_and_staffing::remaining_raw_work_share;
pub use raw_accrual_and_staffing::save_shearing_work;
pub use raw_accrual_and_staffing::weighted_suitability;
pub use raw_accrual_and_staffing::weighted_suitability_exact;
pub(crate) use raw_accrual_and_staffing::within_the_boat;
