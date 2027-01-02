//! Saved structural condition, exact carries, and the monthly condition update.

pub use crate::state_records::condition::StructuralCondition;

/// Book exact attended repair progress into condition and its recovery carry.
///
/// # Errors
/// Rejects invalid condition, a negative progress, or work beyond the target.
pub(crate) fn book_repair(
    condition: &mut StructuralCondition,
    target: u32,
    progress: &ck_sim::exact_ratio::ExactRatio,
) -> Result<(), &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    condition.validate().map_err(|_| "invalid condition")?;
    if target > 120_000 || target < condition.value || progress < &R::ZERO {
        return Err("invalid repair progress");
    }
    let total = R::from(condition.value) + &condition.recovery_carry + progress;
    if total > R::from(target) {
        return Err("repair exceeds target");
    }
    let whole = u32::try_from(total.to_integer()).map_err(|_| "repair overflow")?;
    condition.value = whole;
    condition.recovery_carry = total - R::from(whole);
    Ok(())
}

/// Apply one month's exact condition change. Returns whether a collapse is due.
///
/// # Errors
/// Rejects invalid shares, carries or condition.
pub(crate) fn apply_month(
    condition: &mut StructuralCondition,
    unmet: &ck_sim::exact_ratio::ExactRatio,
    iron: &ck_sim::exact_ratio::ExactRatio,
    makeshift: &ck_sim::exact_ratio::ExactRatio,
) -> Result<bool, &'static str> {
    let next = update_condition(
        condition.value,
        unmet,
        iron,
        makeshift,
        &condition.fall_carry,
        &condition.recovery_carry,
    )?;
    condition.value = next.condition;
    condition.fall_carry = next.fall_carry;
    condition.recovery_carry = next.recovery_carry;
    Ok(next.collapse)
}

/// The output and housing multiplier set by a building's condition.
///
/// Condition is measured in 1/1200 of a percentage point, with 120,000
/// representing full condition. At or above 60,000 it has no penalty.
///
/// # Errors
/// Returns an error for a value above full condition.
pub fn condition_factor(condition: u32) -> Result<ck_sim::exact_ratio::ExactRatio, &'static str> {
    if condition > 120_000 {
        return Err("condition exceeds full condition");
    }
    Ok(ck_sim::exact_ratio::ExactRatio::from_signed(
        i128::from(condition.min(60_000)),
        60_000,
    ))
}

/// Result of applying one month's unmet upkeep or recovery, before collapse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConditionUpdate {
    /// New whole-unit condition.
    pub condition: u32,
    /// Fractional loss saved for the next loss.
    pub fall_carry: ck_sim::exact_ratio::ExactRatio,
    /// Fractional recovery saved for the next recovery.
    pub recovery_carry: ck_sim::exact_ratio::ExactRatio,
    /// The building was already at zero and still has unmet upkeep.
    pub collapse: bool,
}

/// Apply the exact monthly change without integrating the scheduling or valuation steps.
///
/// Shares and carries are exact rationals; both carries must be in [0, 1),
/// and iron and makeshift shares must sum to at most one.
///
/// # Errors
/// Rejects invalid condition, shares or carries.
pub fn update_condition(
    condition: u32,
    unmet: &ck_sim::exact_ratio::ExactRatio,
    iron: &ck_sim::exact_ratio::ExactRatio,
    makeshift: &ck_sim::exact_ratio::ExactRatio,
    fall_carry: &ck_sim::exact_ratio::ExactRatio,
    recovery_carry: &ck_sim::exact_ratio::ExactRatio,
) -> Result<ConditionUpdate, &'static str> {
    use ck_sim::exact_ratio::ExactRatio;

    let zero = ExactRatio::ZERO;
    let one = ExactRatio::ONE;
    if condition > 120_000
        || [unmet, iron, makeshift]
            .iter()
            .any(|v| *v < &zero || *v > &one)
        || iron + makeshift > one
        || [fall_carry, recovery_carry]
            .iter()
            .any(|v| *v < &zero || *v >= &one)
    {
        return Err("invalid condition share or carry");
    }
    let mut result = ConditionUpdate {
        condition,
        fall_carry: fall_carry.clone(),
        recovery_carry: recovery_carry.clone(),
        collapse: condition == 0 && unmet > &zero,
    };
    if unmet > &zero {
        let exact = unmet * ExactRatio::from(2400) + fall_carry;
        let whole = u32::try_from(exact.to_integer()).map_err(|_| "condition loss overflow")?;
        result.condition = condition.saturating_sub(whole);
        result.fall_carry = if result.condition == 0 {
            zero
        } else {
            exact.fract()
        };
    } else {
        let exact =
            iron * ExactRatio::from(1200) + makeshift * ExactRatio::from(100) + recovery_carry;
        let whole = u32::try_from(exact.to_integer()).map_err(|_| "condition recovery overflow")?;
        result.condition = condition.saturating_add(whole).min(120_000);
        result.recovery_carry = if result.condition == 120_000 {
            zero
        } else {
            exact.fract()
        };
    }
    Ok(result)
}
