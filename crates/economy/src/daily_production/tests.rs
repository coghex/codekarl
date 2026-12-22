//! Unit tests for daily production carry arithmetic, raw accrual, holds, and sea catch.

pub(super) use super::{
    DrawSource, HoldSplit, TICKS_PER_UNIT, accrue, accrue_factors, debit_hold, draw_unlocked,
    retain_locked, split_hold,
};

mod byproducts_and_sea_catch;
mod carry_holds_and_staffing;
mod raw_yield_and_attendance;
