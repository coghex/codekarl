//! Unit tests for daily production carry arithmetic, raw accrual, holds, and sea catch.

pub(super) use super::{TICKS_PER_UNIT, accrue, accrue_factors};

mod byproducts_and_sea_catch;
mod carry_holds_and_staffing;
mod raw_yield_and_attendance;
