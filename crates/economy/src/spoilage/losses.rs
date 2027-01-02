//! Daily place and travelling spoilage and reconciliation of claims.

use super::{
    PlaceLoss, StoreHolding, daily_loss, eaten_early::night_loss, effective_rate,
    forecast_survivors, multiplier, spoil_pantry, spoil_pop, stock_loss_order,
};

/// Apply a place's spoilage pass and reconcile its estate and repair claims.
///
/// # Errors
/// Returns an error for inconsistent stock, ages or claims.
#[expect(
    clippy::too_many_lines,
    reason = "The pass preserves account, estate, old/make and repair backing in one ordered step."
)]
pub fn spoil_place_with_caps(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    contracts: &mut crate::contracts::ContractBook,
    caps: &impl crate::ReceiptCaps,
) -> Result<PlaceLoss, crate::DataError> {
    use crate::daily_ledger::{SpoilageEntry, SpoilageHolding};
    use crate::state_records::HoldSplit;
    let place_id = place.id.clone();
    let fail = || {
        crate::missing_data(
            format!("places.{place_id}.spoilage"),
            "invalid loss, account or estate backing",
        )
    };
    let mut result = PlaceLoss {
        measured: vec![0; rules.goods.len()],
        pop_pantries: Vec::new(),
        building_pantries: Vec::new(),
        stores: Vec::new(),
        travelling: Vec::new(),
    };
    for (slot, pop) in place.pops.iter_mut().enumerate() {
        for loss in spoil_pop(rules, pop)? {
            let good = usize::try_from(loss.good).map_err(|_| fail())?;
            result.measured[good] = result.measured[good]
                .checked_add(loss.stock_units)
                .ok_or_else(fail)?;
            if loss.stock_units != 0 {
                result
                    .stores
                    .push((StoreHolding::Pop(slot), loss.good, loss.stock_units));
                contracts.reconcile_personal_spoilage(
                    &place.id,
                    pop.id,
                    loss.good,
                    pop.stock[good],
                );
            }
            if loss.pantry_kcal != 0 {
                result
                    .pop_pantries
                    .push((slot, loss.good, loss.pantry_kcal));
            }
        }
    }
    for slot in 0..place.buildings.len() {
        let locks =
            crate::contracts::PlaceEstateLocks::before_parts(place, contracts).ok_or_else(fail)?;
        let building = &mut place.buildings[slot];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(fail)?;
        if building.stock.len() != rules.goods.len() {
            return Err(fail());
        }
        if (building.storehouse_accounts.is_some()
            && building.fee_pending.len() != rules.goods.len())
            || !building
                .recipe_state
                .fee_spoilage
                .valid_for(&building.fee_pending)
            || (building.storehouse_accounts.is_none()
                && !building.recipe_state.fee_spoilage.is_empty())
        {
            return Err(fail());
        }
        if let Some(accounts) = &building.storehouse_accounts {
            if accounts.communal.len() != rules.goods.len()
                || accounts.pops.len() != place.pops.len()
                || accounts
                    .pops
                    .iter()
                    .any(|account| account.len() != rules.goods.len())
                || !building
                    .recipe_state
                    .communal_spoilage
                    .valid_for(&accounts.communal)
                || !building.recipe_state.stock_spoilage.is_empty()
                || building
                    .recipe_state
                    .account_spoilage
                    .iter()
                    .any(|(&slot, ages)| {
                        usize::try_from(slot)
                            .ok()
                            .and_then(|index| accounts.pops.get(index))
                            .is_none_or(|stock| ages.is_empty() || !ages.valid_for(stock))
                    })
            {
                return Err(fail());
            }
        } else if !building
            .recipe_state
            .stock_spoilage
            .valid_for(&building.stock)
            || !building.recipe_state.communal_spoilage.is_empty()
            || !building.recipe_state.account_spoilage.is_empty()
        {
            return Err(fail());
        }
        // What was eaten early counts for this pass alone.
        let eaten_early = std::mem::take(&mut building.recipe_state.eaten_early);
        for (index, good) in rules.goods.iter().enumerate() {
            let key = u32::try_from(index).map_err(|_| fail())?;
            let building_key = u32::try_from(slot).map_err(|_| fail())?;
            let factor = multiplier(&definition.spoil_pm, good).map_err(|_| fail())?;
            let rate = effective_rate(good.spoil_ppm, factor, building.condition.value)
                .ok_or_else(fail)?;
            if building.storehouse_accounts.is_some() {
                let (loss, age) = daily_loss(
                    building.fee_pending[index],
                    building.recipe_state.fee_spoilage.get(key),
                    rate,
                )
                .ok_or_else(fail)?;
                building.recipe_state.fee_spoilage.set(key, age);
                if loss != 0 {
                    building.fee_pending[index] -= loss;
                    result.travelling.push(SpoilageEntry {
                        holding: SpoilageHolding::FeePending(slot),
                        good: key,
                        amount: loss,
                        fraction: None,
                    });
                }
            }
            let physical = building
                .storehouse_accounts
                .as_ref()
                .map_or(building.stock[index], |a| a.communal[index]);
            let age = if building.storehouse_accounts.is_some() {
                building.recipe_state.communal_spoilage.get(key)
            } else {
                building.recipe_state.stock_spoilage.get(key)
            };
            let early = eaten_early.get(key);
            let stack = crate::open_stack(rules, building, index, early.units, caps)?;
            let night = night_loss(physical, stack, age, rate, early).ok_or_else(fail)?;
            let loss = night.lost;
            if building.storehouse_accounts.is_some() {
                building.recipe_state.communal_spoilage.set(key, night.age);
            } else {
                building.recipe_state.stock_spoilage.set(key, night.age);
            }
            // The workers' part loses its share of the whole loss, though all of that was eaten.
            if night.reckoned != 0 {
                let holding = if building.storehouse_accounts.is_some() {
                    StoreHolding::Communal(slot)
                } else {
                    StoreHolding::Building(slot)
                };
                if loss != 0 {
                    result.stores.push((holding, key, loss));
                }
                let all = locks.building_good_split(slot, key).ok_or_else(fail)?;
                let earmarked = locks.repair_good_split(slot, key);
                let locked = HoldSplit {
                    old: all.old.checked_sub(earmarked.old).ok_or_else(fail)?,
                    made: all.made.checked_sub(earmarked.made).ok_or_else(fail)?,
                };
                let made = building.monthly_make.get(&key).copied().unwrap_or(0);
                let after =
                    stock_loss_order(physical, made, locked, earmarked, loss).ok_or_else(fail)?;
                let lost_locked_make = crate::ledger_ops::reconcile_good_locks(
                    contracts,
                    &place.id,
                    building_key,
                    key,
                    after.locked_survivors,
                )
                .map_err(|_| fail())?;
                let remaining_make = after
                    .remaining_make
                    .checked_sub(lost_locked_make)
                    .ok_or_else(fail)?;
                if remaining_make == 0 {
                    building.monthly_make.remove(&key);
                } else {
                    building.monthly_make.insert(key, remaining_make);
                }
                if let Some(lot) = building
                    .condition
                    .repair_reserve
                    .get_mut(&crate::building_condition::RepairSource::Building)
                    .and_then(|goods| goods.get_mut(&key))
                {
                    lot.earmarked_units = after
                        .earmarked
                        .old
                        .checked_add(after.earmarked.made)
                        .ok_or_else(fail)?;
                    let backing = lot
                        .earmarked_units
                        .checked_mul(1_000)
                        .and_then(|n| n.checked_add(lot.pantry_milli))
                        .ok_or_else(fail)?;
                    lot.reserved_milli = lot.reserved_milli.min(backing);
                }
                let held = after
                    .locked_survivors
                    .checked_add(after.earmarked.old)
                    .and_then(|held| held.checked_add(after.earmarked.made))
                    .ok_or_else(fail)?;
                let free = physical
                    .checked_sub(loss)
                    .and_then(|left| left.checked_sub(held))
                    .ok_or_else(fail)?;
                building
                    .workers_part
                    .spoil(key, night.whole, night.reckoned, free)
                    .ok_or_else(fail)?;
                building.stock[index] = building.stock[index].checked_sub(loss).ok_or_else(fail)?;
                if let Some(accounts) = &mut building.storehouse_accounts {
                    accounts.communal[index] = accounts.communal[index]
                        .checked_sub(loss)
                        .ok_or_else(fail)?;
                }
                result.measured[index] =
                    result.measured[index].checked_add(loss).ok_or_else(fail)?;
            }
            if let Some(accounts) = &mut building.storehouse_accounts {
                for (pop_slot, account) in accounts.pops.iter_mut().enumerate() {
                    let account_key = u32::try_from(pop_slot).map_err(|_| fail())?;
                    let age = building
                        .recipe_state
                        .account_spoilage
                        .get(&account_key)
                        .map_or(0, |ages| ages.get(key));
                    let (loss, new_age) = daily_loss(account[index], age, rate).ok_or_else(fail)?;
                    if new_age != 0 {
                        building
                            .recipe_state
                            .account_spoilage
                            .entry(account_key)
                            .or_default()
                            .set(key, new_age);
                    } else if let Some(ages) =
                        building.recipe_state.account_spoilage.get_mut(&account_key)
                    {
                        ages.set(key, 0);
                        if ages.is_empty() {
                            building.recipe_state.account_spoilage.remove(&account_key);
                        }
                    }
                    if loss != 0 {
                        result.stores.push((
                            StoreHolding::Account {
                                building: slot,
                                pop: pop_slot,
                            },
                            key,
                            loss,
                        ));
                        account[index] = account[index].checked_sub(loss).ok_or_else(fail)?;
                        building.stock[index] =
                            building.stock[index].checked_sub(loss).ok_or_else(fail)?;
                        let pop = place.pops.get(pop_slot).ok_or_else(fail)?.id;
                        contracts.reconcile_account_spoilage(
                            &place.id,
                            pop,
                            building_key,
                            key,
                            account[index],
                        );
                        result.measured[index] =
                            result.measured[index].checked_add(loss).ok_or_else(fail)?;
                    }
                }
            }
        }
        let condition = building.condition.value;
        let rate = |good: usize| {
            let good = rules.goods.get(good).ok_or_else(fail)?;
            let factor = multiplier(&definition.spoil_pm, good).map_err(|_| fail())?;
            effective_rate(good.spoil_ppm, factor, condition).ok_or_else(fail)
        };
        crate::stored_feed::spoil_all(&mut building.recipe_state.open_feed, rate)?;
        for loss in spoil_pantry(rules, definition, building)? {
            result.building_pantries.push((slot, loss));
        }
    }
    for job in &mut place.trade.jobs {
        let mut ages = place
            .trade
            .job_spoilage
            .remove(&job.number)
            .unwrap_or_default();
        if job.stock.len() != rules.goods.len() || !ages.valid_for(&job.stock) {
            return Err(fail());
        }
        // Materials being worked into a vehicle do not spoil: a started build must keep all it needs.
        if job.hands.is_none() {
            for (index, good) in rules.goods.iter().enumerate() {
                let key = u32::try_from(index).map_err(|_| fail())?;
                let (loss, age) =
                    daily_loss(job.stock[index], ages.get(key), good.spoil_ppm).ok_or_else(fail)?;
                job.stock[index] -= loss;
                ages.set(key, age);
                if loss != 0 {
                    result.travelling.push(SpoilageEntry {
                        holding: SpoilageHolding::Job(job.number),
                        good: key,
                        amount: loss,
                        fraction: None,
                    });
                }
            }
        }
        if !ages.is_empty() {
            place.trade.job_spoilage.insert(job.number, ages);
        }
    }
    for trip in &mut place.trade.expeditions {
        result.travelling.extend(spoil_expedition(rules, trip)?);
    }
    Ok(result)
}

/// Advance the isolated expedition holdings by one daily spoilage step.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn spoil_expedition(
    rules: &crate::Rules,
    trip: &mut crate::trade_data::expedition::Expedition,
) -> Result<Vec<crate::daily_ledger::SpoilageEntry>, crate::DataError> {
    use crate::daily_ledger::{SpoilageEntry, SpoilageHolding};
    let fail = || {
        crate::missing_data(
            "spoilage.expedition".into(),
            "invalid expedition stock or age",
        )
    };
    let mut entries = Vec::new();
    if trip.cargo.len() != rules.goods.len()
        || trip.received_live.len() != rules.goods.len()
        || !trip.cargo_spoilage.valid_for(&trip.cargo)
        || !trip.received_spoilage.valid_for(&trip.received_live)
    {
        return Err(fail());
    }
    for (index, good) in rules.goods.iter().enumerate() {
        let key = u32::try_from(index).map_err(|_| fail())?;
        let (surviving, age) = forecast_survivors(
            trip.cargo[index],
            trip.cargo_spoilage.get(key),
            good.spoil_ppm,
            1,
        )
        .ok_or_else(fail)?;
        let loss = trip.cargo[index] - surviving;
        trip.cargo[index] = surviving;
        trip.cargo_spoilage.set(key, age);
        if loss != 0 {
            entries.push(SpoilageEntry {
                holding: SpoilageHolding::Cargo(trip.number),
                good: key,
                amount: loss,
                fraction: None,
            });
        }
        let (loss, age) = daily_loss(
            trip.received_live[index],
            trip.received_spoilage.get(key),
            good.spoil_ppm,
        )
        .ok_or_else(fail)?;
        trip.received_live[index] -= loss;
        trip.received_spoilage.set(key, age);
        if loss != 0 {
            entries.push(SpoilageEntry {
                holding: SpoilageHolding::PurchasedCargo(trip.number),
                good: key,
                amount: loss,
                fraction: None,
            });
        }
    }
    let (supplies, pantry) = trip
        .food
        .spoil(rules, &mut trip.supplies)
        .ok_or_else(fail)?;
    for (index, (supplies, pantry)) in supplies.into_iter().zip(pantry).enumerate() {
        let good = u32::try_from(index).map_err(|_| fail())?;
        for (holding, amount) in [
            (SpoilageHolding::Supplies(trip.number), supplies),
            (SpoilageHolding::ExpeditionPantry(trip.number), pantry),
        ] {
            if amount != 0 {
                entries.push(SpoilageEntry {
                    holding,
                    good,
                    amount,
                    fraction: None,
                });
            }
        }
    }

    trip.refresh_food_pace(rules)?;
    Ok(entries)
}
