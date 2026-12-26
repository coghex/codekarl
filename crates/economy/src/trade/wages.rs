//! Hired-crew building positions, wage goods, payments, and accounting.

use super::convert;
use crate::{BuildingState, DataError, PlaceState, Rules, missing_data, pop_market_holding};

fn job_heads(rules: &Rules, building: &BuildingState, pop: usize, manager: bool) -> u64 {
    let Some(definition) = rules.buildings.iter().find(|kind| kind.id == building.kind) else {
        return 0;
    };
    let Some(employment) = building.employment.get(pop) else {
        return 0;
    };
    employment
        .jobs
        .iter()
        .filter(|(id, _)| {
            definition
                .jobs
                .iter()
                .chain(definition.methods.iter().flat_map(|method| &method.jobs))
                .any(|job| job.id == **id && job.manager == manager)
        })
        .fold(0_u64, |sum, (id, count)| {
            sum.saturating_add(count.saturating_sub(employment.labour_total(id)))
        })
}

/// The committed offer of the most-held job at the building from which a hand is drawn.
pub(crate) fn pop_wage(rules: &Rules, place: &PlaceState, pop: usize) -> u64 {
    let ordinary = place
        .buildings
        .iter()
        .any(|building| job_heads(rules, building, pop, false) > 0);
    let building = place
        .buildings
        .iter()
        .map(|building| job_heads(rules, building, pop, !ordinary))
        .enumerate()
        .filter(|(_, workers)| *workers > 0)
        .max_by(|(a, left), (b, right)| left.cmp(right).then_with(|| b.cmp(a)))
        .map(|(index, _)| &place.buildings[index]);
    let Some(building) = building else {
        return 0;
    };
    if building.storehouse_accounts.is_some() {
        return building.posted_wage();
    }
    let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind) else {
        return 0;
    };
    let Ok(pools) = crate::building_job_pools(definition, &vec![1; definition.methods.len()])
    else {
        return 0;
    };
    let Some(employment) = building.employment.get(pop) else {
        return 0;
    };
    pools
        .iter()
        .enumerate()
        .filter(|(_, pool)| pool.job.manager != ordinary)
        .map(|(index, pool)| {
            (
                index,
                employment.jobs.get(&pool.job.id).copied().unwrap_or(0),
                &pool.job.id,
            )
        })
        .filter(|(_, count, _)| *count > 0)
        .max_by(|(a, left, _), (b, right, _)| left.cmp(right).then_with(|| b.cmp(a)))
        .and_then(|(_, _, id)| building.wage_offers.get(id))
        .copied()
        .unwrap_or(0)
}

/// Allocate hands to ordinary jobs first, or managers when no ordinary job is held.
pub(crate) fn hand_buildings(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    count: u64,
) -> Vec<(u32, u64)> {
    let paid: Vec<u64> = place
        .buildings
        .iter()
        .map(|building| job_heads(rules, building, pop, false))
        .collect();
    let mut left = if paid.iter().any(|workers| *workers > 0) {
        paid
    } else {
        place
            .buildings
            .iter()
            .map(|building| job_heads(rules, building, pop, true))
            .collect()
    };
    // What the pop's hands held by other jobs already take of each building's positions.
    for job in &place.trade.jobs {
        if let Some(hands) = job.hands.as_ref().filter(|hands| hands.pop as usize == pop) {
            for (building, held) in &hands.by_building {
                if let Some(slot) = left.get_mut(*building as usize) {
                    *slot = slot.saturating_sub(*held);
                }
            }
        }
    }
    for group in place
        .trade
        .expeditions
        .iter()
        .flat_map(|expedition| &expedition.groups)
        .filter(|group| group.pop as usize == pop)
    {
        for (building, held) in &group.by_building {
            if let Some(slot) = left.get_mut(*building as usize) {
                *slot = slot.saturating_sub(*held);
            }
        }
    }
    let mut hands = vec![0_u64; left.len()];
    for _ in 0..count {
        let mut best = 0;
        for (index, workers) in left.iter().enumerate() {
            if *workers > left[best] {
                best = index;
            }
        }
        if left.get(best).is_none_or(|workers| *workers == 0) {
            break;
        }
        left[best] -= 1;
        hands[best] += 1;
    }
    hands
        .into_iter()
        .enumerate()
        .filter(|(_, count)| *count > 0)
        .map(|(building, count)| (convert(building), count))
        .collect()
}

/// The order in which goods are tried for a hired pop's wage. Both try the same goods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WageOrder {
    /// Any food first for a pop that is short of food, then what it lacks of its food, then what else it lacks, each by the worth of
    /// the lack, then any other food (CK-699).
    NeedsFirst,
    /// What it lacks by units, then any other food.
    UnitsFirst,
}

/// What the trader pays a hired pop and in what goods, the pop's needs first.
pub(crate) fn wage_goods_with_locks(
    rules: &Rules,
    place: &PlaceState,
    payer: usize,
    hired: usize,
    wage_milli: u128,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Option<(usize, u64)>, DataError> {
    let order = WageOrder::NeedsFirst;
    wage_goods_in(order, rules, place, payer, hired, wage_milli, locks)
}

/// What the trader pays a hired pop and in what goods: the fewest whole units of one good worth at least the wage, from the goods the
/// hired pop lacks and every other food, in the first of which, by the order given, the trader holds enough and the hired pop's store
/// takes all of it (r5 3.4). `None` when nothing can pay it.
pub(crate) fn wage_goods_in(
    order: WageOrder,
    rules: &Rules,
    place: &PlaceState,
    payer: usize,
    hired: usize,
    wage_milli: u128,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Option<(usize, u64)>, DataError> {
    let view = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place, rules)
                .ok_or_else(|| missing_data("trade.wage".into(), "invalid estate locks"))?,
        )
    };
    let supply = view.as_ref().unwrap_or(place);
    let food_targets = crate::live_food_targets(rules, supply, hired)?;
    let hungry = crate::swap::short_of_food(rules, place, supply, hired)?;
    // Each good with its rank and the size of its lack: the least rank first, then the greatest lack, then the goods' order.
    let mut candidates = Vec::new();
    let groups = crate::comfort_groups::comfort_groups(rules, &place.pops[hired], None, &[])?;
    let mut members = vec![0; rules.goods.len()];
    crate::comfort_groups::set_member_targets(&groups, place, place, hired, &mut members)?;
    for (good, item) in rules.goods.iter().enumerate() {
        let (mut lack, mut food_lack) = (0, 0);
        let animal = |species: &crate::HerdSpecies| species.animal == item.id;
        if !rules.herd_species.iter().any(animal) {
            let held = pop_market_holding(place, hired, good)?;
            let target = food_targets[good];
            lack = if crate::comfort_groups::group_of(&groups, good).is_some() {
                members[good]
            } else {
                crate::pop_target_from_food(rules, &place.pops[hired], good, target, hungry)?
            }
            .saturating_sub(held);
            food_lack = target.saturating_sub(held);
        }
        let worth = |units: u128| units.saturating_mul(u128::from(place.prices_milli[good]));
        let place_in_order = match order {
            WageOrder::NeedsFirst if hungry && item.kcal > 0 => (0, worth(lack)),
            WageOrder::NeedsFirst if food_lack > 0 => (1, worth(food_lack)),
            WageOrder::NeedsFirst if lack > 0 => (2, worth(lack)),
            WageOrder::UnitsFirst if lack > 0 => (2, lack),
            _ if item.kcal > 0 => (3, 0),
            _ => continue,
        };
        candidates.push((place_in_order, good));
    }
    candidates.sort_by_key(|&((rank, size), good)| (rank, std::cmp::Reverse(size), good));
    for (_, good) in candidates {
        let price = u128::from(place.prices_milli[good]);
        if price == 0 {
            continue;
        }
        let units = u64::try_from(wage_milli.div_ceil(price).max(1))
            .map_err(|_| missing_data("trade.wage".to_owned(), "wage units exceed u64"))?;
        if pop_market_holding(supply, payer, good)? < u128::from(units) {
            continue;
        }
        let people = place.pops[hired]
            .workers
            .checked_add(place.pops[hired].dependents)
            .ok_or_else(|| missing_data("trade.wage".to_owned(), "population size overflow"))?;
        let occupied = crate::pop_occupied_stock(rules, &place.pops[hired])?;
        let accepts = crate::pop_store_accepts(rules, people, &occupied, good, units)?;
        if accepts == units {
            return Ok(Some((good, units)));
        }
    }
    Ok(None)
}

/// Record both sides of a committed hired-crew wage in the current month.
pub(crate) fn record_hired_wage(
    rules: &Rules,
    place: &mut PlaceState,
    payer: usize,
    hired: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let kcal = rules
        .goods
        .get(good)
        .and_then(|item| item.kcal.checked_mul(units))
        .ok_or_else(|| missing_data("trade.wage".into(), "wage food kcal overflow"))?;
    let mut out = place.pops[payer].consumption.food_out_history.clone();
    let mut incoming = place.pops[hired].consumption.food_history.clone();
    if !out.receive(kcal) || !incoming.receive(kcal) {
        return Err(missing_data(
            "trade.wage".into(),
            "wage food history overflow",
        ));
    }
    place.pops[payer].consumption.food_out_history = out;
    place.pops[hired].consumption.food_history = incoming;
    Ok(())
}

/// Takes `units` of a good from a pop: its store first, then its storehouse account.
#[cfg(test)]
pub(crate) fn pay_from(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    pay_from_with_locks(
        rules,
        place,
        pop,
        good,
        units,
        &crate::contracts::PlaceEstateLocks::default(),
    )
    .map(|_| ())
}

pub(crate) fn pay_from_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<crate::spoilage::Ages, DataError> {
    let from_store = locks
        .personal_available(pop, good, place.pops[pop].stock[good])
        .ok_or_else(|| missing_data("trade.wage".into(), "invalid estate lock"))?
        .min(units);
    let from_account = units - from_store;
    let key = u32::try_from(good)
        .map_err(|_| missing_data("trade.spoilage".into(), "good index overflow"))?;
    let mut moved_age = crate::spoilage::Ages::default();
    let mut personal_age = place.pops[pop].consumption.stock_spoilage.clone();
    personal_age
        .transfer(
            &mut moved_age,
            key,
            place.pops[pop].stock[good],
            from_store,
            0,
            1,
        )
        .ok_or_else(|| missing_data("trade.spoilage".into(), "invalid wage source age"))?;
    if from_account > 0 {
        let house = place
            .buildings
            .iter()
            .position(|building| building.storehouse_accounts.is_some())
            .ok_or_else(|| missing_data("trade.wage".to_owned(), "the payer holds too little"))?;
        let building = &mut place.buildings[house];
        let held = building
            .storehouse_accounts
            .as_mut()
            .and_then(|accounts| accounts.pops.get_mut(pop))
            .and_then(|account| account.get_mut(good))
            .ok_or_else(|| missing_data("trade.wage".to_owned(), "the payer holds too little"))?;
        if locks
            .account_available(house, pop, good, *held)
            .is_none_or(|available| available < from_account)
        {
            return Err(missing_data(
                "trade.wage".into(),
                "the payer holds too little",
            ));
        }
        let owner = u32::try_from(pop)
            .map_err(|_| missing_data("trade.spoilage".into(), "pop index overflow"))?;
        let mut account_age = building
            .recipe_state
            .account_spoilage
            .get(&owner)
            .cloned()
            .unwrap_or_default();
        account_age
            .transfer(&mut moved_age, key, *held, from_account, from_store, 1)
            .ok_or_else(|| missing_data("trade.spoilage".into(), "invalid wage account age"))?;
        if account_age.is_empty() {
            building.recipe_state.account_spoilage.remove(&owner);
        } else {
            building
                .recipe_state
                .account_spoilage
                .insert(owner, account_age);
        }
        *held = held
            .checked_sub(from_account)
            .ok_or_else(|| missing_data("trade.wage".to_owned(), "the payer holds too little"))?;
        building.stock[good] -= from_account;
    }
    crate::fuel::debit_comfort_first(rules, &mut place.pops[pop], good, from_store);
    place.pops[pop].stock[good] -= from_store;
    place.pops[pop].consumption.stock_spoilage = personal_age;
    Ok(moved_age)
}
