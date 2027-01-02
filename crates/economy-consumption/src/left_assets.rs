//! What the last person of a pop takes along, and what passes on.

use crate::core_errors::DataError;
use crate::economy_state::{EconomyState, PlaceState};
use crate::household_state::PopState;
use crate::last_person_assets::{
    Slot, account, check_lengths, fail, held, holds_nothing, nobody_left,
};
use crate::ledger_ops::fuel_holding;
use crate::ledger_ops::night_soil::shares;
use crate::ledger_ops::open_feed::{follow, throw_away};
use crate::movement_assets::{end_worked_days, transfer_wage_claims};
use crate::overflow_routes::route_past_account;
use crate::population_moves::scaled_share;
use crate::rules_data::{Rules, missing_data};
use crate::staged_assets;
use crate::state_records::debit_storehouse;
use crate::state_records::spoilage::Ages;
use crate::stock_receipts::receive_pop;

/// Who carries the goods of a named person who moves.
#[derive(Clone, Copy, Debug, Default)]
pub struct CarriedAssets;

impl crate::MovedAssets for CarriedAssets {
    fn carry_last_person_assets(
        &self,
        economy: &mut EconomyState,
        rules: &Rules,
        from: (&str, usize),
        to: (&str, usize),
        snapshot: staged_assets::Snapshot,
    ) -> Result<(), DataError> {
        carry_last_person_assets(economy, rules, from, to, snapshot)
    }

    fn carry_unfinished_load(
        &self,
        economy: &mut EconomyState,
        rules: &Rules,
        from: (&str, usize),
        to: (&str, usize),
        staying: u64,
    ) -> Result<(), DataError> {
        carry_unfinished_load(economy, rules, from, to, staying)
    }
}

/// Once one person of `from` has joined `to` and `staying` people are left: divides the unfinished load of night soil by heads. An
/// error can leave the economy half changed: the caller puts it back.
pub(crate) fn carry_unfinished_load(
    economy: &mut EconomyState,
    rules: &Rules,
    from: Slot<'_>,
    to: Slot<'_>,
    staying: u64,
) -> Result<(), DataError> {
    let source = (economy.place_at(from.0)?, from.1);
    let destination = (economy.place_at(to.0)?, to.1);
    let kcal = economy.places[source.0].pops[source.1]
        .consumption
        .night_soil_kcal;
    let pieces = vec![(source, staying), (destination, 1)];
    for (slot, kcal) in shares(kcal, pieces)? {
        let place = &mut economy.places[slot.0];
        if slot == source {
            place.pops[slot.1].consumption.night_soil_kcal = kcal;
            continue;
        }
        let [made, lost] = crate::dated_alms::arrive(rules, place, slot.1, kcal)?;
        economy
            .supper
            .interval_flow(to.0, "made from meals", &made, true)?;
        economy
            .supper
            .interval_flow(to.0, "moved goods lost", &lost, false)?;
    }
    Ok(())
}

/// Once the last person of `from` has joined `to`: they bring one vehicle, the goods that one pack and it carry, and the pop's
/// pantry and balances; the rest passes on at the old place. An error can leave the economy half changed: the caller puts it back.
pub(crate) fn carry_last_person_assets(
    economy: &mut EconomyState,
    rules: &Rules,
    from: Slot<'_>,
    to: Slot<'_>,
    mut snapshot: staged_assets::Snapshot,
) -> Result<(), DataError> {
    let (source, destination) = (economy.place_at(from.0)?, economy.place_at(to.0)?);
    let vehicle = best_vehicle(rules, &economy.places[source], from.1)?;
    let mut taken = vec![0; rules.goods.len()];
    let mut lost = vec![0; rules.goods.len()];
    for (good, units) in carried_goods(rules, &economy.places[source], from.1, vehicle)? {
        let mut age = draw(&mut economy.places[source], from.1, good, units)?;
        let place = &mut economy.places[destination];
        lost[good] = crate::receive_goods(rules, place, to.1, good, units, &mut age)?;
        taken[good] = units;
    }
    let pantry = snapshot.pop.consumption.pantry_kcal.clone();
    staged_assets::transfer_in_transaction(
        rules,
        economy,
        (source, from.1),
        (destination, to.1),
        &mut snapshot,
        1,
    )?;
    carry_unfinished_load(economy, rules, from, to, 0)?;
    if let Some(index) = vehicle {
        let mut vehicle = economy.places[source].trade.vehicles.remove(index);
        vehicle.pop = u32::try_from(to.1).map_err(|_| fail())?;
        vehicle.back_home();
        // Vehicle numbers are the whole economy's, so it keeps its own; within a place it keeps its row too.
        let vehicles = &mut economy.places[destination].trade.vehicles;
        let row = if source == destination {
            index
        } else {
            vehicles.len()
        };
        vehicles.insert(row, vehicle);
    }
    let left_lost = pass_on_left_assets(rules, &mut economy.places[source], from.1)?;
    if source != destination {
        economy
            .supper
            .interval_flow(from.0, "goods taken to another place", &taken, false)?;
        economy
            .supper
            .interval_flow(to.0, "goods brought from another place", &taken, true)?;
        economy.supper.leaving_pantry(from.0, &pantry)?;
        economy.supper.returning_pantry(to.0, &pantry)?;
    }
    for (place, lost) in [(to.0, lost), (from.0, left_lost)] {
        economy
            .supper
            .interval_flow(place, "moved goods lost", &lost, false)?;
    }
    Ok(())
}

/// The row of the free vehicle of a pop, with its whole team, that one person can crew and that carries the most.
pub(crate) fn best_vehicle(
    rules: &Rules,
    place: &PlaceState,
    slot: usize,
) -> Result<Option<usize>, DataError> {
    let mut best = None;
    for (index, vehicle) in place.trade.vehicles.iter().enumerate() {
        let kind = rules.vehicles.get(vehicle.kind as usize).ok_or_else(fail)?;
        let ready = vehicle.free && vehicle.complete(rules);
        if vehicle.pop as usize == slot && ready && kind.crew_fewest <= 1 {
            let lower_number = std::cmp::Reverse(vehicle.number);
            best = best.max(Some((kind.carries_g, kind.carries_ml, lower_number, index)));
        }
    }
    Ok(best.map(|(_, _, _, index)| index))
}

/// The goods and units one person takes: those dearest for their weight first, as many whole units as a pack and the vehicle carry.
pub(crate) fn carried_goods(
    rules: &Rules,
    place: &PlaceState,
    slot: usize,
    vehicle: Option<usize>,
) -> Result<Vec<(usize, u64)>, DataError> {
    let mut weight = u128::from(rules.expedition.pack_g);
    let mut space = u128::from(rules.expedition.pack_ml);
    if let Some(index) = vehicle {
        let kind = rules
            .vehicles
            .get(place.trade.vehicles[index].kind as usize);
        let kind = kind.ok_or_else(fail)?;
        weight += u128::from(kind.carries_g);
        space += u128::from(kind.carries_ml);
    }
    let mut goods = Vec::new();
    for good in 0..rules.goods.len() {
        let held = held(place, slot, good)?;
        // A good no trip can load stays.
        if held > 0
            && let Some(load) = crate::trade_data::expedition::unit_load(rules, good)
        {
            let price = *place.prices_milli.get(good).ok_or_else(fail)?;
            goods.push((good, held, u128::from(price), load));
        }
    }
    // What has a price and weighs nothing comes first and what has no price last, which keeps the order total. The sort is stable, so
    // ties stay in rules order.
    let rank = |price: u128, grams: u128| match (price, grams) {
        (0, _) => 2,
        (_, 0) => 0,
        _ => 1,
    };
    goods.sort_by(
        |&(_, _, price, (grams, _)), &(_, _, other_price, (other_grams, _))| {
            rank(price, grams)
                .cmp(&rank(other_price, other_grams))
                .then_with(|| (other_price * grams).cmp(&(price * other_grams)))
        },
    );
    let mut carried = Vec::new();
    for (good, held, _, (grams, millilitres)) in goods {
        let fits = |room: u128, unit: u128| room.checked_div(unit).unwrap_or(u128::MAX);
        let most = fits(weight, grams).min(fits(space, millilitres));
        let units = u64::try_from(most).map_or(held, |most| most.min(held));
        if units > 0 {
            weight -= grams * u128::from(units);
            space -= millilitres * u128::from(units);
            carried.push((good, units));
        }
    }
    Ok(carried)
}

/// Takes units of a good from a pop, its store before its accounts. Returns their age.
pub(crate) fn draw(
    place: &mut PlaceState,
    slot: usize,
    good: usize,
    units: u64,
) -> Result<Ages, DataError> {
    let key = u32::try_from(good).map_err(|_| fail())?;
    let owner = u32::try_from(slot).map_err(|_| fail())?;
    let mut age = Ages::default();
    let pop = place.pops.get_mut(slot).ok_or_else(fail)?;
    let stock = pop.stock.get_mut(good).ok_or_else(fail)?;
    let mut drawn = units.min(*stock);
    pop.consumption
        .stock_spoilage
        .transfer(&mut age, key, *stock, drawn, 0, 1)
        .ok_or_else(fail)?;
    *stock -= drawn;
    for building in &mut place.buildings {
        let held = account(building, slot, good)?;
        let part = held.min(units - drawn);
        if part == 0 {
            continue;
        }
        let ages = &mut building.recipe_state.account_spoilage;
        if let Some(source) = ages.get_mut(&owner) {
            source
                .transfer(&mut age, key, held, part, drawn, 1)
                .ok_or_else(fail)?;
            if source.is_empty() {
                ages.remove(&owner);
            }
        }
        debit_storehouse(building, Some(slot), good, part)?;
        drawn += part;
    }
    if drawn == units { Ok(age) } else { Err(fail()) }
}

/// After a step moved people out of a pop and settled its place's owners: if nobody is left in the pop, its unstarted trade jobs end and
/// what the movers could not take passes on. Returns the units of each good that ended jobs put in the place's stores and those that
/// nothing took, for the step's own account of its stock. An error can leave the place half changed, so the caller passes a staged one.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn pass_on_after_move(
    rules: &Rules,
    place: &mut PlaceState,
    slot: usize,
) -> Result<[Vec<u64>; 2], DataError> {
    let pop = place.pops.get(slot).ok_or_else(fail)?;
    if !nobody_left(pop) || holds_nothing(place, slot) {
        return Ok([vec![0; rules.goods.len()], vec![0; rules.goods.len()]]);
    }
    check_lengths(rules, place, slot)?;
    let returned = crate::trade_data::end_unstarted_jobs(rules, place, slot)?;
    let lost = pass_on_left_assets(rules, place, slot)?;
    Ok([returned.unwrap_or_else(|| vec![0; lost.len()]), lost])
}

/// Passes on what a pop with nobody left still holds at its place: its free vehicles as a dead pop's at the release of its estate, then
/// its goods, in store and on account, by the overflow route. Returns the units of each good that nothing took, which the place's
/// counters record as lost. An error can leave the place half changed.
pub(crate) fn pass_on_left_assets(
    rules: &Rules,
    place: &mut PlaceState,
    slot: usize,
) -> Result<Vec<u64>, DataError> {
    crate::dated_alms::release_vehicles(rules, place, slot)
        .map_err(|problem| missing_data("last_person.vehicles".into(), problem))?;
    // Who moved has taken the opened trusses and sacks along. Nobody looks after what the dead leave.
    throw_away(place, slot);
    let alms = crate::food_plan::alms::alms_day_of(rules, place)?;
    let mut lost = vec![0; rules.goods.len()];
    for (good, lost) in lost.iter_mut().enumerate() {
        let units = held(place, slot, good)?;
        if units == 0 {
            continue;
        }
        let mut age = draw(place, slot, good, units)?;
        *lost = route_past_account(
            rules,
            &alms,
            &crate::LiveCaps,
            &mut place.pops,
            &mut place.buildings,
            slot,
            good,
            units,
            &mut age,
        )?;
        crate::record_loss(rules, place, slot, good, *lost)?;
    }
    Ok(lost)
}

/// Move the goods, balances and claims associated with a selected moving group.
///
/// # Errors
/// Returns an error for places that do not fit the rules, or if a sum overflows.
///
/// # Panics
/// Panics if a place or a pop does not exist.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The original and destination accounts move together for one selected group."
)]
pub fn transfer_movement_assets(
    rules: &Rules,
    places: &mut [PlaceState],
    source_place_index: usize,
    source_pop_index: usize,
    destination_place_index: usize,
    destination_pop_index: usize,
    source_snapshot: &PopState,
    moved_people: u64,
    source_heads_removed: u64,
    source_size: u64,
) -> Result<(), DataError> {
    if source_heads_removed == source_size {
        end_worked_days(&mut places[source_place_index], source_pop_index)?;
    }
    transfer_wage_claims(
        &mut places[source_place_index],
        source_pop_index,
        (source_place_index == destination_place_index).then_some(destination_pop_index),
        source_heads_removed,
        source_size,
    )?;

    follow(
        rules,
        places,
        [
            (source_place_index, source_pop_index),
            (destination_place_index, destination_pop_index),
        ],
        &mut source_snapshot.consumption.open_feed.clone(),
        moved_people,
        source_size,
    )?;

    let fuel_before = fuel_holding(
        rules,
        &source_snapshot.stock,
        source_snapshot.consumption.hearth_milli,
    )?;
    let mut fuel_moved = 0_u128;
    for good_index in 0..rules.goods.len() {
        let offered = scaled_share(source_snapshot.stock[good_index], moved_people, source_size)?;
        let unaccepted = receive_pop(
            rules,
            &mut places[destination_place_index].pops[destination_pop_index],
            good_index,
            offered,
        )?;
        let accepted = offered - unaccepted;
        let key = u32::try_from(good_index)
            .map_err(|_| missing_data("movement.spoilage".into(), "good index overflow"))?;
        let source = &places[source_place_index].pops[source_pop_index];
        let destination = &places[destination_place_index].pops[destination_pop_index];
        let mut source_age = source.consumption.stock_spoilage.clone();
        let mut destination_age = destination.consumption.stock_spoilage.clone();
        let destination_before = destination.stock[good_index]
            .checked_sub(accepted)
            .ok_or_else(|| missing_data("movement.spoilage".into(), "invalid receipt"))?;
        source_age
            .transfer(
                &mut destination_age,
                key,
                source.stock[good_index],
                accepted,
                destination_before,
                1,
            )
            .ok_or_else(|| missing_data("movement.spoilage".into(), "invalid stock age"))?;
        places[source_place_index].pops[source_pop_index]
            .consumption
            .stock_spoilage = source_age;
        places[destination_place_index].pops[destination_pop_index]
            .consumption
            .stock_spoilage = destination_age;
        fuel_moved = fuel_moved
            .checked_add(rules.goods[good_index].category_supplied("fuel", u128::from(accepted)))
            .ok_or_else(|| missing_data("movement.fuel".to_owned(), "fuel moved overflow"))?;
        places[source_place_index].pops[source_pop_index].stock[good_index] -= accepted;
    }
    // Open food remains edible during a move and follows the moving people.
    if !source_snapshot.consumption.pantry_kcal.is_empty() {
        if source_snapshot.consumption.pantry_kcal.len() != rules.goods.len() {
            return Err(missing_data(
                "movement.food".into(),
                "pantry dimensions do not match goods",
            ));
        }
        let destination = &mut places[destination_place_index].pops[destination_pop_index]
            .consumption
            .pantry_kcal;
        if destination.is_empty() {
            *destination = vec![0; rules.goods.len()];
        }
        if destination.len() != rules.goods.len() {
            return Err(missing_data(
                "movement.food".into(),
                "destination pantry dimensions do not match goods",
            ));
        }
        let mut shares = Vec::with_capacity(rules.goods.len());
        for (good, &amount) in source_snapshot.consumption.pantry_kcal.iter().enumerate() {
            let share = scaled_share(amount, moved_people, source_size)?;
            destination[good] = destination[good]
                .checked_add(share)
                .ok_or_else(|| missing_data("movement.food".into(), "pantry overflow"))?;
            shares.push(share);
        }
        let source = &mut places[source_place_index].pops[source_pop_index]
            .consumption
            .pantry_kcal;
        for (amount, share) in source.iter_mut().zip(shares) {
            *amount -= share;
        }
        for (good, &before) in source_snapshot.consumption.pantry_kcal.iter().enumerate() {
            let share = scaled_share(before, moved_people, source_size)?;
            let key = u32::try_from(good)
                .map_err(|_| missing_data("movement.spoilage".into(), "good index overflow"))?;
            let source = &places[source_place_index].pops[source_pop_index];
            let destination = &places[destination_place_index].pops[destination_pop_index];
            let mut source_age = source.consumption.pantry_spoilage.clone();
            let mut destination_age = destination.consumption.pantry_spoilage.clone();
            let destination_before = destination.consumption.pantry_kcal[good]
                .checked_sub(share)
                .ok_or_else(|| {
                    missing_data("movement.spoilage".into(), "invalid pantry receipt")
                })?;
            source_age
                .transfer(
                    &mut destination_age,
                    key,
                    before,
                    share,
                    destination_before,
                    1,
                )
                .ok_or_else(|| missing_data("movement.spoilage".into(), "invalid pantry age"))?;
            places[source_place_index].pops[source_pop_index]
                .consumption
                .pantry_spoilage = source_age;
            places[destination_place_index].pops[destination_pop_index]
                .consumption
                .pantry_spoilage = destination_age;
        }
    }
    let source_slot = (source_place_index, source_pop_index);
    let destination_slot = (destination_place_index, destination_pop_index);
    let staying = source_size.saturating_sub(moved_people);
    for (slot, kcal) in shares(
        source_snapshot.consumption.night_soil_kcal,
        vec![(source_slot, staying), (destination_slot, moved_people)],
    )? {
        if slot == source_slot {
            places[slot.0].pops[slot.1].consumption.night_soil_kcal = kcal;
        } else {
            crate::dated_alms::arrive(rules, &mut places[slot.0], slot.1, kcal)?;
        }
    }
    let salt_share = scaled_share(
        source_snapshot.consumption.salt_pantry_milli,
        moved_people,
        source_size,
    )?;
    places[source_place_index].pops[source_pop_index]
        .consumption
        .salt_pantry_milli -= salt_share;
    let destination_salt = &mut places[destination_place_index].pops[destination_pop_index]
        .consumption
        .salt_pantry_milli;
    *destination_salt = destination_salt
        .checked_add(salt_share)
        .ok_or_else(|| missing_data("movement.salt".into(), "pantry overflow"))?;
    if fuel_before > 0 && fuel_moved > 0 {
        let share = u128::from(source_snapshot.consumption.comfort_milli)
            .checked_mul(fuel_moved)
            .ok_or_else(|| missing_data("movement.fuel".to_owned(), "set-aside share overflow"))?
            / fuel_before;
        let share = u64::try_from(share)
            .map_err(|_| missing_data("movement.fuel".to_owned(), "set-aside share exceeds u64"))?;
        places[source_place_index].pops[source_pop_index]
            .consumption
            .comfort_milli -= share;
        let destination = &mut places[destination_place_index].pops[destination_pop_index];
        destination.consumption.comfort_milli = destination
            .consumption
            .comfort_milli
            .checked_add(share)
            .ok_or_else(|| missing_data("movement.fuel".to_owned(), "set-aside overflow"))?;
        let destination_holding = fuel_holding(
            rules,
            &destination.stock,
            destination.consumption.hearth_milli,
        )?;
        destination.consumption.comfort_milli = u64::try_from(
            u128::from(destination.consumption.comfort_milli).min(destination_holding),
        )
        .expect("bounded by u64");
        let source = &mut places[source_place_index].pops[source_pop_index];
        let source_holding = fuel_holding(rules, &source.stock, source.consumption.hearth_milli)?;
        source.consumption.comfort_milli =
            u64::try_from(u128::from(source.consumption.comfort_milli).min(source_holding))
                .expect("bounded by u64");
    }
    let food_niceties = scaled_share(
        source_snapshot.consumption.food_niceties_centi,
        moved_people,
        source_size,
    )?;
    places[source_place_index].pops[source_pop_index]
        .consumption
        .food_niceties_centi -= food_niceties;
    let destination_food_niceties = &mut places[destination_place_index].pops
        [destination_pop_index]
        .consumption
        .food_niceties_centi;
    *destination_food_niceties = destination_food_niceties
        .checked_add(food_niceties)
        .ok_or_else(|| missing_data("movement.balance".to_owned(), "food niceties overflow"))?;
    for (source_balance, destination_balance) in [
        (source_snapshot.consumption.necessities_centi, 0_u8),
        (source_snapshot.consumption.niceties_centi, 1),
        (source_snapshot.consumption.luxuries_centi, 2),
    ] {
        let share = scaled_share(source_balance, moved_people, source_size)?;
        match destination_balance {
            0 => {
                let balance = &mut places[destination_place_index].pops[destination_pop_index]
                    .consumption
                    .necessities_centi;
                *balance = balance
                    .checked_add(share)
                    .ok_or_else(|| missing_data("movement.balance".to_owned(), "needs overflow"))?;
                places[source_place_index].pops[source_pop_index]
                    .consumption
                    .necessities_centi -= share;
            }
            1 => {
                let balance = &mut places[destination_place_index].pops[destination_pop_index]
                    .consumption
                    .niceties_centi;
                *balance = balance.checked_add(share).ok_or_else(|| {
                    missing_data("movement.balance".to_owned(), "niceties overflow")
                })?;
                places[source_place_index].pops[source_pop_index]
                    .consumption
                    .niceties_centi -= share;
            }
            _ => {
                let balance = &mut places[destination_place_index].pops[destination_pop_index]
                    .consumption
                    .luxuries_centi;
                *balance = balance.checked_add(share).ok_or_else(|| {
                    missing_data("movement.balance".to_owned(), "luxuries overflow")
                })?;
                places[source_place_index].pops[source_pop_index]
                    .consumption
                    .luxuries_centi -= share;
            }
        }
    }
    for building_index in 0..places[source_place_index].buildings.len() {
        let Some(snapshot) = places[source_place_index].buildings[building_index]
            .storehouse_accounts
            .as_ref()
            .and_then(|accounts| accounts.pops.get(source_pop_index))
            .cloned()
        else {
            continue;
        };
        for (good_index, amount) in snapshot.into_iter().enumerate() {
            let offered = scaled_share(amount, moved_people, source_size)?;
            let unaccepted = receive_pop(
                rules,
                &mut places[destination_place_index].pops[destination_pop_index],
                good_index,
                offered,
            )?;
            let accepted = offered - unaccepted;
            let good = u32::try_from(good_index)
                .map_err(|_| missing_data("movement.spoilage".into(), "good index overflow"))?;
            let owner = u32::try_from(source_pop_index)
                .map_err(|_| missing_data("movement.spoilage".into(), "pop index overflow"))?;
            let mut source_age = places[source_place_index].buildings[building_index]
                .recipe_state
                .account_spoilage
                .get(&owner)
                .cloned()
                .unwrap_or_default();
            let mut destination_age = places[destination_place_index].pops[destination_pop_index]
                .consumption
                .stock_spoilage
                .clone();
            let before = places[destination_place_index].pops[destination_pop_index].stock
                [good_index]
                .checked_sub(accepted)
                .ok_or_else(|| {
                    missing_data("movement.spoilage".into(), "invalid account receipt")
                })?;
            source_age
                .transfer(&mut destination_age, good, amount, accepted, before, 1)
                .ok_or_else(|| missing_data("movement.spoilage".into(), "invalid account age"))?;
            let building = &mut places[source_place_index].buildings[building_index];
            if source_age.is_empty() {
                building.recipe_state.account_spoilage.remove(&owner);
            } else {
                building
                    .recipe_state
                    .account_spoilage
                    .insert(owner, source_age);
            }
            let account = building
                .storehouse_accounts
                .as_mut()
                .and_then(|accounts| accounts.pops.get_mut(source_pop_index))
                .ok_or_else(|| missing_data("movement.account".into(), "source account missing"))?;
            account[good_index] -= accepted;
            building.stock[good_index] = building.stock[good_index]
                .checked_sub(accepted)
                .ok_or_else(|| {
                    missing_data(
                        "movement.account".to_owned(),
                        "physical storehouse stock underflow",
                    )
                })?;
            places[destination_place_index].pops[destination_pop_index]
                .consumption
                .stock_spoilage = destination_age;
        }
    }

    let clothing = scaled_share(
        source_snapshot.clothing_state.balance_tenths,
        moved_people,
        source_size,
    )?;
    places[source_place_index].pops[source_pop_index]
        .clothing_state
        .balance_tenths = places[source_place_index].pops[source_pop_index]
        .clothing_state
        .balance_tenths
        .checked_sub(clothing)
        .ok_or_else(|| missing_data("movement.clothing".into(), "source balance underflow"))?;
    let target = &mut places[destination_place_index].pops[destination_pop_index]
        .clothing_state
        .balance_tenths;
    *target = target
        .checked_add(clothing)
        .ok_or_else(|| missing_data("movement.clothing".into(), "destination balance overflow"))?;
    Ok(())
}
