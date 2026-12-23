//! Payday credits.

use super::{
    BuildingState, DataError, PopState, Rules, contracts, daily_production, food_credit,
    largest_remainder, missing_data, receive_pop, resolve_owner_shares_for, spoilage, wages,
    workshop_earnings,
};

/// What one payday-style split of a building's output left to settle: the wages' worth, and for each good the amounts that did
/// not fit where they were sent (a store the receiver had no room in, or the building's overhead), by building and good.
pub(super) type PendingOverflow = Vec<(usize, usize, Vec<(Option<usize>, food_credit::CreditLot)>)>;

pub(super) fn record_food_receipt(
    rules: &Rules,
    pop: &mut PopState,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let kcal = rules
        .goods
        .get(good)
        .ok_or_else(|| missing_data("food.receipt".into(), "unknown good"))?
        .kcal;
    let amount = units
        .checked_mul(kcal)
        .ok_or_else(|| missing_data("food.receipt".into(), "kcal overflow"))?;
    record_food_kcal(pop, amount)
}

pub(super) fn record_food_kcal(pop: &mut PopState, amount: u64) -> Result<(), DataError> {
    if !pop.consumption.food_history.receive(amount) {
        return Err(missing_data("food.receipt".into(), "history overflow"));
    }
    Ok(())
}

pub(super) fn take_food_credit(
    lot: &mut food_credit::CreditLot,
    units: u64,
) -> Result<u64, DataError> {
    lot.take(units)
        .and_then(|part| part.kcal())
        .ok_or_else(|| missing_data("food.receipt".into(), "invalid credit allocation"))
}

pub(super) fn record_food_payment(
    rules: &Rules,
    pop: &mut PopState,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let kcal = rules
        .goods
        .get(good)
        .and_then(|item| item.kcal.checked_mul(units))
        .ok_or_else(|| missing_data("food.payment".into(), "unknown good or kcal overflow"))?;
    if !pop.consumption.food_out_history.receive(kcal) {
        return Err(missing_data("food.payment".into(), "history overflow"));
    }
    Ok(())
}

// Split food entering shared stock in whole kcal, not whole goods.
pub(super) fn record_shared_food_receipt(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let item = rules
        .goods
        .get(good)
        .ok_or_else(|| missing_data("food.receipt".into(), "unknown good"))?;
    let amount = item
        .kcal
        .checked_mul(units)
        .ok_or_else(|| missing_data("food.receipt".into(), "kcal overflow"))?;
    record_shared_food_kcal(pops, buildings, building_index, amount)
}

pub(super) fn record_shared_food_kcal(
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
    amount: u64,
) -> Result<(), DataError> {
    if amount == 0 {
        return Ok(());
    }
    let shares = resolve_owner_shares_for(pops, buildings, building_index)?;
    if !shares.iter().any(|share| *share > 0) {
        return Ok(());
    }
    let portions = largest_remainder(amount, &shares)
        .map_err(|error| missing_data("food.receipt".into(), error))?;
    let mut histories: Vec<_> = pops
        .iter()
        .map(|pop| pop.consumption.food_history.clone())
        .collect();
    for (history, kcal) in histories.iter_mut().zip(portions) {
        if !history.receive(kcal) {
            return Err(missing_data("food.receipt".into(), "history overflow"));
        }
    }
    for (pop, history) in pops.iter_mut().zip(histories) {
        pop.consumption.food_history = history;
    }
    Ok(())
}

pub(super) fn record_shared_food_payment(
    rules: &Rules,
    pops: &mut [PopState],
    owners: &[u64],
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let kcal = rules.goods[good]
        .kcal
        .checked_mul(units)
        .ok_or_else(|| missing_data("food.payment".into(), "kcal overflow"))?;
    let portions = largest_remainder(kcal, owners)
        .map_err(|error| missing_data("food.payment".into(), error))?;
    let mut histories: Vec<_> = pops
        .iter()
        .map(|pop| pop.consumption.food_out_history.clone())
        .collect();
    for (history, amount) in histories.iter_mut().zip(portions) {
        if !history.receive(amount) {
            return Err(missing_data("food.payment".into(), "history overflow"));
        }
    }
    for (pop, history) in pops.iter_mut().zip(histories) {
        pop.consumption.food_out_history = history;
    }
    Ok(())
}

// Apply a single claim class to output then stock, in goods order.
#[expect(
    clippy::too_many_arguments,
    reason = "Settlement updates each creditor, both sources and overflow together."
)]
#[cfg(test)]
pub(super) fn settle_claim_class(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    output: &mut [u64],
    claims: &mut [u64],
    allow_stock: bool,
    building_index: usize,
    overflow: &mut PendingOverflow,
) -> Result<(), DataError> {
    let owners = vec![0; claims.len()];
    let mut output_lots = food_credit::output_lots(rules, None, output, None)?;
    settle_claim_class_with_locks(
        rules,
        prices,
        pops,
        building,
        output,
        claims,
        allow_stock,
        building_index,
        overflow,
        &contracts::PlaceEstateLocks::default(),
        &owners,
        &mut output_lots,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Payday settles one claim class against its output and unlocked stock."
)]
#[cfg(test)]
pub(super) fn settle_claim_class_with_locks(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    output: &mut [u64],
    claims: &mut [u64],
    allow_stock: bool,
    building_index: usize,
    overflow: &mut PendingOverflow,
    locks: &contracts::PlaceEstateLocks,
    owners: &[u64],
    output_lots: &mut [std::collections::VecDeque<food_credit::CreditLot>],
) -> Result<(), DataError> {
    let mut wages = vec![0; rules.goods.len()];
    settle_claim_class_traced(
        rules,
        prices,
        pops,
        building,
        output,
        claims,
        allow_stock,
        building_index,
        overflow,
        locks,
        owners,
        output_lots,
        &mut wages,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Payday settles the claim and its stock movements together."
)]
#[expect(
    clippy::too_many_lines,
    reason = "This operation validates or settles its related holdings together. "
)]
pub(super) fn settle_claim_class_traced(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    output: &mut [u64],
    claims: &mut [u64],
    allow_stock: bool,
    building_index: usize,
    overflow: &mut PendingOverflow,
    locks: &contracts::PlaceEstateLocks,
    owners: &[u64],
    output_lots: &mut [std::collections::VecDeque<food_credit::CreditLot>],
    wages: &mut [u64],
) -> Result<(), DataError> {
    // Fresh clip remains a virtual output until it has paid wages. Existing
    // month-make is already in stock; creditors use it before old stock and
    // owners may use it, but may never take old stock.
    for source in 0..=if allow_stock { 2 } else { 1 } {
        for (good, output_units) in output.iter_mut().enumerate() {
            if rules
                .herd_species
                .iter()
                .any(|species| species.animal == rules.goods[good].id)
            {
                continue;
            }
            let id = u32::try_from(good)
                .map_err(|_| missing_data("wages.estate".into(), "good index overflow"))?;
            let split = locks
                .building_good_split(building_index, id)
                .ok_or_else(|| missing_data("wages.estate".into(), "invalid building lock"))?;
            let available = if source == 0 {
                *output_units
            } else {
                let physical = building
                    .storehouse_accounts
                    .as_ref()
                    .map_or(building.stock[good], |accounts| accounts.communal[good]);
                let made = building.monthly_make.get(&id).copied().unwrap_or(0);
                if source == 1 {
                    made.checked_sub(split.made)
                } else {
                    physical
                        .checked_sub(made)
                        .and_then(|old| old.checked_sub(split.old))
                }
                .ok_or_else(|| missing_data("wages.estate".into(), "invalid building lock"))?
            };
            let price = *prices
                .get(good)
                .ok_or_else(|| missing_data("wages.prices".into(), "missing price"))?;
            let allocations = wages::allocate_claims(claims, price, available);
            let mut contributions = Vec::new();
            let mut source_remaining = building
                .storehouse_accounts
                .as_ref()
                .map_or(building.stock[good], |accounts| accounts.communal[good]);
            let mut spent = 0_u64;
            let mut taken_home = 0_u64;
            for (pop, units) in allocations.into_iter().enumerate() {
                if units == 0 {
                    continue;
                }
                spent = spent
                    .checked_add(units)
                    .ok_or_else(|| missing_data("wages.delivery".into(), "units overflow"))?;
                claims[pop] -= units * price;
                let mut lots =
                    if source == 0 {
                        food_credit::take_lots(&mut output_lots[good], units).ok_or_else(|| {
                            missing_data("food.credit".into(), "output lots underflow")
                        })?
                    } else {
                        let kcal = units.checked_mul(rules.goods[good].kcal).ok_or_else(|| {
                            missing_data("food.credit".into(), "stock credit overflow")
                        })?;
                        vec![food_credit::CreditLot::new(units, kcal).ok_or_else(|| {
                            missing_data("food.credit".into(), "invalid stock lot")
                        })?]
                    };
                if source != 0 {
                    let mut age = spoilage::Ages::default();
                    let ages = if building.storehouse_accounts.is_some() {
                        &mut building.recipe_state.communal_spoilage
                    } else {
                        &mut building.recipe_state.stock_spoilage
                    };
                    ages.transfer(&mut age, id, source_remaining, units, 0, 1)
                        .ok_or_else(|| {
                            missing_data("wages.spoilage".into(), "invalid stock age")
                        })?;
                    source_remaining = source_remaining.checked_sub(units).ok_or_else(|| {
                        missing_data("wages.spoilage".into(), "stock age underflow")
                    })?;
                    lots[0].spoilage_age = age.get(id);
                }
                for mut lot in lots {
                    let before = pops[pop].stock[good];
                    let rest = receive_pop(rules, &mut pops[pop], good, lot.units)?;
                    let accepted = lot.units - rest;
                    taken_home = taken_home
                        .checked_add(accepted)
                        .ok_or_else(|| missing_data("wages.delivery".into(), "units overflow"))?;
                    let mut age = spoilage::Ages::default();
                    age.set(id, lot.spoilage_age);
                    age.transfer(
                        &mut pops[pop].consumption.stock_spoilage,
                        id,
                        lot.units,
                        accepted,
                        before,
                        1,
                    )
                    .ok_or_else(|| missing_data("wages.spoilage".into(), "invalid worker age"))?;
                    let accepted_kcal = take_food_credit(&mut lot, accepted)?;
                    if source == 0 || allow_stock {
                        record_food_kcal(&mut pops[pop], accepted_kcal)?;
                    }
                    if rest > 0 {
                        lot.owner_move = (source != 0 && !allow_stock).then_some(price);
                        contributions.push((Some(pop), lot));
                    }
                }
            }
            if source == 0 {
                *output_units -= spent;
            } else {
                if allow_stock {
                    record_shared_food_payment(rules, pops, owners, good, spent)?;
                }
                daily_production::debit_building(
                    building,
                    good,
                    spent,
                    split,
                    if source == 1 {
                        daily_production::DrawSource::Owner
                    } else {
                        daily_production::DrawSource::Ordinary
                    },
                )
                .ok_or_else(|| missing_data("wages.delivery".into(), "invalid building stock"))?;
            }
            if allow_stock {
                workshop_earnings::income(rules, building, good, spent, price)?;
            } else {
                workshop_earnings::taken_home(rules, building, good, taken_home, price)?;
            }
            wages[good] = wages[good]
                .checked_add(spent)
                .ok_or_else(|| missing_data("ledger.wages".into(), "wage total overflow"))?;
            if !contributions.is_empty() {
                overflow.push((building_index, good, contributions));
            }
        }
    }
    Ok(())
}
