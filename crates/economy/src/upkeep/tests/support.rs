//! Shared ratio and generic wood-tool fixtures for upkeep tests.

use super::*;

pub(super) fn q(n: i64, d: i64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(n), i128::from(d))
}

// Exercise the generic class allocator with a deliberately overlapping
// tool/container good; shipped hardwood no longer supplies tools.
pub(super) fn generic_test_wood_tool(rules: &mut Rules) {
    let good = rules
        .goods
        .iter_mut()
        .find(|good| good.id == "hardwood")
        .unwrap();
    if !good.tags.iter().any(|tag| tag == "tools") {
        good.tags.push("tools".into());
    }
    good.supplies.insert("tools".into(), 1000);
}

/// A month whose levels are not told apart.
pub(super) fn idle() -> ToolUse {
    ToolUse::default()
}
