//! Movement assets.

use std::collections::BTreeSet;

use super::{
    Canonical, CanonicalError, DataError, PlaceState, PopState, Reader, Rules,
    daily_production::{self, JobDays},
    fuel, missing_data, ore_claims, receive_pop, resolve_owner_shares_for, scaled_share,
};

/// A source record as identified when the building decided to move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedSource {
    /// Stable record number at the decision.
    pub number: u32,
    /// Source method index at the decision.
    pub method: u32,
    /// Source ground at the decision.
    pub ground: Option<String>,
}

/// The new levels of one method in a move, beside those of its target (CK-776).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedLevels {
    /// The method index.
    pub method: u32,
    /// Ground for each new level.
    pub grounds: Vec<Option<String>>,
    /// Ore claims planned for each new level, empty for other methods.
    pub ore_claims: Vec<ore_claims::SavedOreClaim>,
}

/// A move saved between its decision day and the next first of the month.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedMove {
    /// Ore claims planned for each destination, empty for other methods.
    pub ore_claims: Vec<ore_claims::SavedOreClaim>,
    /// The building's record version at the decision.
    pub records_version: u64,
    /// The source records selected for replacement.
    pub sources: Vec<PlannedSource>,
    /// The destination method index.
    pub target: u32,
    /// Destination ground for each new level.
    pub grounds: Vec<Option<String>>,
    /// The new levels of other work that feed the destination's, placed with them or not at all (CK-776).
    pub feeders: Vec<PlannedLevels>,
    /// A downsize instead of a move (CK-541 §3.5): the record numbers it removes, in the order the look saved. The unused
    /// units go first and are not listed. A downsize has no sources, target or grounds.
    pub downsize: Option<Vec<u32>>,
}

impl Canonical for PlannedSource {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.number.encode(out)?;
        self.method.encode(out)?;
        self.ground.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            number: u32::decode(input)?,
            method: u32::decode(input)?,
            ground: Option::<String>::decode(input)?,
        })
    }
}

impl Canonical for PlannedLevels {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.method.encode(out)?;
        self.grounds.encode(out)?;
        self.ore_claims.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            method: u32::decode(input)?,
            grounds: Vec::<Option<String>>::decode(input)?,
            ore_claims: Vec::decode(input)?,
        })
    }
}

impl Canonical for PlannedMove {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.records_version.encode(out)?;
        self.sources.encode(out)?;
        self.target.encode(out)?;
        self.grounds.encode(out)?;
        self.ore_claims.encode(out)?;
        self.feeders.encode(out)?;
        self.downsize.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            records_version: u64::decode(input)?,
            sources: Vec::<PlannedSource>::decode(input)?,
            target: u32::decode(input)?,
            grounds: Vec::<Option<String>>::decode(input)?,
            ore_claims: Vec::decode(input)?,
            feeders: Vec::<PlannedLevels>::decode(input)?,
            downsize: Option::<Vec<u32>>::decode(input)?,
        })
    }
}

/// Move the goods, balances and claims associated with a selected moving group.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The original and destination accounts move together for one selected group."
)]
pub(crate) fn transfer_movement_assets(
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

    crate::stored_feed::follow(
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

    let fuel_before = fuel::fuel_holding(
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
    for (slot, kcal) in crate::night_soil::shares(
        source_snapshot.consumption.night_soil_kcal,
        vec![(source_slot, staying), (destination_slot, moved_people)],
    )? {
        if slot == source_slot {
            places[slot.0].pops[slot.1].consumption.night_soil_kcal = kcal;
        } else {
            crate::night_soil::arrive(rules, &mut places[slot.0], slot.1, kcal)?;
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
        let destination_holding = fuel::fuel_holding(
            rules,
            &destination.stock,
            destination.consumption.hearth_milli,
        )?;
        destination.consumption.comfort_milli = u64::try_from(
            u128::from(destination.consumption.comfort_milli).min(destination_holding),
        )
        .expect("bounded by u64");
        let source = &mut places[source_place_index].pops[source_pop_index];
        let source_holding =
            fuel::fuel_holding(rules, &source.stock, source.consumption.hearth_milli)?;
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

pub(super) fn transfer_wage_claims(
    place: &mut PlaceState,
    source: usize,
    destination: Option<usize>,
    moved: u64,
    size: u64,
) -> Result<(), DataError> {
    let source_slot = u32::try_from(source)
        .map_err(|_| missing_data("movement.claim".into(), "source slot exceeds u32"))?;
    let destination_slot = destination
        .map(u32::try_from)
        .transpose()
        .map_err(|_| missing_data("movement.claim".into(), "destination slot exceeds u32"))?;
    let mut ownership = place.buildings.clone();
    for index in 0..place.buildings.len() {
        let building = &place.buildings[index];
        if !building.wage_arrears.contains_key(&source_slot)
            && !building.wage_current.contains_key(&source_slot)
        {
            continue;
        }
        let destination_owns = if let Some(pop) = destination {
            resolve_owner_shares_for(&place.pops, &mut ownership, index)?
                .get(pop)
                .copied()
                .unwrap_or(0)
                > 0
        } else {
            false
        };
        let building = &mut place.buildings[index];
        let mut claims_moved = 0_u64;
        for claims in [&mut building.wage_arrears, &mut building.wage_current] {
            let Some(amount) = claims.get(&source_slot).copied() else {
                continue;
            };
            let share = scaled_share(amount, moved, size)?;
            claims_moved = claims_moved
                .checked_add(share)
                .ok_or_else(|| missing_data("movement.claim".into(), "claims overflow"))?;
            if share == amount {
                claims.remove(&source_slot);
            } else {
                claims.insert(source_slot, amount - share);
            }
            if let Some(slot) = destination_slot.filter(|_| !destination_owns && share > 0) {
                let entry = claims.entry(slot).or_default();
                *entry = entry.checked_add(share).ok_or_else(|| {
                    missing_data("movement.claim".into(), "destination claim overflow")
                })?;
            }
        }
        // What the home has drawn of its pay goes with its claims (CK-796).
        let heir = destination_slot.filter(|_| !destination_owns);
        let worked = &place.trade.worked_days_millionths;
        crate::workers_part::claims_moved(
            building,
            worked,
            index,
            (source_slot, heir),
            claims_moved,
        )
        .ok_or_else(|| missing_data("movement.claim".into(), "worth drawn overflow"))?;
    }
    Ok(())
}

fn days_fail() -> DataError {
    missing_data(
        "movement.worked_days".into(),
        "invalid slot or arithmetic of worked days",
    )
}

/// Takes the days worked this month by the pop in a slot off the place's books.
fn take_worked_days(place: &mut PlaceState, slot: u32) -> JobDays {
    let worked = &mut place.trade.worked_days_millionths;
    let (days, others) = std::mem::take(worked)
        .into_iter()
        .partition(|((_, pop, _), _)| *pop == slot);
    *worked = others;
    days
}

/// Everyone is about to leave a pop to work elsewhere. The days they worked this month end, as at a death, and so does the worth they drew
/// against them, by the measure of a saved claim that leaves the place. The rest of that worth is left to go with their saved claims.
pub(crate) fn end_worked_days(place: &mut PlaceState, pop: usize) -> Result<(), DataError> {
    let slot = u32::try_from(pop).map_err(|_| days_fail())?;
    let days = take_worked_days(place, slot);
    let buildings: BTreeSet<u32> = days.keys().map(|(building, _, _)| *building).collect();
    for building in buildings {
        let index = usize::try_from(building).map_err(|_| days_fail())?;
        let building = place.buildings.get_mut(index).ok_or_else(days_fail)?;
        if !building.workers_part.drawn.contains_key(&slot) {
            continue;
        }
        let month_days = building.workers_part.month_days.into();
        let offers = &building.wage_offers;
        let earned = daily_production::worked_pay(&days, offers, index, pop, month_days)
            .ok_or_else(days_fail)?;
        let left = &place.trade.worked_days_millionths;
        crate::workers_part::claims_moved(building, left, index, (slot, None), earned)
            .ok_or_else(days_fail)?;
    }
    Ok(())
}

/// The last person of a pop goes to `destination`, or to another place if there is none. The days they worked and all the worth they drew
/// go where [`transfer_wage_claims`], which comes next, takes their claims.
pub(super) fn transfer_last_work(
    place: &mut PlaceState,
    source: usize,
    destination: Option<usize>,
) -> Result<(), DataError> {
    let slot = u32::try_from(source).map_err(|_| days_fail())?;
    let days = take_worked_days(place, slot);
    let mut ownership = place.buildings.clone();
    for index in 0..place.buildings.len() {
        let building = u32::try_from(index).map_err(|_| days_fail())?;
        let mut rows = days.iter().filter(|(row, _)| row.0 == building).peekable();
        let drawn = place.buildings[index].workers_part.drawn.remove(&slot);
        let (Some(pop), true) = (destination, drawn.is_some() || rows.peek().is_some()) else {
            continue;
        };
        if resolve_owner_shares_for(&place.pops, &mut ownership, index)?.get(pop) != Some(&0) {
            continue;
        }
        let heir = u32::try_from(pop).map_err(|_| days_fail())?;
        if let Some(drawn) = drawn {
            let total = place.buildings[index].workers_part.drawn.entry(heir);
            let total = total.or_default();
            *total = total.checked_add(drawn).ok_or_else(days_fail)?;
        }
        for ((_, _, job), &amount) in rows {
            let worked = &mut place.trade.worked_days_millionths;
            let total = worked.entry((building, heir, job.clone())).or_default();
            // The load check takes no longer row.
            *total = total
                .checked_add(amount)
                .filter(|&total| total <= crate::trade_data::MOST_DAYS_AWAY * 1_000_000)
                .ok_or_else(days_fail)?;
        }
    }
    Ok(())
}
