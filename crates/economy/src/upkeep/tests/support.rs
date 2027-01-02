//! Shared ratio and generic wood-tool fixtures for upkeep tests.

use super::*;

pub(super) fn q(n: i64, d: i64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(n), i128::from(d))
}

/// A month whose levels are not told apart.
pub(super) fn idle() -> ToolUse {
    ToolUse::default()
}
