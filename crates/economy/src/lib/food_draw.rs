//! Food draw.

use super::{
    BuildingState, DailyConsumptionLedger, DataError, OwnerTurn, PlaceState, PopState, Rules,
    TurnPool, add_counter_units, add_daily_good, contracts, food_energy, herd_condition,
    largest_remainder, missing_data, receive_pop, resolve_owner_shares, route_pop_surplus,
};

#[cfg(test)]
pub(super) fn held_hunger(rules: &Rules, pop: &PopState) -> Result<u128, DataError> {
    if pop.stock.len() != rules.goods.len()
        || pop.consumption.pantry_hunger_centi.len() != rules.goods.len()
    {
        return Err(missing_data(
            "pop.consumption.pantry_hunger_centi".to_owned(),
            "saved dimensions do not match goods",
        ));
    }
    rules
        .goods
        .iter()
        .enumerate()
        .try_fold(0_u128, |sum, (index, good)| {
            let food = u128::from(pop.stock[index])
                .checked_mul(u128::from(good.hunger_centi))
                .and_then(|value| {
                    value.checked_add(u128::from(pop.consumption.pantry_hunger_centi[index]))
                })
                .ok_or_else(|| missing_data("pop.food".to_owned(), "held food overflow"))?;
            sum.checked_add(food)
                .ok_or_else(|| missing_data("pop.food".to_owned(), "held food sum overflow"))
        })
}

#[cfg(test)]
fn units_to_fill(target: u128, held: u128, hunger: u32) -> u64 {
    if target <= held || hunger == 0 {
        return 0;
    }
    u64::try_from((target - held).div_ceil(u128::from(hunger))).unwrap_or(u64::MAX)
}

#[cfg(test)]
fn pull_into_pop(
    rules: &Rules,
    pop: &mut PopState,
    good_index: usize,
    available: u64,
    target: u128,
    held: &mut u128,
) -> Result<u64, DataError> {
    let good = &rules.goods[good_index];
    let offered = available.min(units_to_fill(target, *held, good.hunger_centi));
    if offered == 0 {
        return Ok(0);
    }
    let leftover = receive_pop(rules, pop, good_index, offered)?;
    let moved = offered - leftover;
    *held = held
        .checked_add(u128::from(moved) * u128::from(good.hunger_centi))
        .ok_or_else(|| missing_data("drawing.food".to_owned(), "drawn food overflow"))?;
    Ok(moved)
}

/// Take goods from the account of a pop at a storehouse, or from the common one.
///
/// # Errors
/// Returns an error when the building has no such account or the account holds less.
pub fn debit_storehouse(
    building: &mut BuildingState,
    pop_index: Option<usize>,
    good_index: usize,
    amount: u64,
) -> Result<(), DataError> {
    let accounts = building.storehouse_accounts.as_mut().ok_or_else(|| {
        missing_data("storehouse.accounts".to_owned(), "account table is missing")
    })?;
    let account = if let Some(pop_index) = pop_index {
        accounts
            .pops
            .get_mut(pop_index)
            .and_then(|values| values.get_mut(good_index))
    } else {
        accounts.communal.get_mut(good_index)
    }
    .ok_or_else(|| {
        missing_data(
            "storehouse.accounts".to_owned(),
            "account dimensions do not match goods",
        )
    })?;
    *account = account.checked_sub(amount).ok_or_else(|| {
        missing_data(
            "storehouse.accounts".to_owned(),
            "draw exceeds account balance",
        )
    })?;
    if pop_index.is_none() {
        let good = u32::try_from(good_index)
            .map_err(|_| missing_data("storehouse.accounts".to_owned(), "good index overflow"))?;
        building.workers_part.clip(good, *account);
    }
    let stock = building.stock.get_mut(good_index).ok_or_else(|| {
        missing_data(
            "storehouse.stock".to_owned(),
            "stock dimensions do not match goods",
        )
    })?;
    *stock = stock.checked_sub(amount).ok_or_else(|| {
        missing_data(
            "storehouse.stock".to_owned(),
            "account total exceeds physical stock",
        )
    })?;
    Ok(())
}

type OwnershipAndAllowances = (Vec<Vec<u64>>, Vec<Vec<u64>>);

pub(super) fn daily_ownership(
    place: &mut PlaceState,
    goods: usize,
) -> Result<OwnershipAndAllowances, DataError> {
    let mut owners = Vec::with_capacity(place.buildings.len());
    for index in 0..place.buildings.len() {
        owners.push(resolve_owner_shares(place, index)?);
    }
    let mut allowances = vec![vec![0; goods]; place.pops.len()];
    if let Some(index) = place
        .buildings
        .iter()
        .position(|building| building.storehouse_accounts.is_some())
    {
        let account = &place.buildings[index]
            .storehouse_accounts
            .as_ref()
            .expect("selected account")
            .communal;
        if account.len() != goods {
            return Err(missing_data(
                "storehouse.accounts".to_owned(),
                "communal account dimensions do not match goods",
            ));
        }
        if owners[index].iter().any(|share| *share > 0) {
            for (good, amount) in account.iter().enumerate() {
                let awards = largest_remainder(*amount, &owners[index])
                    .map_err(|problem| missing_data("ownership".to_owned(), problem))?;
                for (pop, award) in awards.into_iter().enumerate() {
                    allowances[pop][good] = award;
                }
            }
        }
    }
    Ok((owners, allowances))
}

#[cfg(test)]
pub(super) fn draw_pop(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
) -> Result<(), DataError> {
    let (owners, mut allowances) = daily_ownership(place, rules.goods.len())?;
    draw_pop_with_owners(rules, place, pop_index, &owners, &mut allowances)
}

#[expect(
    clippy::too_many_lines,
    reason = "Drawing follows the required account, owner-stock, then communal-source order in one saved-place transaction."
)]
#[cfg(test)]
fn draw_pop_with_owners(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
) -> Result<(), DataError> {
    let people = place.pops[pop_index]
        .workers
        .checked_add(place.pops[pop_index].dependents)
        .ok_or_else(|| missing_data("pop.size".to_owned(), "population size overflow"))?;
    if people == 0 {
        return Ok(());
    }
    let target = u128::from(people) * 6000;
    let mut held = held_hunger(rules, &place.pops[pop_index])?;
    if held >= target {
        return Ok(());
    }
    let storehouse = place
        .buildings
        .iter()
        .position(|building| building.storehouse_accounts.is_some());
    if let Some(index) = storehouse {
        for good_index in 0..rules.goods.len() {
            if held >= target {
                break;
            }
            let amount = place.buildings[index]
                .storehouse_accounts
                .as_ref()
                .and_then(|accounts| accounts.pops.get(pop_index))
                .and_then(|account| account.get(good_index))
                .copied()
                .ok_or_else(|| {
                    missing_data("storehouse.accounts".to_owned(), "pop account is missing")
                })?;
            let moved = pull_into_pop(
                rules,
                &mut place.pops[pop_index],
                good_index,
                amount,
                target,
                &mut held,
            )?;
            if moved != 0 {
                let building = &mut place.buildings[index];
                debit_storehouse(building, Some(pop_index), good_index, moved)?;
            }
        }
    }
    let owner_buildings = place
        .buildings
        .iter()
        .enumerate()
        .filter_map(|(index, building)| {
            (building.storehouse_accounts.is_none() && owners[index][pop_index] > 0)
                .then_some(index)
        })
        .collect::<Vec<_>>();
    for building_index in owner_buildings {
        for good_index in 0..rules.goods.len() {
            if held >= target {
                break;
            }
            let amount = place.buildings[building_index]
                .stock
                .get(good_index)
                .copied()
                .ok_or_else(|| {
                    missing_data(
                        "building.stock".to_owned(),
                        "stock dimensions do not match goods",
                    )
                })?;
            let moved = pull_into_pop(
                rules,
                &mut place.pops[pop_index],
                good_index,
                amount,
                target,
                &mut held,
            )?;
            let stock = place.buildings[building_index]
                .stock
                .get_mut(good_index)
                .ok_or_else(|| {
                    missing_data(
                        "building.stock".to_owned(),
                        "stock dimensions do not match goods",
                    )
                })?;
            *stock = stock.checked_sub(moved).ok_or_else(|| {
                missing_data("building.stock".to_owned(), "draw exceeds building stock")
            })?;
        }
    }
    if let Some(index) = storehouse
        && owners[index][pop_index] > 0
    {
        for (good_index, allowance) in allowances[pop_index]
            .iter_mut()
            .enumerate()
            .take(rules.goods.len())
        {
            if held >= target {
                break;
            }
            let amount = place.buildings[index]
                .storehouse_accounts
                .as_ref()
                .and_then(|accounts| accounts.communal.get(good_index))
                .copied()
                .ok_or_else(|| {
                    missing_data(
                        "storehouse.accounts".to_owned(),
                        "communal account dimensions do not match goods",
                    )
                })?
                .min(*allowance);
            let moved = pull_into_pop(
                rules,
                &mut place.pops[pop_index],
                good_index,
                amount,
                target,
                &mut held,
            )?;
            let building = &mut place.buildings[index];
            debit_storehouse(building, None, good_index, moved)?;
            *allowance -= moved;
        }
    }
    Ok(())
}

/// Slaughters for a hungry household, with nothing held by a contract.
///
/// # Errors
/// Returns an error for stock or herds that do not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn butcher_emergency(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    threshold: u128,
    ledger: &mut DailyConsumptionLedger,
) -> Result<(), DataError> {
    butcher_emergency_with_locks(
        rules,
        place,
        pop_index,
        threshold,
        ledger,
        &contracts::PlaceEstateLocks::default(),
        &mut OwnerTurn::outside(),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "Emergency slaughter keeps owner access, the breeding floor, species order and per-head yields auditable together."
)]
pub(super) fn butcher_emergency_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    threshold: u128,
    ledger: &mut DailyConsumptionLedger,
    locks: &contracts::PlaceEstateLocks,
    turn: &mut OwnerTurn<'_>,
) -> Result<(), DataError> {
    let drawable = |rules: &Rules, pop: &PopState| drawable_kcal(rules, pop, pop_index, locks);
    let food = place.pops[pop_index].consumption.food_part_pm;
    let waive_floor = food < 300;
    let mut owner_buildings = Vec::new();
    for index in 0..place.buildings.len() {
        let shares = resolve_owner_shares(place, index)?;
        if shares[pop_index] > 0 {
            owner_buildings.push((index, shares));
        }
    }
    let mut species_order: Vec<usize> = (0..rules.herd_species.len()).collect();
    species_order.sort_by_key(|index| rules.herd_species[*index].emergency_order);
    for (building_index, shares) in owner_buildings {
        if place.buildings[building_index].herds.is_empty() {
            continue;
        }
        let building = &place.buildings[building_index];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(|| {
                missing_data(
                    format!("buildings.{}", building.kind),
                    "definition is missing",
                )
            })?;
        for &species in &species_order {
            let species_rules = &rules.herd_species[species];
            if !definition.herds.contains_key(&species_rules.animal)
                || !species_rules.yields.iter().any(|item| {
                    item.units > 0
                        && rules
                            .goods
                            .iter()
                            .any(|good| good.id == item.good && good.kcal > 0)
                })
            {
                continue;
            }
            while drawable(rules, &place.pops[pop_index])? < threshold {
                let herd = *place.buildings[building_index]
                    .herds
                    .get(species)
                    .ok_or_else(|| {
                        missing_data("herds".to_owned(), "saved herd dimensions are missing")
                    })?;
                let floor = if waive_floor {
                    0
                } else {
                    let levels = place.buildings[building_index]
                        .level_records
                        .iter()
                        .filter(|record| {
                            definition
                                .methods
                                .get(record.method as usize)
                                .is_some_and(|method| {
                                    method.herding.as_deref() == Some(species_rules.animal.as_str())
                                })
                        })
                        .count();
                    u64::try_from(levels)
                        .map_err(|_| missing_data("herds.floor".into(), "level count overflow"))?
                        .checked_mul(2)
                        .ok_or_else(|| missing_data("herds.floor".into(), "floor overflow"))?
                };
                let available = locks
                    .building_available(
                        building_index,
                        contracts::Resource::Herd(u32::try_from(species).map_err(|_| {
                            missing_data("food.estate".into(), "herd index overflow")
                        })?),
                        herd,
                    )
                    .ok_or_else(|| missing_data("food.estate".into(), "invalid herd lock"))?;
                let may_kill = herd.saturating_sub(floor).min(available);
                let pool = TurnPool::Herd(species);
                if turn.most(&shares, building_index, pool, may_kill) == 0 {
                    break;
                }
                let before = drawable(rules, &place.pops[pop_index])?;
                let animal = place.buildings[building_index].take_heads(rules, species, 1)?;
                turn.took(building_index, pool, 1);
                add_daily_good(
                    &mut ledger.herd_slaughter,
                    species,
                    1,
                    "ledger.daily.herd_slaughter",
                )?;
                take_carcass(
                    rules, place, pop_index, species, &animal, threshold, ledger, locks,
                )?;
                if drawable(rules, &place.pops[pop_index])? == before {
                    break;
                }
            }
        }
        if drawable(rules, &place.pops[pop_index])? >= threshold {
            break;
        }
    }
    eat_other_animals(
        rules,
        place,
        pop_index,
        threshold,
        &species_order,
        ledger,
        locks,
    )
}

/// What a pop can eat of its own store, without what an estate holds there.
fn drawable_kcal(
    rules: &Rules,
    pop: &PopState,
    pop_index: usize,
    locks: &contracts::PlaceEstateLocks,
) -> Result<u128, DataError> {
    if locks.is_empty() {
        return food_energy::drawable_kcal(rules, pop)
            .ok_or_else(|| missing_data("food.drawable".into(), "invalid food holdings"));
    }
    let mut copy = pop.clone();
    for (good, stock) in copy.stock.iter_mut().enumerate() {
        *stock = locks
            .personal_available(pop_index, good, *stock)
            .ok_or_else(|| missing_data("food.estate".into(), "invalid personal lock"))?;
    }
    food_energy::drawable_kcal(rules, &copy)
        .ok_or_else(|| missing_data("food.drawable".into(), "invalid food holdings"))
}

/// Takes what animals that were slaughtered for a meal give into a pop's store. What does not fit there is sent on, but never what the
/// pop needs to have `threshold` kcal that it can eat: that goes into the pot, however full the store may be (CK-882).
#[expect(
    clippy::too_many_arguments,
    reason = "The animal and the meal that it is for, at a place whose store may be locked."
)]
fn take_carcass(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    species: usize,
    animal: &herd_condition::HerdTransfer,
    threshold: u128,
    ledger: &mut DailyConsumptionLedger,
    locks: &contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    for (good_index, units) in herd_condition::carcasses(rules, species, animal)? {
        add_daily_good(
            &mut ledger.butchered,
            good_index,
            units,
            "ledger.daily.butchered",
        )?;
        let mut extra = receive_pop(rules, &mut place.pops[pop_index], good_index, units)?;
        let kcal = u128::from(rules.goods[good_index].kcal);
        if extra > 0 && kcal > 0 {
            let pop = &mut place.pops[pop_index];
            let missing = threshold.saturating_sub(drawable_kcal(rules, pop, pop_index, locks)?);
            let eaten =
                u64::try_from(missing.div_ceil(kcal)).map_or(extra, |units| units.min(extra));
            pop.stock[good_index] = pop.stock[good_index]
                .checked_add(eaten)
                .ok_or_else(|| missing_data("pop.stock".into(), "stock addition overflow"))?;
            extra -= eaten;
        }
        let lost = route_pop_surplus(
            rules,
            &crate::food_plan::AlmsDay::of(rules, place)?,
            &mut place.pops,
            &mut place.buildings,
            pop_index,
            good_index,
            extra,
        )?;
        if lost != 0 {
            add_daily_good(&mut ledger.lost, good_index, lost, "ledger.daily.lost")?;
            add_counter_units(
                &mut place.counters.current.lost,
                rules.goods.len(),
                good_index,
                lost,
                "counters.lost",
            )?;
            place.pops[pop_index].counters.current.losses = place.pops[pop_index]
                .counters
                .current
                .losses
                .checked_add(lost)
                .ok_or_else(|| {
                    missing_data("butchering.loss".to_owned(), "loss counter overflow")
                })?;
            place.counters.current.losses = place
                .counters
                .current
                .losses
                .checked_add(lost)
                .ok_or_else(|| {
                    missing_data("butchering.loss".to_owned(), "loss counter overflow")
                })?;
        }
    }
    Ok(())
}

/// Feeds a home that its own herds left short of half a day's food: first from its animals that are held on offer, in the order of the
/// jobs and then of emergency slaughter, one head at a time, and then from the teams of its vehicles, which it takes apart for that
/// (CK-882). What it does not need of such a team goes on living.
fn eat_other_animals(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    threshold: u128,
    species_order: &[usize],
    ledger: &mut DailyConsumptionLedger,
    locks: &contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    let short = |place: &PlaceState| -> Result<u128, DataError> {
        let there = drawable_kcal(rules, &place.pops[pop], pop, locks)?;
        Ok(threshold.saturating_sub(there))
    };
    let edible = |species: &&usize| {
        let mut yields = rules.herd_species[**species].yields.iter();
        yields.any(|item| {
            let good = rules.good_index_by_id(&item.good);
            item.units > 0 && good.is_some_and(|good| rules.goods[good].kcal > 0)
        })
    };
    let species_order = species_order.iter().filter(edible).copied();
    let species_order = species_order.collect::<Vec<_>>();
    let mut missing = short(place)?;
    while missing > 0 {
        for job in 0..place.trade.jobs.len() {
            let held = &place.trade.jobs[job];
            if held.pop as usize != pop || held.given_up.is_none() {
                continue;
            }
            for &species in &species_order {
                while missing > 0 && place.trade.jobs[job].animals[species] > 0 {
                    let held = &mut place.trade.jobs[job];
                    let animal = held.herd(rules, species).take(1)?;
                    take_carcass(
                        rules, place, pop, species, &animal, threshold, ledger, locks,
                    )?;
                    let before = std::mem::replace(&mut missing, short(place)?);
                    if before == missing {
                        break;
                    }
                }
            }
        }
        end_empty_jobs(place, pop);
        let food = crate::trade_data::Need::Food;
        let found = crate::trade_data::to_take_apart(rules, place, pop, food, missing)?;
        let Some(vehicle) = found.filter(|_| missing > 0) else {
            break;
        };
        let before = missing;
        let now = place.now.hours();
        let (parts, mut team) = crate::trade_data::take_apart(rules, place, vehicle, food, now)?;
        ledger.count_taken_apart(&parts)?;
        for &species in &species_order {
            while missing > 0 && team[species].heads > 0 {
                let animal = team[species].split(1)?;
                take_carcass(
                    rules, place, pop, species, &animal, threshold, ledger, locks,
                )?;
                missing = short(place)?;
            }
        }
        crate::trade_data::let_go(rules, place, pop, team, now)?;
        if missing == before {
            break;
        }
    }
    Ok(())
}

/// Ends the given-up jobs of a pop that hold nothing any more.
fn end_empty_jobs(place: &mut PlaceState, pop: usize) {
    let trade = &mut place.trade;
    trade.jobs.retain(|job| {
        let held = job.stock.iter().chain(&job.animals);
        let ended = job.pop as usize == pop
            && job.given_up.is_some()
            && held.into_iter().all(|units| *units == 0);
        if ended {
            trade.job_spoilage.remove(&job.number);
        }
        !ended
    });
}
