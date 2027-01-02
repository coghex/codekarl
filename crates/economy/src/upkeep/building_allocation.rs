//! Exact microunit and rational allocation of remaining building inputs to upkeep.

use super::{
    Allocation, BTreeMap, BigInt, BuildingState, DataError, ExactRatio, Need, Rules, Sign,
    exact_micro_u128, floor_milli_u128, is_negative, is_zero, missing_data, need_order,
    one_rational, rational_u128, zero_rational,
};

fn class_slot(class: &str) -> Option<usize> {
    match class {
        "tools" => Some(0),
        "container" => Some(1),
        "cordage" => Some(2),
        _ => None,
    }
}

struct FastNeedDraw {
    debits: Vec<(usize, u128)>,
    supplied_micro: u128,
    factor_pm: u128,
}

fn try_allocate_need_u128(
    rules: &Rules,
    avail_milli: &[u128],
    ranking: &[usize],
    class: &str,
    amount: &ExactRatio,
) -> Option<FastNeedDraw> {
    let wanted_micro = exact_micro_u128(amount)?;
    if wanted_micro == 0 {
        return Some(FastNeedDraw {
            debits: Vec::new(),
            supplied_micro: 0,
            factor_pm: 1000,
        });
    }
    let mut left_micro = wanted_micro;
    let mut debits = Vec::new();
    for &good in ranking {
        if left_micro == 0 {
            break;
        }
        let available = avail_milli[good];
        if available == 0 {
            continue;
        }
        let eff_pm = rules.goods[good].category_supplied(class, 1);
        if eff_pm == 0 {
            return None;
        }
        let max_supply_micro = available.checked_mul(eff_pm)?;
        if max_supply_micro <= left_micro {
            debits.push((good, available));
            left_micro -= max_supply_micro;
        } else {
            let debit_milli = left_micro.div_ceil(eff_pm);
            debits.push((good, debit_milli));
            left_micro = 0;
            break;
        }
    }
    let supplied_micro = wanted_micro - left_micro;
    let factor_pm = (supplied_micro.checked_mul(1000)? / wanted_micro).max(800);
    Some(FastNeedDraw {
        debits,
        supplied_micro,
        factor_pm,
    })
}

fn allocate_need_rational(
    rules: &Rules,
    stock: &mut [ExactRatio],
    ranking: &[usize],
    class: &str,
    amount: &ExactRatio,
    allocation: &mut Allocation,
) {
    let mut left = amount.clone();
    let mut supplied = zero_rational();
    for &good in ranking {
        if is_zero(&left) {
            break;
        }
        let avail_milli = (&stock[good] * ExactRatio::from(1000)).to_integer();
        if avail_milli.sign() != Sign::Plus {
            continue;
        }
        let avail = ExactRatio::new(avail_milli, BigInt::from(1000));
        let eff_pm = rules.goods[good].category_supplied(class, 1);
        let effective = rational_u128(eff_pm, 1000);
        let exact = avail.min(&left / &effective);
        if is_zero(&exact) {
            continue;
        }
        let gain = &exact * &effective;
        left -= &gain;
        supplied += gain;
        let debit = ExactRatio::new(
            (&exact * ExactRatio::from(1000)).ceil().to_integer(),
            BigInt::from(1000),
        );
        stock[good] -= &debit;
        allocation.drawn[good] = debit;
    }
    allocation.supplied = supplied.clone();
    let factor = (supplied / amount).max(ExactRatio::from_signed(4, 5));
    allocation.factor =
        ExactRatio::new((factor * ExactRatio::from(1000)).to_integer(), 1000.into());
}

/// Allocate needs by class then level, taking the cheapest available member first.
///
/// The caller supplies the stock remaining after recipes.
/// Stock and output retain exact fractions; opening whole goods into a pantry is
/// the caller's responsibility.
///
/// # Errors
/// Returns an error for inconsistent dimensions, unknown classes or negative amounts.
pub fn allocate(
    rules: &Rules,
    prices: &[u64],
    stock: &mut [ExactRatio],
    needs: &[Need],
) -> Result<Vec<Allocation>, DataError> {
    let zero = zero_rational();
    if stock.len() != rules.goods.len() || stock.iter().any(is_negative) {
        return Err(missing_data("upkeep.stock".into(), "invalid stock"));
    }
    let order = need_order(needs)?;
    let mut result = vec![
        Allocation {
            drawn: vec![zero.clone(); rules.goods.len()],
            opened: vec![0; rules.goods.len()],
            supplied: zero.clone(),
            factor: one_rational(),
        };
        needs.len()
    ];
    let mut rankings: [Option<Vec<usize>>; 3] = [None, None, None];
    for index in order {
        let need = &needs[index];
        if is_zero(&need.amount) {
            continue;
        }
        let slot = class_slot(&need.class)
            .ok_or_else(|| missing_data("upkeep.need".into(), "invalid upkeep need"))?;
        if rankings[slot].is_none() {
            rankings[slot] = Some(crate::rules_data::class_ranking(
                rules,
                prices,
                &need.class,
                &BTreeMap::new(),
                false,
            )?);
        }
        let ranking = rankings[slot].as_deref().unwrap_or(&[]);
        // Try the exact u128 fast path into a temporary buffer; only commit if the whole need fits.
        let mut fast_avail = None;
        if exact_micro_u128(&need.amount).is_some() {
            let mut avail = vec![0_u128; rules.goods.len()];
            let mut all_fit = true;
            for &good in ranking {
                if let Some(milli) = floor_milli_u128(&stock[good]) {
                    avail[good] = milli;
                } else {
                    all_fit = false;
                    break;
                }
            }
            if all_fit {
                fast_avail = Some(avail);
            }
        }
        if let Some(avail) = fast_avail
            && let Some(fast) =
                try_allocate_need_u128(rules, &avail, ranking, &need.class, &need.amount)
        {
            for (good, debit_milli) in fast.debits {
                let debit = rational_u128(debit_milli, 1000);
                stock[good] -= &debit;
                result[index].drawn[good] = debit;
            }
            result[index].supplied = rational_u128(fast.supplied_micro, 1_000_000);
            result[index].factor = rational_u128(fast.factor_pm, 1000);
        } else {
            allocate_need_rational(
                rules,
                stock,
                ranking,
                &need.class,
                &need.amount,
                &mut result[index],
            );
        }
    }
    Ok(result)
}

/// Allocate from the building's pantry and unreserved whole stock, opening
/// only the whole units needed and retaining the fractional remainder.
///
/// # Errors
/// Returns an error for inconsistent stock or an invalid allocation.
#[expect(
    clippy::too_many_lines,
    reason = "Keeps validation order, fast u128 allocation, fallback, and atomic pantry/stock debiting together."
)]
pub fn allocate_building(
    rules: &Rules,
    prices: &[u64],
    building: &mut BuildingState,
    reserved: &[u64],
    needs: &[Need],
) -> Result<Vec<Allocation>, DataError> {
    if building.stock.len() != rules.goods.len() || reserved.len() != rules.goods.len() {
        return Err(missing_data(
            "upkeep.stock".into(),
            "invalid stock dimensions",
        ));
    }
    let mut avail_milli = Vec::with_capacity(rules.goods.len());
    for (index, good) in rules.goods.iter().enumerate() {
        let whole = building.stock[index]
            .checked_sub(reserved[index])
            .ok_or_else(|| missing_data("upkeep.stock".into(), "survival reserve exceeds stock"))?;
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        // Validate every known good's stored sub-milli fraction in exact good order after the reserve check.
        // Because `0 <= fraction < 1` milli-unit, `floor(available * 1000) == whole * 1000 + pantry`.
        crate::ledger_ops::fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
        avail_milli.push(u128::from(whole) * 1000 + u128::from(pantry));
    }
    let order = need_order(needs)?;
    let zero = zero_rational();
    let mut allocations = vec![
        Allocation {
            drawn: vec![zero.clone(); rules.goods.len()],
            opened: vec![0; rules.goods.len()],
            supplied: zero.clone(),
            factor: one_rational(),
        };
        needs.len()
    ];
    let mut rankings: [Option<Vec<usize>>; 3] = [None, None, None];
    let mut need_debits: Vec<(usize, Vec<(usize, u128)>)> = Vec::new();
    for &index in &order {
        let need = &needs[index];
        if is_zero(&need.amount) {
            continue;
        }
        let slot = class_slot(&need.class)
            .ok_or_else(|| missing_data("upkeep.need".into(), "invalid upkeep need"))?;
        if rankings[slot].is_none() {
            rankings[slot] = Some(crate::rules_data::class_ranking(
                rules,
                prices,
                &need.class,
                &BTreeMap::new(),
                false,
            )?);
        }
        let ranking = rankings[slot].as_deref().unwrap_or(&[]);
        if let Some(fast) =
            try_allocate_need_u128(rules, &avail_milli, ranking, &need.class, &need.amount)
        {
            for &(good, debit_milli) in &fast.debits {
                avail_milli[good] -= debit_milli;
                allocations[index].drawn[good] = rational_u128(debit_milli, 1000);
            }
            allocations[index].supplied = rational_u128(fast.supplied_micro, 1_000_000);
            allocations[index].factor = rational_u128(fast.factor_pm, 1000);
            if !fast.debits.is_empty() {
                need_debits.push((index, fast.debits));
            }
        } else {
            // Exact ExactRatio fallback scoped to the ranked goods; debits are still integer milli-units.
            let mut left = need.amount.clone();
            let mut supplied = zero_rational();
            let mut debits = Vec::new();
            for &good in ranking {
                if is_zero(&left) {
                    break;
                }
                if avail_milli[good] == 0 {
                    continue;
                }
                let avail = rational_u128(avail_milli[good], 1000);
                let eff_pm = rules.goods[good].category_supplied(&need.class, 1);
                let effective = rational_u128(eff_pm, 1000);
                let exact = avail.min(&left / &effective);
                if is_zero(&exact) {
                    continue;
                }
                let gain = &exact * &effective;
                left -= &gain;
                supplied += gain;
                let debit_int = (&exact * ExactRatio::from(1000)).ceil().to_integer();
                let debit_milli = u128::try_from(&debit_int)
                    .map_err(|_| missing_data("upkeep.stock".into(), "opening overflow"))?;
                avail_milli[good] -= debit_milli;
                allocations[index].drawn[good] = rational_u128(debit_milli, 1000);
                debits.push((good, debit_milli));
            }
            allocations[index].supplied = supplied.clone();
            let factor = (supplied / &need.amount).max(ExactRatio::from_signed(4, 5));
            allocations[index].factor =
                ExactRatio::new((factor * ExactRatio::from(1000)).to_integer(), 1000.into());
            if !debits.is_empty() {
                need_debits.push((index, debits));
            }
        }
    }
    // Every debit is a positive integer number of milli-units. Because any stored pantry_fraction
    // satisfies `0 <= fraction < 1`, opening `deficit.div_ceil(1000)` whole units produces the exact
    // same integer pantry remainder and leaves `pantry_fractions` unchanged.
    for (allocation_index, debits) in need_debits {
        for (index, debit_milli) in debits {
            let good_id = &rules.goods[index].id;
            let pantry = building
                .recipe_state
                .pantry_milli
                .get(good_id)
                .copied()
                .unwrap_or(0);
            let (units, new_pantry) = if debit_milli <= u128::from(pantry) {
                let rem = u64::try_from(u128::from(pantry) - debit_milli)
                    .map_err(|_| missing_data("upkeep.stock".into(), "opening overflow"))?;
                (0_u64, rem)
            } else {
                let deficit = debit_milli - u128::from(pantry);
                let units = u64::try_from(deficit.div_ceil(1000))
                    .map_err(|_| missing_data("upkeep.stock".into(), "opening overflow"))?;
                let rem = u64::try_from(u128::from(units) * 1000 - deficit)
                    .map_err(|_| missing_data("upkeep.stock".into(), "opening overflow"))?;
                (units, rem)
            };
            building.stock[index] = building.stock[index]
                .checked_sub(units)
                .ok_or_else(|| missing_data("upkeep.stock".into(), "stock underflow"))?;
            allocations[allocation_index].opened[index] = units;
            building
                .recipe_state
                .pantry_milli
                .insert(good_id.clone(), new_pantry);
        }
    }
    Ok(allocations)
}
