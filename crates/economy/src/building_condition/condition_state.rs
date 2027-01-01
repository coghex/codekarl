//! Saved structural condition, exact carries, and the monthly condition update.

use super::{
    ProductionValueRing, RepairIntent, RepairReserveLot, RepairSource, Ruin, UpkeepPrepaid,
};

/// Saved whole condition and the two exact sub-unit carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralCondition {
    /// Whole condition units, with 120,000 representing full condition.
    pub value: u32,
    /// Fractional loss below one condition unit.
    pub fall_carry: ck_sim::exact_ratio::ExactRatio,
    /// Fractional recovery below one condition unit.
    pub recovery_carry: ck_sim::exact_ratio::ExactRatio,
    /// Saved production-value history and the current month's running sum.
    pub production_value: ProductionValueRing,
    /// Prepaid structural-upkeep fractions, indexed by good.
    pub upkeep_prepaid: std::collections::BTreeMap<u32, UpkeepPrepaid>,
    /// Backing for the current repair, by source and good.
    pub repair_reserve:
        std::collections::BTreeMap<RepairSource, std::collections::BTreeMap<u32, RepairReserveLot>>,
    /// The current repair intent and this month's planned and attended work.
    pub repair_intent: Option<RepairIntent>,
    /// Collapsed units retained for later restoration or decay.
    pub ruins: Vec<Ruin>,
    /// Whether the last standing unit has collapsed.
    pub ruins_only: bool,
    /// The owners snapshotted before the last workers were released, by pop slot.
    pub ruin_owners: std::collections::BTreeMap<u32, u64>,
}

impl Default for StructuralCondition {
    fn default() -> Self {
        Self {
            value: 120_000,
            fall_carry: ck_sim::exact_ratio::ExactRatio::ZERO,
            recovery_carry: ck_sim::exact_ratio::ExactRatio::ZERO,
            production_value: ProductionValueRing::default(),
            upkeep_prepaid: std::collections::BTreeMap::new(),
            repair_reserve: std::collections::BTreeMap::new(),
            repair_intent: None,
            ruins: Vec::new(),
            ruins_only: false,
            ruin_owners: std::collections::BTreeMap::new(),
        }
    }
}

impl ck_sim::Canonical for StructuralCondition {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.validate()?;
        self.value.encode(out)?;
        crate::trade_data::expedition::encode_ratio(&self.fall_carry, out)?;
        crate::trade_data::expedition::encode_ratio(&self.recovery_carry, out)?;
        self.production_value.encode(out)?;
        self.upkeep_prepaid.encode(out)?;
        self.repair_reserve.encode(out)?;
        self.repair_intent.encode(out)?;
        self.ruins.encode(out)?;
        self.ruins_only.encode(out)?;
        self.ruin_owners.encode(out)
    }

    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let state = Self {
            value: u32::decode(input)?,
            fall_carry: crate::trade_data::expedition::decode_ratio(input)?,
            recovery_carry: crate::trade_data::expedition::decode_ratio(input)?,
            production_value: ProductionValueRing::decode(input)?,
            upkeep_prepaid: std::collections::BTreeMap::decode(input)?,
            repair_reserve: std::collections::BTreeMap::decode(input)?,
            repair_intent: Option::<RepairIntent>::decode(input)?,
            ruins: Vec::<Ruin>::decode(input)?,
            ruins_only: bool::decode(input)?,
            ruin_owners: std::collections::BTreeMap::decode(input)?,
        };
        state.validate()?;
        Ok(state)
    }
}

impl StructuralCondition {
    /// Save the last standing owners before releasing the building's workers.
    ///
    /// # Errors
    /// Rejects nonzero shares that do not add to 1,000 or an oversized slot.
    pub fn snapshot_ruin_owners(&mut self, shares: &[u64]) -> Result<(), &'static str> {
        let sum = shares
            .iter()
            .try_fold(0_u64, |sum, &share| sum.checked_add(share))
            .ok_or("ruin owner overflow")?;
        if sum != 0 && sum != 1000 {
            return Err("invalid ruin owner shares");
        }
        let owners = shares
            .iter()
            .enumerate()
            .filter(|(_, share)| **share != 0)
            .map(|(slot, &share)| {
                Ok((
                    u32::try_from(slot).map_err(|_| "ruin owner slot overflow")?,
                    share,
                ))
            })
            .collect::<Result<_, &'static str>>()?;
        self.ruin_owners = owners;
        self.ruins_only = true;
        Ok(())
    }

    /// Book exact attended repair progress into condition and its recovery carry.
    ///
    /// # Errors
    /// Rejects invalid condition, a negative progress, or work beyond the target.
    pub fn book_repair(
        &mut self,
        target: u32,
        progress: &ck_sim::exact_ratio::ExactRatio,
    ) -> Result<(), &'static str> {
        use ck_sim::exact_ratio::ExactRatio as R;
        self.validate().map_err(|_| "invalid condition")?;
        if target > 120_000 || target < self.value || progress < &R::ZERO {
            return Err("invalid repair progress");
        }
        let total = R::from(self.value) + &self.recovery_carry + progress;
        if total > R::from(target) {
            return Err("repair exceeds target");
        }
        let whole = u32::try_from(total.to_integer()).map_err(|_| "repair overflow")?;
        self.value = whole;
        self.recovery_carry = total - R::from(whole);
        Ok(())
    }

    /// Apply one month's exact condition change. Returns whether a collapse is due.
    ///
    /// # Errors
    /// Rejects invalid shares, carries or condition.
    pub fn apply_month(
        &mut self,
        unmet: &ck_sim::exact_ratio::ExactRatio,
        iron: &ck_sim::exact_ratio::ExactRatio,
        makeshift: &ck_sim::exact_ratio::ExactRatio,
    ) -> Result<bool, &'static str> {
        let next = update_condition(
            self.value,
            unmet,
            iron,
            makeshift,
            &self.fall_carry,
            &self.recovery_carry,
        )?;
        self.value = next.condition;
        self.fall_carry = next.fall_carry;
        self.recovery_carry = next.recovery_carry;
        Ok(next.collapse)
    }

    fn validate(&self) -> Result<(), ck_sim::CanonicalError> {
        let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
        let one = ck_sim::exact_ratio::ExactRatio::ONE;
        let owners = self
            .ruin_owners
            .values()
            .try_fold(0_u64, |sum, &share| sum.checked_add(share));
        if self.value > 120_000
            || (!self.ruins_only && !self.ruin_owners.is_empty())
            || self.ruin_owners.values().any(|&share| share == 0)
            || !matches!(owners, Some(0 | 1000))
            || [&self.fall_carry, &self.recovery_carry]
                .iter()
                .any(|carry| *carry < &zero || *carry >= &one)
            || (self.value == 0 && self.fall_carry != zero)
            || (self.value == 120_000 && self.recovery_carry != zero)
        {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "building condition",
                tag: 0,
            });
        }
        Ok(())
    }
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
