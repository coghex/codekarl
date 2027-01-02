//! Exact repair requirements, attendance, and progress against backing.

use super::producer_pool_indices;

/// Take the repair quota from producer pools, preserving every exact remainder.
/// Manager pools retain their days. The plan records only work actually taken.
///
/// # Errors
/// Rejects inconsistent pools, staffing, saved plan or calendar data.
pub fn take_daily_repair_work(
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
    pools: &[crate::JobPool],
    staffed_micro: &[u64],
    days_in_month: u8,
) -> Result<Vec<ck_sim::exact_ratio::ExactRatio>, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || crate::missing_data("building.repair_work".into(), "invalid repair attendance");
    if pools.len() != staffed_micro.len() {
        return Err(fail());
    }
    let mut remaining = Vec::with_capacity(pools.len());
    for (pool, &days) in pools.iter().zip(staffed_micro) {
        if days > pool.places.checked_mul(1_000_000).ok_or_else(fail)? {
            return Err(fail());
        }
        remaining.push(R::from_signed(i128::from(days), 1_000_000));
    }
    let active = crate::working_method_levels(building)?;
    let selected = producer_pool_indices(definition, &active, pools);
    let selected_days = selected
        .iter()
        .map(|&index| remaining[index].clone())
        .collect::<Vec<_>>();
    let Some(plan) = building
        .condition
        .repair_intent
        .as_mut()
        .and_then(|intent| intent.plan.as_mut())
    else {
        return Ok(remaining);
    };
    let taken = crate::building_condition::take_day(plan, days_in_month, &selected_days)
        .map_err(|_| fail())?;
    for (index, amount) in selected.into_iter().zip(taken) {
        remaining[index] -= amount;
    }
    Ok(remaining)
}

/// Exact progress planned with iron tools and with stones and sticks from the ground, before attendance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairProgress {
    /// Condition units planned with iron tools.
    pub iron: ck_sim::exact_ratio::ExactRatio,
    /// Condition units planned with a stone and a stick.
    pub pairs: ck_sim::exact_ratio::ExactRatio,
    /// Work-days needed by the plan.
    pub work_days: ck_sim::exact_ratio::ExactRatio,
}

/// Exact material, work and tool requirements for a planned condition gain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairRequirements {
    /// Material class units, before selecting and reserving physical goods.
    pub materials: std::collections::BTreeMap<String, ck_sim::exact_ratio::ExactRatio>,
    /// Producer work-days required for the plan.
    pub work_days: ck_sim::exact_ratio::ExactRatio,
    /// Total tools or makeshift pairs, before choosing the tool portions.
    pub tools: ck_sim::exact_ratio::ExactRatio,
}

/// Scale one structural level's build materials and work by capacity and progress.
///
/// # Errors
/// Rejects negative or greater-than-full condition progress.
pub fn repair_requirements(
    cost: &crate::BuildingCost,
    units: u32,
    progress: &ck_sim::exact_ratio::ExactRatio,
) -> Result<RepairRequirements, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    if progress < &R::ZERO || progress > &R::from(120_000) {
        return Err("invalid repair progress");
    }
    let factor = progress * R::from_signed(i128::from(units), 600_000);
    let mut materials = std::collections::BTreeMap::new();
    for (class, quantity) in [
        ("timber", cost.timber),
        ("wood", cost.wood),
        ("clay", cost.clay),
        ("straw", cost.straw),
        ("stone", cost.stone),
        ("cut_stone", cost.cut_stone),
        ("lime", cost.lime),
    ] {
        if quantity != 0 && factor != R::ZERO {
            materials.insert(
                class.to_owned(),
                &factor * num_bigint::BigInt::from(quantity),
            );
        }
    }
    let work_days = factor * num_bigint::BigInt::from(cost.work_days);
    let tools = &work_days / num_bigint::BigInt::from(100);
    Ok(RepairRequirements {
        materials,
        work_days,
        tools,
    })
}

/// Calculate the month's iron-first progress before material clipping.
/// Available iron is in class units, `local` tells whether the place's own ground has stones and sticks for the rest (CK-778), and
/// `work_per_unit` is the exact work-days per condition unit for this building's standing capacity.
///
/// # Errors
/// Rejects negative availability or target, or nonpositive work per unit.
pub fn repair_progress(
    work_per_unit: &ck_sim::exact_ratio::ExactRatio,
    iron_available: &ck_sim::exact_ratio::ExactRatio,
    local: bool,
    remaining_target: &ck_sim::exact_ratio::ExactRatio,
) -> Result<RepairProgress, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let zero = R::ZERO;
    if work_per_unit <= &zero || iron_available < &zero || remaining_target < &zero {
        return Err("invalid repair plan input");
    }
    let iron = (iron_available * R::from(100) / work_per_unit)
        .min(R::from(6000))
        .min(remaining_target.clone());
    let fraction_of_month = &iron / R::from(6000);
    let pair_time_limit = R::from(1200) * (R::ONE - fraction_of_month);
    let pairs = if local {
        pair_time_limit.min(remaining_target - &iron)
    } else {
        zero
    };
    let work_days = (&iron + &pairs) * work_per_unit;
    Ok(RepairProgress {
        iron,
        pairs,
        work_days,
    })
}

/// Clip a repair plan against one combined ledger of exact physical good needs.
/// Requirements sharing a good must already be summed in `needs`. Both tool
/// portions and every requirement are scaled by the same largest factor.
///
/// # Errors
/// Rejects negative plan values or inventory; a missing good has no inventory.
pub fn clip_repair_to_stock(
    plan: &mut RepairProgress,
    needs: &mut std::collections::BTreeMap<u32, ck_sim::exact_ratio::ExactRatio>,
    available: &std::collections::BTreeMap<u32, ck_sim::exact_ratio::ExactRatio>,
) -> Result<ck_sim::exact_ratio::ExactRatio, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let zero = R::ZERO;
    if plan.iron < zero
        || plan.pairs < zero
        || plan.work_days < zero
        || needs.values().any(|n| n < &zero)
        || available.values().any(|n| n < &zero)
    {
        return Err("invalid repair ledger");
    }
    let mut scale = R::ONE;
    for (&good, need) in needs.iter() {
        if need > &zero {
            let held = available
                .get(&good)
                .cloned()
                .unwrap_or_else(|| zero.clone());
            scale = scale.min(held / need);
        }
    }
    plan.iron *= &scale;
    plan.pairs *= &scale;
    plan.work_days *= &scale;
    for need in needs.values_mut() {
        *need *= &scale;
    }
    Ok(scale)
}

/// Ceiling of an exact physical-good need in milli-units.
///
/// # Errors
/// Rejects negative quantities and amounts that exceed u64.
pub fn repair_reserve_milli(need: &ck_sim::exact_ratio::ExactRatio) -> Result<u64, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    if need < &R::ZERO {
        return Err("negative repair need");
    }
    u64::try_from((need * R::from(1000)).ceil().to_integer()).map_err(|_| "repair reserve overflow")
}

/// Split a day's repair quota among producer pools in proportion to their
/// effective work-days. The rest stays available to the morning allocation.
///
/// # Errors
/// Rejects negative quota or effective days.
pub fn repair_work_take(
    quota: &ck_sim::exact_ratio::ExactRatio,
    pools: &[ck_sim::exact_ratio::ExactRatio],
) -> Result<Vec<ck_sim::exact_ratio::ExactRatio>, &'static str> {
    use ck_sim::exact_ratio::ExactRatio;
    let zero = ExactRatio::ZERO;
    if quota < &zero || pools.iter().any(|pool| pool < &zero) {
        return Err("negative repair quota or work");
    }
    let total = pools
        .iter()
        .cloned()
        .fold(zero.clone(), |sum, value| sum + value);
    if total == zero {
        return Ok(vec![zero; pools.len()]);
    }
    let take = quota.clone().min(total.clone());
    Ok(pools.iter().map(|pool| &take * pool / &total).collect())
}
