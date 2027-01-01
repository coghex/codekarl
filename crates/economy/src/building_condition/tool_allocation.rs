//! Structural tool draws, production tool choices, and exact work factors.

use super::{draw_building_structural_class, structural_tool_reference_price};

/// Structural tools: iron from the store first, then stones and sticks from the place's own ground.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralTools {
    /// Exact class units supplied by iron tools.
    pub iron: ck_sim::exact_ratio::ExactRatio,
    /// Exact class units that a stone and a stick from the ground stand in for (CK-778).
    pub pairs: ck_sim::exact_ratio::ExactRatio,
    /// Whole goods opened in rules order.
    pub opened: Vec<u64>,
    /// Value a craft workshop's own products supplied, within what the tools are priced at (CK-655).
    pub own_value: ck_sim::exact_ratio::ExactRatio,
}

/// Draw a structural tool need from building stock and its pantry.
///
/// # Errors
/// Rejects invalid inventories, prices, holds or a negative need, without mutation.
pub fn draw_structural_tools(
    rules: &crate::Rules,
    prices: &[u64],
    building: &mut crate::BuildingState,
    need: &ck_sim::exact_ratio::ExactRatio,
    pantry_holds: &[u64],
    locks: &[crate::daily_production::HoldSplit],
) -> Result<StructuralTools, crate::DataError> {
    let mut staged = building.clone();
    let iron = draw_building_structural_class(
        rules,
        prices,
        &mut staged,
        "tools",
        need,
        pantry_holds,
        locks,
    )?;
    // People pick up a stone and a stick for the rest, if their ground has both (CK-778).
    let pairs = if building.local_tools.both() {
        need - &iron.supplied
    } else {
        ck_sim::exact_ratio::ExactRatio::ZERO
    };
    let own_value = &iron.own * &structural_tool_reference_price(rules, prices)?;
    *building = staged;
    Ok(StructuralTools {
        iron: iron.supplied,
        pairs,
        opened: iron.opened,
        own_value,
    })
}

/// Exact output factor for iron, makeshift and missing production tools.
///
/// # Errors
/// Rejects negative or over-supplied shares.
pub fn production_tool_factor(
    need: &ck_sim::exact_ratio::ExactRatio,
    iron: &ck_sim::exact_ratio::ExactRatio,
    pairs: &ck_sim::exact_ratio::ExactRatio,
) -> Result<ck_sim::exact_ratio::ExactRatio, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let zero = R::ZERO;
    let one = R::ONE;
    if need < &zero || iron < &zero || pairs < &zero || iron + pairs > *need {
        return Err("invalid production tool shares");
    }
    if need == &zero {
        return Ok(one);
    }
    let missing = need - iron - pairs;
    Ok(one
        - pairs / (need * num_bigint::BigInt::from(4))
        - missing / (need * num_bigint::BigInt::from(2)))
}

/// Compare two production alternatives using exact full output value and costs.
/// A tie is returned to the caller rather than assigning an ordering rule.
///
/// # Errors
/// Rejects negative values or factors outside zero through one.
pub fn compare_production_tool_alternatives(
    full_value: &ck_sim::exact_ratio::ExactRatio,
    first_factor: &ck_sim::exact_ratio::ExactRatio,
    first_cost: &ck_sim::exact_ratio::ExactRatio,
    second_factor: &ck_sim::exact_ratio::ExactRatio,
    second_cost: &ck_sim::exact_ratio::ExactRatio,
) -> Result<std::cmp::Ordering, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let zero = R::ZERO;
    let one = R::ONE;
    if full_value < &zero
        || first_cost < &zero
        || second_cost < &zero
        || first_factor < &zero
        || first_factor > &one
        || second_factor < &zero
        || second_factor > &one
    {
        return Err("invalid production alternative value");
    }
    Ok((full_value * first_factor - first_cost).cmp(&(full_value * second_factor - second_cost)))
}

/// Multiply the exact tool factor by the existing non-tool shortage factor.
///
/// # Errors
/// Rejects an out-of-range per-mille factor or an invalid tool factor.
pub fn combine_production_factors(
    other_pm: u16,
    tools: &ck_sim::exact_ratio::ExactRatio,
) -> Result<ck_sim::exact_ratio::ExactRatio, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    if other_pm > 1000 || tools < &R::from_signed(1, 2) || tools > &R::ONE {
        return Err("invalid production factors");
    }
    Ok(tools * R::from_signed(i128::from(other_pm), 1000))
}

/// Compute the exact level factor in the production engine's fraction type.
///
/// # Errors
/// Rejects invalid tool shares or an invalid other-shortage factor.
pub fn production_level_factor(
    other_pm: u16,
    need: &ck_sim::exact_ratio::ExactRatio,
    iron: &ck_sim::exact_ratio::ExactRatio,
    pairs: &ck_sim::exact_ratio::ExactRatio,
) -> Result<crate::fractions::Fraction, &'static str> {
    let tool = production_tool_factor(need, iron, pairs)?;
    let combined = combine_production_factors(other_pm, &tool)?;
    crate::fractions::Fraction::from_nonnegative_rational(&combined)
        .ok_or("invalid production factor")
}

/// Whole alternative chosen first for a production tool need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferredTool {
    /// Draw iron, and make do with a stone and a stick for the remainder where the ground has them.
    Iron,
    /// Make do with a stone and a stick, and leave the iron.
    Pairs,
}

/// Choose between a full day with iron and one with a stone and a stick, which cost nothing.
/// An exact net-value tie chooses iron, before considering available stock.
///
/// # Errors
/// Rejects a negative output value or cost.
pub fn preferred_production_tool(
    full_value: &ck_sim::exact_ratio::ExactRatio,
    iron_cost: &ck_sim::exact_ratio::ExactRatio,
) -> Result<PreferredTool, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let comparison = compare_production_tool_alternatives(
        full_value,
        &R::ONE,
        iron_cost,
        &R::from_signed(3, 4),
        &R::ZERO,
    )?;
    Ok(if comparison == std::cmp::Ordering::Less {
        PreferredTool::Pairs
    } else {
        PreferredTool::Iron
    })
}

/// Exact fulfilled quantities and the production factor for one tool need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionTools {
    /// Class units of iron tools debited.
    pub iron: ck_sim::exact_ratio::ExactRatio,
    /// Class units that a stone and a stick from the ground stand in for (CK-778). Nothing is debited for them.
    pub pairs: ck_sim::exact_ratio::ExactRatio,
    /// Unmet class units.
    pub missing: ck_sim::exact_ratio::ExactRatio,
    /// Resulting output factor.
    pub factor: ck_sim::exact_ratio::ExactRatio,
}

impl ProductionTools {
    /// The tools of a level whose work needs none.
    pub(crate) const fn unused() -> Self {
        use ck_sim::exact_ratio::ExactRatio as R;
        Self {
            iron: R::ZERO,
            pairs: R::ZERO,
            missing: R::ZERO,
            factor: R::ONE,
        }
    }
}

/// Allocate the chosen alternative without mutation. `local` tells whether the place's own ground has stones and sticks for the need
/// that iron does not cover; without them iron is all there is.
///
/// # Errors
/// Rejects negative needs or inventory.
pub fn allocate_production_tools(
    need: &ck_sim::exact_ratio::ExactRatio,
    iron_available: &ck_sim::exact_ratio::ExactRatio,
    local: bool,
    preferred: PreferredTool,
) -> Result<ProductionTools, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let zero = R::ZERO;
    if need < &zero || iron_available < &zero {
        return Err("negative production tool quantity");
    }
    let iron = if local && preferred == PreferredTool::Pairs {
        zero.clone()
    } else {
        need.clone().min(iron_available.clone())
    };
    let pairs = if local { need - &iron } else { zero };
    let missing = need - &iron - &pairs;
    let factor = production_tool_factor(need, &iron, &pairs)?;
    Ok(ProductionTools {
        iron,
        pairs,
        missing,
        factor,
    })
}
