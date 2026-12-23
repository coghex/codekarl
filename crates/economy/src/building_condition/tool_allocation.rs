//! Structural tool draws, production tool choices, and exact work factors.

use super::{
    condition_value::class_reference_price, draw_building_structural_class,
    structural_tool_reference_price,
};

/// Structural tools drawn iron first, with a makeshift pair committed atomically.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralTools {
    /// Exact class units supplied by iron tools.
    pub iron: ck_sim::exact_ratio::ExactRatio,
    /// Exact class units supplied by each member of the pair.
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
    let fail = || crate::missing_data("building.upkeep".into(), "invalid structural tool draw");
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
    let left = need - &iron.supplied;
    // Preview each half independently, then commit only their common amount.
    // The loader requires these building classes to have disjoint members.
    let stone = draw_building_structural_class(
        rules,
        prices,
        &mut staged.clone(),
        "stone",
        &left,
        pantry_holds,
        locks,
    )?;
    let wood = draw_building_structural_class(
        rules,
        prices,
        &mut staged.clone(),
        "wood",
        &left,
        pantry_holds,
        locks,
    )?;
    let pairs = stone.supplied.min(wood.supplied);
    let stone = draw_building_structural_class(
        rules,
        prices,
        &mut staged,
        "stone",
        &pairs,
        pantry_holds,
        locks,
    )?;
    let wood = draw_building_structural_class(
        rules,
        prices,
        &mut staged,
        "wood",
        &pairs,
        pantry_holds,
        locks,
    )?;
    if stone.supplied != pairs || wood.supplied != pairs {
        return Err(fail());
    }
    let opened = iron
        .opened
        .iter()
        .zip(&stone.opened)
        .zip(&wood.opened)
        .map(|((&a, &b), &c)| a.checked_add(b)?.checked_add(c))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(fail)?;
    let mut own_value = ck_sim::exact_ratio::ExactRatio::ZERO;
    for (class, draw) in [("tools", &iron), ("stone", &stone), ("wood", &wood)] {
        if draw.own > ck_sim::exact_ratio::ExactRatio::ZERO {
            // Half a pair can cost more than the iron tool the need is priced at.
            let price = class_reference_price(rules, prices, class)?
                .min(structural_tool_reference_price(rules, prices)?);
            own_value += &draw.own * &price;
        }
    }
    *building = staged;
    Ok(StructuralTools {
        iron: iron.supplied,
        pairs,
        opened,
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
) -> Result<crate::switching::Fraction, &'static str> {
    let tool = production_tool_factor(need, iron, pairs)?;
    let combined = combine_production_factors(other_pm, &tool)?;
    crate::switching::Fraction::from_nonnegative_rational(&combined)
        .ok_or("invalid production factor")
}

/// Whole alternative chosen first for a production tool need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferredTool {
    /// Draw iron before filling the remainder with pairs.
    Iron,
    /// Draw pairs before filling the remainder with iron.
    Pairs,
}

/// Choose between the two full-day alternatives at their nominal costs.
/// An exact net-value tie chooses iron, before considering available stock.
///
/// # Errors
/// Rejects negative output value or nominal costs.
pub fn preferred_production_tool(
    full_value: &ck_sim::exact_ratio::ExactRatio,
    iron_cost: &ck_sim::exact_ratio::ExactRatio,
    pair_cost: &ck_sim::exact_ratio::ExactRatio,
) -> Result<PreferredTool, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let comparison = compare_production_tool_alternatives(
        full_value,
        &R::ONE,
        iron_cost,
        &R::from_signed(3, 4),
        pair_cost,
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
    /// Class units of paired stone and wood debited from each class.
    pub pairs: ck_sim::exact_ratio::ExactRatio,
    /// Unmet class units.
    pub missing: ck_sim::exact_ratio::ExactRatio,
    /// Resulting output factor.
    pub factor: ck_sim::exact_ratio::ExactRatio,
}

/// Allocate the chosen whole alternative first, then the other, without mutation.
///
/// # Errors
/// Rejects negative needs or inventory.
pub fn allocate_production_tools(
    need: &ck_sim::exact_ratio::ExactRatio,
    iron_available: &ck_sim::exact_ratio::ExactRatio,
    stone_available: &ck_sim::exact_ratio::ExactRatio,
    wood_available: &ck_sim::exact_ratio::ExactRatio,
    preferred: PreferredTool,
) -> Result<ProductionTools, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let zero = R::ZERO;
    if [need, iron_available, stone_available, wood_available]
        .iter()
        .any(|v| *v < &zero)
    {
        return Err("negative production tool quantity");
    }
    let pair_capacity = stone_available.clone().min(wood_available.clone());
    let (iron, pairs) = match preferred {
        PreferredTool::Iron => {
            let iron = need.clone().min(iron_available.clone());
            let pairs = (need - &iron).min(pair_capacity);
            (iron, pairs)
        }
        PreferredTool::Pairs => {
            let pairs = need.clone().min(pair_capacity);
            let iron = (need - &pairs).min(iron_available.clone());
            (iron, pairs)
        }
    };
    let missing = need - &iron - &pairs;
    let factor = production_tool_factor(need, &iron, &pairs)?;
    Ok(ProductionTools {
        iron,
        pairs,
        missing,
        factor,
    })
}
