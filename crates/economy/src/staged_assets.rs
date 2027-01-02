//! Snapshot and settle assets once per monthly movement pair.

use crate::{DataError, EconomyState, PlaceState, PopState, Rules, missing_data};

fn fail() -> DataError {
    missing_data(
        "movement.assets".into(),
        "invalid snapshot, transfer, or arithmetic",
    )
}

/// A source pop's assets and whole-pop size before its first monthly primary leaves.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// The pop as it was.
    pub pop: PopState,
    remaining: PopState,
    size: u64,
    people_remaining: u64,
    accounts: Vec<Option<Vec<u64>>>,
    accounts_remaining: Vec<Option<Vec<u64>>>,
    claims: Vec<(u64, u64)>,
    claims_remaining: Vec<(u64, u64)>,
}

impl Snapshot {
    /// Capture the source population and its building-held assets.
    ///
    /// # Errors
    /// Rejects a missing or empty source population and arithmetic overflow.
    pub fn capture(place: &PlaceState, pop: usize) -> Result<Self, DataError> {
        let source = place.pops.get(pop).ok_or_else(fail)?;
        let size = source
            .workers
            .checked_add(source.dependents)
            .ok_or_else(fail)?;
        if size == 0 {
            return Err(fail());
        }
        let slot = u32::try_from(pop).map_err(|_| fail())?;
        let accounts: Vec<Option<Vec<u64>>> = place
            .buildings
            .iter()
            .map(|building| {
                building
                    .storehouse_accounts
                    .as_ref()
                    .and_then(|accounts| accounts.pops.get(pop))
                    .cloned()
            })
            .collect();
        let claims: Vec<(u64, u64)> = place
            .buildings
            .iter()
            .map(|building| {
                (
                    building.wage_arrears.get(&slot).copied().unwrap_or(0),
                    building.wage_current.get(&slot).copied().unwrap_or(0),
                )
            })
            .collect();
        Ok(Self {
            pop: source.clone(),
            remaining: source.clone(),
            size,
            people_remaining: size,
            accounts_remaining: accounts.clone(),
            accounts,
            claims_remaining: claims.clone(),
            claims,
        })
    }

    /// The snapshot without its goods, in store and on account, for a caller that settles those itself.
    pub(crate) fn without_goods(mut self) -> Self {
        self.pop.stock.fill(0);
        self.remaining.stock.fill(0);
        let accounts = self.accounts.iter_mut().chain(&mut self.accounts_remaining);
        for account in accounts.flatten() {
            account.fill(0);
        }
        self
    }
}

fn share(amount: u64, remaining: u64, count: u64, size: u64, held: u64, last: bool) -> Option<u64> {
    if size == 0 {
        return None;
    }
    let value = if last {
        remaining
    } else {
        u64::try_from(u128::from(amount) * u128::from(count) / u128::from(size)).ok()?
    };
    Some(value.min(held).min(remaining))
}

/// Settle one pair's share from the original snapshot, capped at the source's live holdings.
/// Returns the whole held goods moved, in rules order.
///
/// # Errors
/// Rejects invalid slots, arithmetic or destination capacity without mutation.
pub fn transfer(
    rules: &Rules,
    economy: &mut EconomyState,
    source: (usize, usize),
    destination: (usize, usize),
    snapshot: &mut Snapshot,
    people: u64,
) -> Result<Vec<u64>, DataError> {
    validate_transfer(rules, economy, source, destination, snapshot, people)?;
    let mut next = economy.clone();
    let goods = transfer_validated(rules, &mut next, source, destination, snapshot, people)?;
    *economy = next;
    Ok(goods)
}

/// Transfer a pair inside an owned settlement transaction. On error the
/// private economy may be partly changed; discard the transaction immediately.
pub(crate) fn transfer_in_transaction(
    rules: &Rules,
    economy: &mut EconomyState,
    source: (usize, usize),
    destination: (usize, usize),
    snapshot: &mut Snapshot,
    people: u64,
) -> Result<Vec<u64>, DataError> {
    validate_transfer(rules, economy, source, destination, snapshot, people)?;
    transfer_validated(rules, economy, source, destination, snapshot, people)
}

fn validate_transfer(
    rules: &Rules,
    economy: &EconomyState,
    source: (usize, usize),
    destination: (usize, usize),
    snapshot: &Snapshot,
    people: u64,
) -> Result<(), DataError> {
    if source == destination
        || source.0 >= economy.places.len()
        || destination.0 >= economy.places.len()
        || source.1 >= economy.places[source.0].pops.len()
        || destination.1 >= economy.places[destination.0].pops.len()
        || snapshot.pop.stock.len() != rules.goods.len()
        || people == 0
        || snapshot.people_remaining < people
        || snapshot.accounts.len() != economy.places[source.0].buildings.len()
        || snapshot.claims.len() != economy.places[source.0].buildings.len()
    {
        return Err(fail());
    }
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "The snapshot settles each kind of holding and claim in rules order."
)]
fn transfer_validated(
    rules: &Rules,
    next: &mut EconomyState,
    source: (usize, usize),
    destination: (usize, usize),
    snapshot: &mut Snapshot,
    people: u64,
) -> Result<Vec<u64>, DataError> {
    let mut next_snapshot = snapshot.clone();
    let mut moved_goods = vec![0_u64; rules.goods.len()];
    let last = people == snapshot.people_remaining;
    crate::stored_feed::follow(
        rules,
        &mut next.places,
        [source, destination],
        &mut next_snapshot.remaining.consumption.open_feed,
        people,
        snapshot.people_remaining,
    )?;
    for pantry in [
        &mut next.places[source.0].pops[source.1].consumption.pantry_kcal,
        &mut next_snapshot.remaining.consumption.pantry_kcal,
    ] {
        if pantry.is_empty() {
            *pantry = vec![0; rules.goods.len()];
        }
        if pantry.len() != rules.goods.len() {
            return Err(fail());
        }
    }
    if next.places[destination.0].pops[destination.1]
        .consumption
        .pantry_kcal
        .is_empty()
    {
        next.places[destination.0].pops[destination.1]
            .consumption
            .pantry_kcal = vec![0; rules.goods.len()];
    }
    if next.places[destination.0].pops[destination.1]
        .consumption
        .pantry_kcal
        .len()
        != rules.goods.len()
    {
        return Err(fail());
    }
    for (good, moved_total) in moved_goods.iter_mut().enumerate() {
        let held = next.places[source.0].pops[source.1].stock[good];
        let offered = share(
            snapshot.pop.stock[good],
            snapshot.remaining.stock[good],
            people,
            snapshot.size,
            held,
            last,
        )
        .ok_or_else(fail)?;
        let target_before = next.places[destination.0].pops[destination.1].stock[good];
        let remainder = crate::receive_pop(
            rules,
            &mut next.places[destination.0].pops[destination.1],
            good,
            offered,
        )?;
        let taken = offered - remainder;
        let key = u32::try_from(good).map_err(|_| fail())?;
        let mut age = crate::spoilage::Ages::default();
        next.places[source.0].pops[source.1]
            .consumption
            .stock_spoilage
            .transfer(&mut age, key, held, taken, 0, 1)
            .ok_or_else(|| {
                missing_data(
                    format!("movement.age.source.{}", rules.goods[good].id),
                    "invalid source stock age",
                )
            })?;
        let target_age = next.places[destination.0].pops[destination.1]
            .consumption
            .stock_spoilage
            .get(key);
        let incoming_age = age.get(key);
        age.transfer(&mut next.places[destination.0].pops[destination.1].consumption.stock_spoilage,
            key, taken, taken, target_before, 1).ok_or_else(|| missing_data(format!("movement.age.destination.{}", rules.goods[good].id), &format!("invalid destination stock age: held={target_before} age={target_age} incoming={taken} age={incoming_age}")))?;
        *moved_total = moved_total.checked_add(taken).ok_or_else(fail)?;
        next.places[source.0].pops[source.1].stock[good] -= taken;
        next_snapshot.remaining.stock[good] -= taken;
        let held = next.places[source.0].pops[source.1].consumption.pantry_kcal[good];
        let original = snapshot
            .pop
            .consumption
            .pantry_kcal
            .get(good)
            .copied()
            .unwrap_or(0);
        let remaining = next_snapshot.remaining.consumption.pantry_kcal[good];
        let moved =
            share(original, remaining, people, snapshot.size, held, last).ok_or_else(fail)?;
        let target_before = next.places[destination.0].pops[destination.1]
            .consumption
            .pantry_kcal[good];
        let mut age = crate::spoilage::Ages::default();
        next.places[source.0].pops[source.1]
            .consumption
            .pantry_spoilage
            .transfer(&mut age, key, held, moved, 0, 1)
            .ok_or_else(|| {
                missing_data(
                    format!("movement.age.source.{}", rules.goods[good].id),
                    "invalid source pantry age",
                )
            })?;
        age.transfer(
            &mut next.places[destination.0].pops[destination.1]
                .consumption
                .pantry_spoilage,
            key,
            moved,
            moved,
            target_before,
            1,
        )
        .ok_or_else(|| {
            missing_data(
                format!("movement.age.destination.{}", rules.goods[good].id),
                "invalid destination pantry age",
            )
        })?;
        next.places[source.0].pops[source.1].consumption.pantry_kcal[good] -= moved;
        next_snapshot.remaining.consumption.pantry_kcal[good] -= moved;
        let destination_pantry = &mut next.places[destination.0].pops[destination.1]
            .consumption
            .pantry_kcal[good];
        *destination_pantry = destination_pantry.checked_add(moved).ok_or_else(fail)?;
    }
    let salt = share(
        snapshot.pop.consumption.salt_pantry_milli,
        snapshot.remaining.consumption.salt_pantry_milli,
        people,
        snapshot.size,
        next.places[source.0].pops[source.1]
            .consumption
            .salt_pantry_milli,
        last,
    )
    .ok_or_else(fail)?;
    next.places[source.0].pops[source.1]
        .consumption
        .salt_pantry_milli -= salt;
    next_snapshot.remaining.consumption.salt_pantry_milli -= salt;
    let destination_salt = &mut next.places[destination.0].pops[destination.1]
        .consumption
        .salt_pantry_milli;
    *destination_salt = destination_salt.checked_add(salt).ok_or_else(fail)?;
    for field in 0..5 {
        let snap = &snapshot.pop;
        let live = &next.places[source.0].pops[source.1];
        let (amount, remaining, held) = match field {
            0 => (
                snap.consumption.necessities_centi,
                snapshot.remaining.consumption.necessities_centi,
                live.consumption.necessities_centi,
            ),
            1 => (
                snap.consumption.niceties_centi,
                snapshot.remaining.consumption.niceties_centi,
                live.consumption.niceties_centi,
            ),
            2 => (
                snap.consumption.luxuries_centi,
                snapshot.remaining.consumption.luxuries_centi,
                live.consumption.luxuries_centi,
            ),
            3 => (
                snap.consumption.food_niceties_centi,
                snapshot.remaining.consumption.food_niceties_centi,
                live.consumption.food_niceties_centi,
            ),
            _ => (
                snap.clothing_state.balance_tenths,
                snapshot.remaining.clothing_state.balance_tenths,
                live.clothing_state.balance_tenths,
            ),
        };
        let moved = share(amount, remaining, people, snapshot.size, held, last).ok_or_else(fail)?;
        let source_pop = &mut next.places[source.0].pops[source.1];
        match field {
            0 => {
                source_pop.consumption.necessities_centi -= moved;
                next_snapshot.remaining.consumption.necessities_centi -= moved;
            }
            1 => {
                source_pop.consumption.niceties_centi -= moved;
                next_snapshot.remaining.consumption.niceties_centi -= moved;
            }
            2 => {
                source_pop.consumption.luxuries_centi -= moved;
                next_snapshot.remaining.consumption.luxuries_centi -= moved;
            }
            3 => {
                source_pop.consumption.food_niceties_centi -= moved;
                next_snapshot.remaining.consumption.food_niceties_centi -= moved;
            }
            _ => {
                source_pop.clothing_state.balance_tenths -= moved;
                next_snapshot.remaining.clothing_state.balance_tenths -= moved;
            }
        }
        let destination_pop = &mut next.places[destination.0].pops[destination.1];
        let target = match field {
            0 => &mut destination_pop.consumption.necessities_centi,
            1 => &mut destination_pop.consumption.niceties_centi,
            2 => &mut destination_pop.consumption.luxuries_centi,
            3 => &mut destination_pop.consumption.food_niceties_centi,
            _ => &mut destination_pop.clothing_state.balance_tenths,
        };
        *target = target.checked_add(moved).ok_or_else(fail)?;
    }
    for (building_index, saved) in snapshot.accounts.iter().enumerate() {
        let Some(saved) = saved else {
            continue;
        };
        if saved.len() != rules.goods.len() {
            return Err(fail());
        }
        for (good, &amount) in saved.iter().enumerate() {
            let held = next.places[source.0].buildings[building_index]
                .storehouse_accounts
                .as_ref()
                .and_then(|a| a.pops.get(source.1))
                .and_then(|a| a.get(good))
                .copied()
                .ok_or_else(fail)?;
            let remaining = snapshot.accounts_remaining[building_index]
                .as_ref()
                .and_then(|a| a.get(good))
                .copied()
                .ok_or_else(fail)?;
            let offered =
                share(amount, remaining, people, snapshot.size, held, last).ok_or_else(fail)?;
            let target_before = next.places[destination.0].pops[destination.1].stock[good];
            let remainder = crate::receive_pop(
                rules,
                &mut next.places[destination.0].pops[destination.1],
                good,
                offered,
            )?;
            let taken = offered - remainder;
            let key = u32::try_from(good).map_err(|_| fail())?;
            let source_key = u32::try_from(source.1).map_err(|_| fail())?;
            let mut age = crate::spoilage::Ages::default();
            let account_ages = &mut next.places[source.0].buildings[building_index]
                .recipe_state
                .account_spoilage;
            if let Some(source_age) = account_ages.get_mut(&source_key) {
                source_age
                    .transfer(&mut age, key, held, taken, 0, 1)
                    .ok_or_else(fail)?;
                if source_age.is_empty() {
                    account_ages.remove(&source_key);
                }
            }
            age.transfer(
                &mut next.places[destination.0].pops[destination.1]
                    .consumption
                    .stock_spoilage,
                key,
                taken,
                taken,
                target_before,
                1,
            )
            .ok_or_else(fail)?;
            moved_goods[good] = moved_goods[good].checked_add(taken).ok_or_else(fail)?;
            let building = &mut next.places[source.0].buildings[building_index];
            let account = building
                .storehouse_accounts
                .as_mut()
                .and_then(|a| a.pops.get_mut(source.1))
                .and_then(|a| a.get_mut(good))
                .ok_or_else(fail)?;
            *account = account.checked_sub(taken).ok_or_else(fail)?;
            let remaining = next_snapshot.accounts_remaining[building_index]
                .as_mut()
                .and_then(|a| a.get_mut(good))
                .ok_or_else(fail)?;
            *remaining = remaining.checked_sub(taken).ok_or_else(fail)?;
            building.stock[good] = building.stock[good].checked_sub(taken).ok_or_else(fail)?;
        }
    }
    let source_slot = u32::try_from(source.1).map_err(|_| fail())?;
    let destination_slot = u32::try_from(destination.1).map_err(|_| fail())?;
    let mut ownership = next.places[source.0].buildings.clone();
    for (index, &(arrears, current)) in snapshot.claims.iter().enumerate() {
        if arrears == 0 && current == 0 {
            continue;
        }
        let destination_owns = if source.0 == destination.0 {
            crate::resolve_owner_shares_for(&next.places[source.0].pops, &mut ownership, index)?
                .get(destination.1)
                .copied()
                .unwrap_or(0)
                > 0
        } else {
            false
        };
        let place = &mut next.places[source.0];
        let building = &mut place.buildings[index];
        let remaining_claims = &mut next_snapshot.claims_remaining[index];
        let mut claims_moved = 0_u64;
        for (claims, amount, remaining) in [
            (&mut building.wage_arrears, arrears, &mut remaining_claims.0),
            (&mut building.wage_current, current, &mut remaining_claims.1),
        ] {
            let held = claims.get(&source_slot).copied().unwrap_or(0);
            let moved =
                share(amount, *remaining, people, snapshot.size, held, last).ok_or_else(fail)?;
            *remaining = remaining.checked_sub(moved).ok_or_else(fail)?;
            claims_moved = claims_moved.checked_add(moved).ok_or_else(fail)?;
            if moved == held {
                claims.remove(&source_slot);
            } else {
                claims.insert(source_slot, held - moved);
            }
            if source.0 == destination.0 && !destination_owns && moved > 0 {
                let target = claims.entry(destination_slot).or_default();
                *target = target.checked_add(moved).ok_or_else(fail)?;
            }
        }
        // What the home has drawn of its pay goes with its claims (CK-796).
        let heir = (source.0 == destination.0 && !destination_owns).then_some(destination_slot);
        let worked = &place.trade.worked_days_millionths;
        let homes = (source_slot, heir);
        crate::workers_part::claims_moved(building, worked, index, homes, claims_moved)
            .ok_or_else(fail)?;
    }
    let held = next.places[source.0].pops[source.1]
        .consumption
        .comfort_milli;
    let moved = share(
        snapshot.pop.consumption.comfort_milli,
        snapshot.remaining.consumption.comfort_milli,
        people,
        snapshot.size,
        held,
        last,
    )
    .ok_or_else(fail)?;
    next.places[source.0].pops[source.1]
        .consumption
        .comfort_milli -= moved;
    next_snapshot.remaining.consumption.comfort_milli -= moved;
    let target = &mut next.places[destination.0].pops[destination.1]
        .consumption
        .comfort_milli;
    *target = target.checked_add(moved).ok_or_else(fail)?;
    for (place, pop) in [source, destination] {
        let pop = &mut next.places[place].pops[pop];
        let fuel =
            crate::ledger_ops::fuel_holding(rules, &pop.stock, pop.consumption.hearth_milli)?;
        pop.consumption.comfort_milli =
            u64::try_from(u128::from(pop.consumption.comfort_milli).min(fuel))
                .map_err(|_| fail())?;
    }
    next_snapshot.people_remaining -= people;
    *snapshot = next_snapshot;
    Ok(moved_goods)
}
