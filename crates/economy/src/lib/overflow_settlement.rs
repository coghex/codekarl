//! Overflow settlement.

use super::{
    BuildingState, CounterBuckets, DataError, PlaceProductionLedger, PopState, Rules,
    add_counter_units, alms_order, daily_production, food_credit,
    fuel::{Homes, SurplusDay, is_home_fuel},
    missing_data, receive_building, receive_pop, receive_storehouse_at, record_food_kcal,
    record_shared_food_kcal, record_shared_food_payment, resolve_owner_shares_for,
    route_pop_surplus_aged, spoilage, take_food_credit, workshop_earnings,
};

/// Put into a home's store what it takes of `offered` units out of the `left` that a building could not keep, with their age, and
/// return how many it took.
fn give_to_home(
    rules: &Rules,
    pop: &mut PopState,
    good: usize,
    (offered, left): (u64, u64),
    age: &mut spoilage::Ages,
) -> Result<u64, DataError> {
    let key = u32::try_from(good)
        .map_err(|_| missing_data("spoilage.route".into(), "good index overflow"))?;
    let before = pop.stock[good];
    let taken = offered - receive_pop(rules, pop, good, offered)?;
    age.transfer(
        &mut pop.consumption.stock_spoilage,
        key,
        left,
        taken,
        before,
        1,
    )
    .ok_or_else(|| missing_data("spoilage.route".into(), "invalid alms receipt age"))?;
    Ok(taken)
}

#[expect(
    clippy::too_many_arguments,
    reason = "The overflow route updates the source, receipts, counters and returned ledger atomically."
)]
pub(super) fn settle_overflow(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    source_building: usize,
    good_index: usize,
    contributions: &[(Option<usize>, u64)],
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    settle_overflow_tracked(
        rules,
        pops,
        buildings,
        source_building,
        good_index,
        contributions,
        place_counters,
        ledger,
        false,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Production receipts are recorded during the same overflow routing."
)]
pub(super) fn settle_overflow_tracked(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    source_building: usize,
    good_index: usize,
    contributions: &[(Option<usize>, u64)],
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
    record_food: bool,
) -> Result<(), DataError> {
    let kcal = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("food.receipt".into(), "unknown good"))?
        .kcal;
    let lots = contributions
        .iter()
        .map(|(pop, units)| {
            let total = units
                .checked_mul(kcal)
                .ok_or_else(|| missing_data("food.receipt".into(), "kcal overflow"))?;
            Ok((
                *pop,
                food_credit::CreditLot::new(*units, total)
                    .ok_or_else(|| missing_data("food.receipt".into(), "invalid credit lot"))?,
            ))
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    settle_overflow_credited(
        rules,
        pops,
        buildings,
        source_building,
        good_index,
        &lots,
        place_counters,
        ledger,
        record_food,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Food credit follows every overflow landing."
)]
pub(super) fn settle_overflow_credited(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    source_building: usize,
    good_index: usize,
    contributions: &[(Option<usize>, food_credit::CreditLot)],
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
    record_food: bool,
) -> Result<(), DataError> {
    settle_own_output(
        rules,
        pops,
        buildings,
        source_building,
        good_index,
        contributions,
        place_counters,
        ledger,
        record_food,
        None,
    )
}

/// Settle lots as [`settle_overflow_credited`] does. With a day given, a building's own output of wood, turf or manure that its store
/// cannot take first covers what the homes need, the owners' before the others' (CK-757).
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Food credit follows every overflow landing."
)]
pub(super) fn settle_own_output(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    source_building: usize,
    good_index: usize,
    contributions: &[(Option<usize>, food_credit::CreditLot)],
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
    record_food: bool,
    surplus: Option<&SurplusDay<'_>>,
) -> Result<(), DataError> {
    let storehouse_index = buildings
        .iter()
        .position(|building| building.storehouse_accounts.is_some());
    for (account_pop, initial_lot) in contributions {
        let mut lot = initial_lot.clone();
        let mut remaining = lot.units;
        if let Some(giver) = account_pop {
            let account_before = storehouse_index
                .and_then(|index| buildings[index].storehouse_accounts.as_ref())
                .and_then(|accounts| accounts.pops.get(*giver))
                .and_then(|row| row.get(good_index))
                .copied()
                .unwrap_or(0);
            let stocks_before: Vec<u64> = if record_food {
                pops.iter().map(|pop| pop.stock[good_index]).collect()
            } else {
                Vec::new()
            };
            let shared_before: Vec<u64> = if record_food {
                buildings
                    .iter()
                    .map(|building| {
                        building
                            .storehouse_accounts
                            .as_ref()
                            .map_or(building.stock[good_index], |accounts| {
                                accounts.communal[good_index]
                            })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let key = u32::try_from(good_index)
                .map_err(|_| missing_data("spoilage.route".into(), "good index overflow"))?;
            let mut age = spoilage::Ages::default();
            age.set(key, lot.spoilage_age);
            remaining = route_pop_surplus_aged(
                rules, pops, buildings, *giver, good_index, remaining, &mut age,
            )?;
            let account_after = storehouse_index
                .and_then(|index| buildings[index].storehouse_accounts.as_ref())
                .and_then(|accounts| accounts.pops.get(*giver))
                .and_then(|row| row.get(good_index))
                .copied()
                .unwrap_or(0);
            if record_food {
                let received = account_after
                    .checked_sub(account_before)
                    .ok_or_else(|| missing_data("food.receipt".into(), "account decreased"))?;
                let kcal = take_food_credit(&mut lot, received)?;
                if let Some(price) = lot.owner_move {
                    let personal = pops[*giver].stock[good_index]
                        .checked_sub(stocks_before[*giver])
                        .ok_or_else(|| missing_data("food.receipt".into(), "stock decreased"))?;
                    let left_held = initial_lot
                        .units
                        .checked_sub(received)
                        .and_then(|units| units.checked_sub(personal))
                        .ok_or_else(|| {
                            missing_data("food.payment".into(), "owner receipt exceeds wage")
                        })?;
                    workshop_earnings::taken_home(
                        rules,
                        &mut buildings[source_building],
                        good_index,
                        initial_lot.units - left_held,
                        price,
                    )?;
                    let shares = resolve_owner_shares_for(pops, buildings, source_building)?;
                    record_shared_food_payment(rules, pops, &shares, good_index, left_held)?;
                } else {
                    record_food_kcal(&mut pops[*giver], kcal)?;
                }
            }
            if record_food {
                for (index, before) in shared_before.into_iter().enumerate() {
                    let building = &buildings[index];
                    let after = building
                        .storehouse_accounts
                        .as_ref()
                        .map_or(building.stock[good_index], |accounts| {
                            accounts.communal[good_index]
                        });
                    let received = after.checked_sub(before).ok_or_else(|| {
                        missing_data("food.receipt".into(), "shared stock decreased")
                    })?;
                    let kcal = take_food_credit(&mut lot, received)?;
                    record_shared_food_kcal(pops, buildings, index, kcal)?;
                }
                for (index, (pop, before)) in pops.iter_mut().zip(stocks_before).enumerate() {
                    let received = pop.stock[good_index]
                        .checked_sub(before)
                        .ok_or_else(|| missing_data("food.receipt".into(), "stock decreased"))?;
                    let kcal = take_food_credit(&mut lot, received)?;
                    if lot.owner_move.is_none() || index != *giver {
                        record_food_kcal(pop, kcal)?;
                    }
                }
            }
        } else {
            let key = u32::try_from(good_index)
                .map_err(|_| missing_data("spoilage.route".into(), "good index overflow"))?;
            let mut age = spoilage::Ages::default();
            age.set(key, lot.spoilage_age);
            let offered = remaining;
            {
                let source = buildings.get_mut(source_building).ok_or_else(|| {
                    missing_data("payday.building".to_owned(), "source building is missing")
                })?;
                let before = source
                    .storehouse_accounts
                    .as_ref()
                    .map_or(source.stock[good_index], |accounts| {
                        accounts.communal[good_index]
                    });
                remaining = if lot.own_make {
                    daily_production::receive_own_make(rules, source, good_index, remaining)?
                } else {
                    receive_building(rules, source, good_index, remaining)?
                };
                let target = if source.storehouse_accounts.is_some() {
                    &mut source.recipe_state.communal_spoilage
                } else {
                    &mut source.recipe_state.stock_spoilage
                };
                age.transfer(target, key, offered, offered - remaining, before, 1)
                    .ok_or_else(|| {
                        missing_data("spoilage.route".into(), "invalid building receipt age")
                    })?;
            }
            if record_food && offered != remaining {
                let kcal = take_food_credit(&mut lot, offered - remaining)?;
                record_shared_food_kcal(pops, buildings, source_building, kcal)?;
            }
            if remaining == 0 {
                continue;
            }
            if let Some(day) = surplus
                && lot.own_make
                && is_home_fuel(&rules.goods[good_index])
            {
                let owners = resolve_owner_shares_for(pops, buildings, source_building)?;
                let homes = Homes {
                    pops,
                    stocks: pops.iter().map(|pop| pop.stock.clone()).collect(),
                    owners: &owners,
                };
                let units = (good_index, remaining);
                let shares = day.shares(rules, &buildings[source_building], homes, units, None)?;
                for (pop, share) in pops.iter_mut().zip(shares) {
                    let taken = give_to_home(rules, pop, good_index, (share, remaining), &mut age)?;
                    remaining -= taken;
                    if record_food {
                        record_food_kcal(pop, take_food_credit(&mut lot, taken)?)?;
                    }
                }
                if remaining == 0 {
                    continue;
                }
            }
            let priorities = alms_order(
                rules,
                pops,
                storehouse_index.and_then(|index| buildings.get(index)),
            )?;
            for pop_index in priorities {
                if remaining == 0 {
                    break;
                }
                let pop = pops.get_mut(pop_index).ok_or_else(|| {
                    missing_data("alms.population".to_owned(), "pop index is missing")
                })?;
                let taken = give_to_home(rules, pop, good_index, (remaining, remaining), &mut age)?;
                remaining -= taken;
                if record_food {
                    record_food_kcal(pop, take_food_credit(&mut lot, taken)?)?;
                }
            }
            if remaining == 0 {
                continue;
            }
            if let Some(index) = storehouse_index {
                let offered = remaining;
                let before = buildings[index]
                    .storehouse_accounts
                    .as_ref()
                    .ok_or_else(|| {
                        missing_data("spoilage.route".into(), "missing storehouse account")
                    })?
                    .communal[good_index];
                remaining = receive_storehouse_at(
                    rules,
                    buildings,
                    index,
                    *account_pop,
                    good_index,
                    remaining,
                )?;
                age.transfer(
                    &mut buildings[index].recipe_state.communal_spoilage,
                    key,
                    offered,
                    offered - remaining,
                    before,
                    1,
                )
                .ok_or_else(|| {
                    missing_data("spoilage.route".into(), "invalid storehouse receipt age")
                })?;
                if record_food {
                    let kcal = take_food_credit(&mut lot, offered - remaining)?;
                    record_shared_food_kcal(pops, buildings, index, kcal)?;
                }
            }
            if remaining > 0 && lot.own_make && rules.goods[good_index].stack_spoil_ppm.is_some() {
                // Nobody has room. It stays stacked at its maker, above the limit and outside the month's make (CK-686).
                let source = &mut buildings[source_building];
                if source.storehouse_accounts.is_none() {
                    let before = source.stock[good_index];
                    source.stock[good_index] = before.checked_add(remaining).ok_or_else(|| {
                        missing_data("storage.stack".into(), "stacked stock overflow")
                    })?;
                    age.transfer(
                        &mut source.recipe_state.stock_spoilage,
                        key,
                        remaining,
                        remaining,
                        before,
                        1,
                    )
                    .ok_or_else(|| missing_data("spoilage.route".into(), "invalid stack age"))?;
                    if record_food {
                        let kcal = take_food_credit(&mut lot, remaining)?;
                        record_shared_food_kcal(pops, buildings, source_building, kcal)?;
                    }
                    remaining = 0;
                }
            }
        }
        if remaining > 0 {
            place_counters.current.losses = place_counters
                .current
                .losses
                .checked_add(remaining)
                .ok_or_else(|| {
                    missing_data("counters.losses".to_owned(), "place loss counter overflow")
                })?;
            add_counter_units(
                &mut place_counters.current.lost,
                rules.goods.len(),
                good_index,
                remaining,
                "counters.lost",
            )?;
            if let Some(pop_index) = account_pop {
                let pop = pops.get_mut(*pop_index).ok_or_else(|| {
                    missing_data("payday.source".to_owned(), "source pop index is missing")
                })?;
                pop.counters.current.losses = pop
                    .counters
                    .current
                    .losses
                    .checked_add(remaining)
                    .ok_or_else(|| {
                        missing_data("counters.losses".to_owned(), "pop loss counter overflow")
                    })?;
            }
        }
        ledger.lost[good_index] = ledger.lost[good_index]
            .checked_add(remaining)
            .ok_or_else(|| missing_data("ledger.loss".to_owned(), "loss total overflow"))?;
    }
    Ok(())
}
