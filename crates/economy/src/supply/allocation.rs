//! Supply caps, payer selection, forecast draws, and stock assignment.

use super::{
    Assignment, BTreeMap, BigInt, DataError, ExactRatio, Input, Purpose, Rules, fuel, missing_data,
    order_lots, recipe, units_alone,
};

/// Sum the annual targets that could be assigned to one good, in whole units.
///
/// # Errors
/// Returns an error if a good index or quantity is invalid.
pub fn target_cap(
    rules: &Rules,
    good_index: usize,
    purposes: &[Purpose],
) -> Result<u64, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("supply.cap".into(), "unknown good"))?;
    let mut cap = 0_u64;
    for purpose in purposes {
        let contribution = match &purpose.input {
            Input::Good(index) if *index == good_index => ExactRatio::ONE,
            Input::Good(_) => continue,
            Input::Class { id, quality } => {
                let supply = good.category_supplied(id, 1);
                if supply == 0 {
                    continue;
                }
                let quality = quality.get(&good.id).copied().unwrap_or(1000);
                if quality == 0 {
                    return Err(missing_data("supply.cap".into(), "zero quality"));
                }
                ExactRatio::from_unsigned(supply * u128::from(quality), 1_000_000)
            }
            Input::BuildingClass(id) => {
                let supply = crate::building_condition::building_class_supply(rules, good, id);
                if supply == 0 {
                    continue;
                }
                ExactRatio::from_unsigned(supply, 1000)
            }
        };
        let units = u64::try_from((&purpose.target / contribution).ceil().to_integer())
            .map_err(|_| missing_data("supply.cap".into(), "target overflow"))?;
        cap = cap
            .checked_add(units)
            .ok_or_else(|| missing_data("supply.cap".into(), "target overflow"))?;
    }
    Ok(cap)
}

fn input_has_perishable_member(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    prices: &[u64],
    input: &Input,
) -> Result<bool, DataError> {
    let mut perishable = false;
    let mut check_member = |index: usize| -> Result<(), DataError> {
        let item = rules
            .goods
            .get(index)
            .ok_or_else(|| missing_data("supply.cap".into(), "unknown good"))?;
        // Manure loses its half a day short of a year. The limits of the other fuels stay as they are without it (CK-739).
        if item.id == crate::manure::MANURE {
            return Ok(());
        }
        let multiplier = crate::spoilage::multiplier(&definition.spoil_pm, item)
            .map_err(|problem| missing_data("supply.cap".into(), &problem))?;
        let rate =
            crate::spoilage::effective_rate(item.spoil_ppm, multiplier, building.condition.value)
                .ok_or_else(|| missing_data("supply.cap".into(), "invalid spoilage rate"))?;
        perishable |= matches!(crate::spoilage::keep_days(rate), Some(Some(days)) if days < 366);
        Ok(())
    };
    match input {
        Input::Good(index) => check_member(*index)?,
        Input::Class { id, quality } => {
            if prices.len() != rules.goods.len() {
                return Err(missing_data(
                    "class.prices".to_owned(),
                    "price dimensions do not match goods",
                ));
            }
            if !quality.is_empty() {
                rules.for_each_category_member(id, |index, _| {
                    if quality.get(&rules.goods[index].id).copied().unwrap_or(1000) == 0 {
                        return Err(missing_data(
                            "class.quality".to_owned(),
                            "quality must be positive",
                        ));
                    }
                    Ok(())
                })?;
            }
            let mut first_error: Option<(usize, u128, DataError)> = None;
            let _ = rules.for_each_category_member::<()>(id, |index, supplied| {
                if let Err(err) = check_member(index) {
                    let quality_pm = if quality.is_empty() {
                        1000
                    } else {
                        quality.get(&rules.goods[index].id).copied().unwrap_or(1000)
                    };
                    let effective = supplied * u128::from(quality_pm);
                    let earlier = first_error.as_ref().is_none_or(|&(best_i, best_eff, _)| {
                        fuel::compare_effective_rate(prices, (index, effective), (best_i, best_eff))
                            .is_lt()
                    });
                    if earlier {
                        first_error = Some((index, effective, err));
                    }
                }
                Ok(())
            });
            if let Some((_, _, err)) = first_error {
                return Err(err);
            }
        }
        Input::BuildingClass(id) => {
            if prices.len() != rules.goods.len() {
                return Err(missing_data("building.class".into(), "price dimensions"));
            }
            let mut first_error: Option<(usize, u128, DataError)> = None;
            let _ = rules.for_each_building_class_member::<()>(id, |index, supply| {
                if let Err(err) = check_member(index) {
                    let earlier = first_error.as_ref().is_none_or(|&(best_i, best_sup, _)| {
                        crate::building_condition::compare_class_rate(
                            prices,
                            (index, supply),
                            (best_i, best_sup),
                        )
                        .is_lt()
                    });
                    if earlier {
                        first_error = Some((index, supply, err));
                    }
                }
                Ok(())
            });
            if let Some((_, _, err)) = first_error {
                return Err(err);
            }
        }
    }
    Ok(perishable)
}

/// Sum each purpose's per-member holding row after its spoilage limit.
pub(crate) fn target_cap_bounded(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    good_index: usize,
    purposes: &[Purpose],
) -> Result<u64, DataError> {
    let definition = rules
        .building_def(&building.kind)
        .ok_or_else(|| missing_data("supply.cap".into(), "unknown building"))?;
    let mut total = 0_u64;
    for purpose in purposes {
        let perishable =
            input_has_perishable_member(rules, definition, building, prices, &purpose.input)?;
        let units = if perishable {
            let assignment = Assignment {
                stock: vec![0; rules.goods.len()],
                pantry: vec![ExactRatio::ZERO; rules.goods.len()],
                shortfall: purpose.target.clone(),
            };
            order_lots(rules, building, prices, purpose, &assignment)?
                .into_iter()
                .filter(|(index, _)| *index == good_index)
                .try_fold(0_u64, |sum, (_, amount)| sum.checked_add(amount))
                .ok_or_else(|| missing_data("supply.cap".into(), "target overflow"))?
        } else {
            target_cap(rules, good_index, std::slice::from_ref(purpose))?
        };
        let units = units.max(units_alone(
            rules, definition, building, prices, good_index, purpose,
        )?);
        total = total
            .checked_add(units)
            .ok_or_else(|| missing_data("supply.cap".into(), "target overflow"))?;
    }
    Ok(total)
}

/// Pick the owner with the largest remaining tier-three budget, breaking ties in pop order.
///
/// # Errors
/// Returns an error when owner and budget dimensions differ.
pub fn choose_payer(shares: &[u64], budgets: &[u128]) -> Result<Option<usize>, DataError> {
    if shares.len() != budgets.len() {
        return Err(missing_data(
            "supply.payer".into(),
            "owner and budget dimensions differ",
        ));
    }
    let mut best = None;
    for (index, (&share, &budget)) in shares.iter().zip(budgets).enumerate() {
        if share > 0 && best.is_none_or(|previous| budget > budgets[previous]) {
            best = Some(index);
        }
    }
    Ok(best)
}

/// Draw a class in a forecast, charging each newly opened good once at its own price.
///
/// `stock` is whole unopened units and `pantry` contains physical units already
/// opened. Reuse both across the forecast horizon so pantry contents are sunk.
///
/// # Errors
/// Returns an error for invalid dimensions or quantities, or arithmetic overflow.
pub fn forecast_draw(
    rules: &Rules,
    prices: &[u64],
    stock: &mut [u64],
    pantry: &mut [ExactRatio],
    class: &str,
    quality: &BTreeMap<String, u64>,
    need: &ExactRatio,
) -> Result<(Vec<ExactRatio>, u128), DataError> {
    let zero = ExactRatio::ZERO;
    if stock.len() != rules.goods.len()
        || pantry.len() != rules.goods.len()
        || pantry.iter().any(|amount| amount < &zero)
    {
        return Err(missing_data(
            "supply.forecast".into(),
            "invalid stock or pantry",
        ));
    }
    let mut available: Vec<_> = stock
        .iter()
        .zip(pantry.iter())
        .map(|(&whole, opened)| {
            let total = opened + BigInt::from(whole);
            ExactRatio::new((total * BigInt::from(1000)).to_integer(), 1000.into())
        })
        .collect();
    let drawn = recipe::draw_class(rules, prices, &mut available, class, quality, need)?;
    let mut cost = 0_u128;
    for (index, amount) in drawn.iter().enumerate() {
        let debit = ExactRatio::new(
            (amount * BigInt::from(1000)).ceil().to_integer(),
            1000.into(),
        );
        let from_pantry = pantry[index].clone().min(debit.clone());
        let from_stock = &debit - &from_pantry;
        let opened = u64::try_from(from_stock.ceil().to_integer())
            .map_err(|_| missing_data("supply.forecast".into(), "opening overflow"))?;
        stock[index] = stock[index]
            .checked_sub(opened)
            .ok_or_else(|| missing_data("supply.forecast".into(), "stock underflow"))?;
        pantry[index] += ExactRatio::from(opened) - debit;
        cost = cost
            .checked_add(u128::from(opened) * u128::from(prices[index]))
            .ok_or_else(|| missing_data("supply.forecast".into(), "cost overflow"))?;
    }
    Ok((drawn, cost))
}

/// Choose a purpose's cheapest member and round its shortfall up to whole goods.
///
/// A zero shortfall or a class with no members makes no order. Funding and a
/// building's physical room are applied by the market route.
///
/// # Errors
/// Returns an error for invalid prices, quality, good indices or quantities.
pub fn order(
    rules: &Rules,
    prices: &[u64],
    input: &Input,
    shortfall: &ExactRatio,
) -> Result<Option<(usize, u64)>, DataError> {
    let zero = ExactRatio::ZERO;
    if shortfall < &zero || prices.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.order".into(),
            "invalid prices or shortfall",
        ));
    }
    if shortfall == &zero {
        return Ok(None);
    }
    let (index, effective) = match input {
        Input::Good(index) if *index < rules.goods.len() => (*index, ExactRatio::ONE),
        Input::Good(_) => return Err(missing_data("supply.order".into(), "unknown good")),
        Input::Class { id, quality } => {
            let Some((index, effective)) = fuel::cheapest_class_member(rules, prices, id, quality)?
            else {
                return Ok(None);
            };
            (index, ExactRatio::from_unsigned(effective, 1_000_000))
        }
        Input::BuildingClass(id) => {
            let Some((index, supply)) =
                crate::building_condition::cheapest_building_class_member(rules, prices, id)?
            else {
                return Ok(None);
            };
            (index, ExactRatio::from_unsigned(supply, 1000))
        }
    };
    let units = u64::try_from((shortfall / effective).ceil().to_integer())
        .map_err(|_| missing_data("supply.order".into(), "quantity overflow"))?;
    Ok(Some((index, units)))
}

/// Assign stock once, in purpose order, preserving whole units.
///
/// Callers order recipe inputs before upkeep.
/// An opened pantry balance is assigned as one lot; a whole unit assigned above
/// a target remains reserved for that purpose rather than assigned twice.
///
/// # Errors
/// Returns an error for invalid dimensions, quantities, class quality or good index.
pub fn assign(
    rules: &Rules,
    prices: &[u64],
    stock: &mut [u64],
    pantry: &mut [ExactRatio],
    purposes: &[Purpose],
) -> Result<Vec<Assignment>, DataError> {
    let zero = ExactRatio::ZERO;
    if stock.len() != rules.goods.len()
        || prices.len() != rules.goods.len()
        || pantry.len() != rules.goods.len()
        || pantry.iter().any(|n| n < &zero)
        || purposes.iter().any(|purpose| purpose.target < zero)
    {
        return Err(missing_data(
            "supply.assignment".into(),
            "invalid dimensions or quantity",
        ));
    }
    let mut assignments = Vec::with_capacity(purposes.len());
    for purpose in purposes {
        enum RankedMembers {
            Good(usize),
            Class(Vec<(usize, u128)>),
            BuildingClass(Vec<(usize, u128)>),
        }
        let members = match &purpose.input {
            Input::Good(index) if *index < rules.goods.len() => RankedMembers::Good(*index),
            Input::Good(_) => return Err(missing_data("supply.assignment".into(), "unknown good")),
            Input::Class { id, quality } => RankedMembers::Class(
                fuel::class_ranking_with_effective(rules, prices, id, quality, false)?,
            ),
            Input::BuildingClass(id) => RankedMembers::BuildingClass(
                crate::building_condition::building_class_ranking_with_supply(rules, prices, id)?,
            ),
        };
        let mut result = Assignment {
            stock: vec![0; stock.len()],
            pantry: vec![zero.clone(); stock.len()],
            shortfall: purpose.target.clone(),
        };
        let assign_one = |result: &mut Assignment,
                          stock: &mut [u64],
                          pantry: &mut [ExactRatio],
                          index: usize,
                          contribution: ExactRatio| {
            if result.shortfall == zero {
                return;
            }
            let opened = std::mem::replace(&mut pantry[index], zero.clone());
            let remaining = std::mem::replace(&mut result.shortfall, zero.clone());
            result.shortfall = (remaining - &opened * &contribution).max(zero.clone());
            result.pantry[index] = opened;
            if result.shortfall == zero {
                return;
            }
            let wanted = (&result.shortfall / &contribution).ceil().to_integer();
            let take = u64::try_from(wanted).unwrap_or(u64::MAX).min(stock[index]);
            stock[index] -= take;
            result.stock[index] = take;
            let remaining = std::mem::replace(&mut result.shortfall, zero.clone());
            result.shortfall = (remaining - contribution * BigInt::from(take)).max(zero.clone());
        };
        match members {
            RankedMembers::Good(index) => {
                assign_one(&mut result, stock, pantry, index, ExactRatio::ONE);
            }
            RankedMembers::Class(items) => {
                for (index, effective) in items {
                    if result.shortfall == zero {
                        break;
                    }
                    assign_one(
                        &mut result,
                        stock,
                        pantry,
                        index,
                        ExactRatio::from_unsigned(effective, 1_000_000),
                    );
                }
            }
            RankedMembers::BuildingClass(items) => {
                for (index, supply) in items {
                    if result.shortfall == zero {
                        break;
                    }
                    assign_one(
                        &mut result,
                        stock,
                        pantry,
                        index,
                        ExactRatio::from_unsigned(supply, 1000),
                    );
                }
            }
        }
        assignments.push(result);
    }
    Ok(assignments)
}
