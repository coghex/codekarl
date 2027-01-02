//! Storehouse payments.

use super::{
    BTreeMap, BuildingState, CounterBuckets, DataError, EconomyState, GoodsMovements,
    IndexedParallelIterator, IntoParallelRefMutIterator, ParallelIterator, PlaceProductionLedger,
    PopState, ProductionLedger, Rules, WAGE_HISTORY_MONTHS, building_job_pools, contracts,
    daily_production, food_credit, food_plan::AlmsDay, largest_remainder, missing_data,
    receive_pop, record_stock_change, settle_overflow_credited, spoilage, staffed_job_days,
    storehouse_physical_stock_checked, sum_world_stock, total_stored_goods, value_at_price, wages,
};

/// Pays one fee out of a pop's goods.
///
/// # Errors
/// Returns an error for stock that does not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "The local prices and month index belong to the atomic fee accounting step."
)]
#[cfg(any(test, feature = "test-fixtures"))]
pub fn pay_storehouse_fee(
    rules: &Rules,
    place_id: &str,
    prices_milli: &[u64],
    month_index: usize,
    year: u16,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    pay_storehouse_fee_with_locks(
        rules,
        place_id,
        prices_milli,
        month_index,
        year,
        pops,
        buildings,
        building_index,
        place_counters,
        ledger,
        &contracts::PlaceEstateLocks::default(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "The fee step shares the live state and its estate-lock snapshot."
)]
#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn pay_storehouse_fee_with_locks(
    rules: &Rules,
    place_id: &str,
    prices_milli: &[u64],
    month_index: usize,
    year: u16,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
    locks: &contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    pay_storehouse_fee_traced(
        rules,
        &AlmsDay::Held,
        place_id,
        prices_milli,
        month_index,
        year,
        pops,
        buildings,
        building_index,
        place_counters,
        ledger,
        locks,
    )
    .map(|_| ())
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Fee debits, saved carry and routed payments form one monthly transaction."
)]
fn pay_storehouse_fee_traced(
    rules: &Rules,
    alms: &AlmsDay,
    place_id: &str,
    prices_milli: &[u64],
    month_index: usize,
    year: u16,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
    locks: &contracts::PlaceEstateLocks,
) -> Result<(Vec<u64>, Vec<u64>), DataError> {
    let (fees, worker_weights) = {
        let building = buildings
            .get_mut(building_index)
            .ok_or_else(|| missing_data("storehouse".to_owned(), "storehouse index is missing"))?;
        let accounts = building.storehouse_accounts.as_mut().ok_or_else(|| {
            missing_data("storehouse.accounts".to_owned(), "account table is missing")
        })?;
        if accounts.pops.len() != pops.len()
            || accounts.communal.len() != rules.goods.len()
            || building.fee_carries.len() != accounts.pops.len() + 1
            || building.stock.len() != rules.goods.len()
            || building.employment.len() != pops.len()
            || building.fee_pending.len() != rules.goods.len()
            || building.wage_history.len() != WAGE_HISTORY_MONTHS
            || building.paid_history.len() != WAGE_HISTORY_MONTHS
            || building.paid_years.len() != WAGE_HISTORY_MONTHS
        {
            return Err(missing_data(
                format!("places.{place_id}.buildings.{}.storehouse", building.kind),
                "storehouse accounts, carries, stock and employment dimensions do not match",
            ));
        }
        let mut fees = vec![0_u64; rules.goods.len()];
        for account_index in 0..=accounts.pops.len() {
            let communal = account_index == accounts.pops.len();
            let account = if communal {
                &mut accounts.communal
            } else {
                &mut accounts.pops[account_index]
            };
            if account.len() != rules.goods.len()
                || building.fee_carries[account_index].len() != rules.goods.len()
            {
                return Err(missing_data(
                    "storehouse.accounts".to_owned(),
                    "account good dimensions do not match rules",
                ));
            }
            for good_index in 0..rules.goods.len() {
                let available = if communal {
                    let good = u32::try_from(good_index).map_err(|_| {
                        missing_data("storehouse.fee".into(), "good index overflow")
                    })?;
                    locks.building_available(
                        building_index,
                        contracts::Resource::Good(good),
                        account[good_index],
                    )
                } else {
                    locks.account_available(
                        building_index,
                        account_index,
                        good_index,
                        account[good_index],
                    )
                }
                .ok_or_else(|| missing_data("storehouse.fee".into(), "invalid estate lock"))?;
                let numerator = u128::from(available)
                    .checked_mul(10)
                    .and_then(|value| {
                        value.checked_add(u128::from(
                            building.fee_carries[account_index][good_index],
                        ))
                    })
                    .ok_or_else(|| {
                        missing_data("storehouse.fee".to_owned(), "fee numerator overflow")
                    })?;
                let fee = u64::try_from(numerator / 1000)
                    .map_err(|_| missing_data("storehouse.fee".to_owned(), "fee exceeds u64"))?;
                building.fee_carries[account_index][good_index] =
                    u64::try_from(numerator % 1000).expect("fee remainder fits u64");
                if fee != 0 {
                    let key = u32::try_from(good_index).map_err(|_| {
                        missing_data("storehouse.fee".into(), "good index overflow")
                    })?;
                    let destination = building.fee_pending[good_index]
                        .checked_add(fees[good_index])
                        .ok_or_else(|| {
                            missing_data("storehouse.fee".into(), "fee total overflow")
                        })?;
                    let account_key = u32::try_from(account_index).map_err(|_| {
                        missing_data("storehouse.fee".into(), "account index overflow")
                    })?;
                    let age = if communal {
                        &mut building.recipe_state.communal_spoilage
                    } else {
                        building
                            .recipe_state
                            .account_spoilage
                            .entry(account_key)
                            .or_default()
                    };
                    age.transfer(
                        &mut building.recipe_state.fee_spoilage,
                        key,
                        account[good_index],
                        fee,
                        destination,
                        1,
                    )
                    .ok_or_else(|| {
                        missing_data("storehouse.fee".into(), "invalid fee spoilage age")
                    })?;
                    if !communal && age.is_empty() {
                        building.recipe_state.account_spoilage.remove(&account_key);
                    }
                }
                account[good_index] -= fee;
                fees[good_index] = fees[good_index].checked_add(fee).ok_or_else(|| {
                    missing_data("storehouse.fee".to_owned(), "fee total overflow")
                })?;
            }
        }
        building.stock = storehouse_physical_stock_checked(rules, accounts)?;
        let worker_weights = building
            .employment
            .iter()
            .map(|item| item.workers)
            .collect::<Vec<_>>();
        (fees, worker_weights)
    };
    let debit = fees.clone();
    let loss_before = ledger.lost.clone();
    let mut distributed = vec![0_u64; rules.goods.len()];
    let paid_heads = worker_weights
        .iter()
        .try_fold(0_u128, |sum, workers| sum.checked_add(u128::from(*workers)))
        .ok_or_else(|| {
            missing_data(
                format!("places.{place_id}.buildings.storehouse.wage_history"),
                "paid head count overflow",
            )
        })?;
    if paid_heads > 0 {
        // Value this month's fee only; old pay carries released below are not new fees.
        let wage_value = fees
            .iter()
            .enumerate()
            .try_fold(0_u128, |total, (good_index, fee)| {
                let entry = format!("places.{place_id}.buildings.storehouse.wage_history");
                let price = prices_milli.get(good_index).copied().ok_or_else(|| {
                    missing_data(
                        format!("places.{place_id}.prices_milli"),
                        "saved prices do not match goods",
                    )
                })?;
                let value = value_at_price(u128::from(*fee), price)
                    .map_err(|problem| missing_data(entry.clone(), problem))?;
                total
                    .checked_add(value)
                    .ok_or_else(|| missing_data(entry, "payday fee value overflow"))
            })?;
        let posted = u64::try_from(wage_value / paid_heads).map_err(|_| {
            missing_data(
                format!("places.{place_id}.buildings.storehouse.wage_history"),
                "posted payday fee exceeds u64",
            )
        })?;
        buildings[building_index].wage_history[month_index] = posted;
        buildings[building_index].paid_history[month_index] =
            u64::try_from(paid_heads).unwrap_or(u64::MAX);
        buildings[building_index].paid_years[month_index] = year;
    }
    for (good_index, fee) in fees.into_iter().enumerate() {
        let carried = buildings[building_index].fee_pending[good_index];
        let fee = fee
            .checked_add(carried)
            .ok_or_else(|| missing_data("storehouse.fee".to_owned(), "carried fee overflow"))?;
        if worker_weights.iter().all(|count| *count == 0) {
            buildings[building_index].fee_pending[good_index] = fee;
            continue;
        }
        distributed[good_index] = fee;
        buildings[building_index].fee_pending[good_index] = 0;
        let shares = largest_remainder(fee, &worker_weights)
            .map_err(|problem| missing_data("storehouse.fee.distribution".to_owned(), problem))?;
        let mut overflow = Vec::new();
        let key = u32::try_from(good_index)
            .map_err(|_| missing_data("storehouse.fee".into(), "good index overflow"))?;
        let mut remaining = fee;
        for (pop_index, share) in shares.into_iter().enumerate() {
            if share == 0 {
                continue;
            }
            let mut packet = spoilage::Ages::default();
            buildings[building_index]
                .recipe_state
                .fee_spoilage
                .transfer(&mut packet, key, remaining, share, 0, 1)
                .ok_or_else(|| missing_data("storehouse.fee".into(), "invalid fee spoilage age"))?;
            remaining -= share;
            let pop = pops.get_mut(pop_index).ok_or_else(|| {
                missing_data("storehouse.fee.worker".to_owned(), "worker pop is missing")
            })?;
            let before = pop.stock[good_index];
            let unpaid = receive_pop(rules, pop, good_index, share)?;
            packet
                .transfer(
                    &mut pop.consumption.stock_spoilage,
                    key,
                    share,
                    share - unpaid,
                    before,
                    1,
                )
                .ok_or_else(|| {
                    missing_data("storehouse.fee".into(), "invalid keeper spoilage age")
                })?;
            if unpaid > 0 {
                let mut lot = food_credit::CreditLot::new(unpaid, 0).expect("nonempty fee lot");
                lot.spoilage_age = packet.get(key);
                overflow.push((Some(pop_index), lot));
            }
        }
        if !overflow.is_empty() {
            settle_overflow_credited(
                rules,
                alms,
                &crate::LiveCaps,
                pops,
                buildings,
                building_index,
                good_index,
                &overflow,
                place_counters,
                ledger,
                false,
            )?;
        }
    }
    for good in 0..rules.goods.len() {
        let lost = ledger.lost[good]
            .checked_sub(loss_before[good])
            .ok_or_else(|| missing_data("ledger.fee".into(), "fee loss decreased"))?;
        distributed[good] = distributed[good]
            .checked_sub(lost)
            .ok_or_else(|| missing_data("ledger.fee".into(), "fee loss exceeds distribution"))?;
    }
    Ok((debit, distributed))
}

type StorageWorkedDays<'a> = (usize, &'a BTreeMap<(u32, u32, String), u64>);

/// Keeper wages owed by each owner pop to each keeper pop, in thousandths of value.
/// A pop's own share of its keeper earnings is omitted.
///
/// # Errors
/// Rejects inconsistent ownership or employment dimensions and overflowing amounts.
pub fn storage_keeper_claims(
    rules: &Rules,
    building: &BuildingState,
    owners: &[u64],
    away: &[u64],
    days: u64,
) -> Result<Vec<Vec<u64>>, DataError> {
    storage_keeper_claims_with_days(rules, building, owners, away, days, None)
}

/// What each owner of a storehouse owes each of its keepers for the month, by owner and keeper. `worked` gives the days worked, where they are
/// recorded.
///
/// # Errors
/// Returns an error if owners, keepers or absences do not fit together.
pub fn storage_keeper_claims_with_days(
    rules: &Rules,
    building: &BuildingState,
    owners: &[u64],
    away: &[u64],
    days: u64,
    worked: Option<StorageWorkedDays<'_>>,
) -> Result<Vec<Vec<u64>>, DataError> {
    if building.storage.is_none()
        || owners.len() != building.employment.len()
        || (!away.is_empty() && away.len() != owners.len())
    {
        return Err(missing_data(
            "wages.storage".into(),
            "invalid keeper claim dimensions",
        ));
    }
    let mut claims = vec![vec![0; owners.len()]; owners.len()];
    if owners.iter().all(|share| *share == 0) {
        return Ok(claims);
    }
    if owners
        .iter()
        .try_fold(0_u64, |sum, share| sum.checked_add(*share))
        != Some(1000)
    {
        return Err(missing_data(
            "wages.storage".into(),
            "owner shares do not total 1000",
        ));
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("wages.storage".into(), "missing storage definition"))?;
    let pools = building_job_pools(definition, building)?;
    for (keeper, employment) in building.employment.iter().enumerate() {
        let staffed = staffed_job_days(
            &pools,
            employment,
            days,
            away.get(keeper).copied().unwrap_or(0),
        )?;
        let jobs = pools
            .iter()
            .zip(staffed)
            .map(|(pool, staffed)| {
                (
                    building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
                    staffed,
                )
            })
            .collect::<Vec<_>>();
        let earned = worked
            .map_or_else(
                || wages::monthly_earnings(&jobs, days),
                |(index, worked)| {
                    daily_production::worked_pay(worked, &building.wage_offers, index, keeper, days)
                },
            )
            .ok_or_else(|| missing_data("wages.storage".into(), "invalid keeper earnings"))?;
        let shares = largest_remainder(earned, owners)
            .map_err(|error| missing_data("wages.storage".into(), error))?;
        for (owner, amount) in shares.into_iter().enumerate() {
            if owner != keeper {
                claims[owner][keeper] = amount;
            }
        }
    }
    Ok(claims)
}

/// Charges the month's fee for what the pops keep in the place's storehouses.
///
/// # Errors
/// Returns an error for accounts that do not fit the place.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn charge_storehouse_fees(
    rules: &Rules,
    state: &mut EconomyState,
    month_index: usize,
    year: u16,
    ledger: &mut ProductionLedger,
) -> Result<(), DataError> {
    charge_storehouse_fees_traced(rules, state, month_index, year, ledger).map(|_| ())
}

/// Charge the month's fees of storehouses, and note the goods that change hands.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
pub fn charge_storehouse_fees_traced(
    rules: &Rules,
    state: &mut EconomyState,
    month_index: usize,
    year: u16,
    ledger: &mut ProductionLedger,
) -> Result<GoodsMovements, DataError> {
    if ledger.places.len() != state.places.len() {
        return Err(missing_data(
            "ledger.places".to_owned(),
            "place dimensions do not match the economy state",
        ));
    }
    let mut flows = vec![
        (
            vec![0_u64; rules.goods.len()],
            vec![0_u64; rules.goods.len()]
        );
        state.places.len()
    ];
    let contracts = &state.contracts;
    let results: Vec<Result<_, DataError>> = state
        .places
        .par_iter_mut()
        .zip(ledger.places.par_iter_mut())
        .map(|(place, place_ledger)| {
            let mut flow = (
                vec![0_u64; rules.goods.len()],
                vec![0_u64; rules.goods.len()],
            );
            let locks = contracts::PlaceEstateLocks::snapshot(place, contracts)
                .ok_or_else(|| missing_data("storehouse.fee".into(), "invalid estate locks"))?;
            if place_ledger.place_id != place.id {
                return Err(missing_data(
                    "ledger.places".to_owned(),
                    "place order does not match the economy state",
                ));
            }
            let stock_before_fees = total_stored_goods(rules, place)?;
            for building_index in 0..place.buildings.len() {
                if place.buildings[building_index]
                    .storehouse_accounts
                    .is_some()
                {
                    let (paid, received) = pay_storehouse_fee_traced(
                        rules,
                        &crate::food_plan::alms::alms_day_of(rules, place)?,
                        &place.id,
                        &place.prices_milli,
                        month_index,
                        year,
                        &mut place.pops,
                        &mut place.buildings,
                        building_index,
                        &mut place.counters,
                        place_ledger,
                        &locks,
                    )?;
                    for good in 0..rules.goods.len() {
                        flow.0[good] = flow.0[good].checked_add(paid[good]).ok_or_else(|| {
                            missing_data("ledger.fee".into(), "fee debit overflow")
                        })?;
                        flow.1[good] =
                            flow.1[good].checked_add(received[good]).ok_or_else(|| {
                                missing_data("ledger.fee".into(), "fee receipt overflow")
                            })?;
                    }
                }
            }
            let stock_after_fees = total_stored_goods(rules, place)?;
            record_stock_change(place_ledger, &stock_before_fees, &stock_after_fees, "fee")?;
            place_ledger.unpaid_wages.fill(0);
            for building in &place.buildings {
                if building.fee_pending.len() != rules.goods.len() {
                    return Err(missing_data(
                        format!(
                            "places.{}.buildings.{}.fee_pending",
                            place.id, building.kind
                        ),
                        "saved payday dimensions do not match goods",
                    ));
                }
                for (total, unpaid) in place_ledger
                    .unpaid_wages
                    .iter_mut()
                    .zip(&building.fee_pending)
                {
                    *total = total.checked_add(*unpaid).ok_or_else(|| {
                        missing_data("ledger.unpaid_wages".to_owned(), "unpaid total overflow")
                    })?;
                }
            }
            Ok(flow)
        })
        .collect();
    for (index, result) in results.into_iter().enumerate() {
        flows[index] = result?;
    }
    sum_world_stock(ledger)?;
    ledger.lost.fill(0);
    ledger.stock_after.fill(0);
    ledger.unpaid_wages.fill(0);
    for place in &ledger.places {
        for (total, part) in ledger.lost.iter_mut().zip(&place.lost) {
            *total = total
                .checked_add(*part)
                .ok_or_else(|| missing_data("ledger.loss".to_owned(), "loss total overflow"))?;
        }
        for (total, part) in ledger.stock_after.iter_mut().zip(&place.stock_after) {
            *total = total
                .checked_add(*part)
                .ok_or_else(|| missing_data("ledger.stock".to_owned(), "stock total overflow"))?;
        }
        for (total, part) in ledger.unpaid_wages.iter_mut().zip(&place.unpaid_wages) {
            *total = total.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.unpaid_wages".to_owned(), "unpaid total overflow")
            })?;
        }
    }
    Ok(flows)
}
