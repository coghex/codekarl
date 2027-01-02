//! What a named person takes along when they join another pop, and where what a pop leaves behind with its last person goes.

use super::{
    BuildingState, DataError, EconomyState, PlaceState, PopState, Rules, SupperState,
    debit_storehouse, missing_data, route_past_account, spoilage, staged_assets, stored_feed,
};

/// A pop's place and slot.
type Slot<'a> = (&'a str, usize);

/// The places and the supper ledger as they were before a pop's assets changed hands.
pub(super) type AssetUndo = Box<(Vec<PlaceState>, SupperState)>;

fn fail() -> DataError {
    missing_data(
        "last_person.assets".into(),
        "holdings do not match the rules, or do not fit",
    )
}

impl EconomyState {
    /// Before the last person of `from` leaves for `to`: ends the unstarted trade jobs of `from`. Returns what the pop holds beside its
    /// goods, and the state to put back; none if the pop holds nothing at all. Nothing changes on an error.
    pub(super) fn prepare_last_person(
        &mut self,
        rules: &Rules,
        from: Slot<'_>,
        to: Slot<'_>,
    ) -> Result<Option<(staged_assets::Snapshot, AssetUndo)>, DataError> {
        let source = &self.places[self.place_at(from.0)?];
        if holds_nothing(source, from.1) {
            return Ok(None);
        }
        let destination = &self.places[self.place_at(to.0)?];
        check_lengths(rules, source, from.1)?;
        check_lengths(rules, destination, to.1)?;
        let kinds = u32::try_from(rules.vehicles.len()).map_err(|_| fail())?;
        if source.prices_milli.len() != rules.goods.len()
            || source.trade.vehicles.iter().any(|row| row.kind >= kinds)
        {
            return Err(fail());
        }
        let snapshot = staged_assets::Snapshot::capture(source, from.1)?.without_goods();
        let before = self.asset_undo(from, to)?;
        self.end_jobs_of_last_person(rules, from.0, from.1)?;
        Ok(Some((snapshot, before)))
    }

    /// The places of both pops and the supper ledger as they are now.
    fn asset_undo(&self, from: Slot<'_>, to: Slot<'_>) -> Result<AssetUndo, DataError> {
        let mut places = vec![self.places[self.place_at(from.0)?].clone()];
        if from.0 != to.0 {
            places.push(self.places[self.place_at(to.0)?].clone());
        }
        Ok(Box::new((places, self.supper.clone())))
    }

    /// Before one of several people of `from` leaves for `to`: the state to put back, or none if they have no unfinished load of night
    /// soil to take a part of (CK-875).
    pub(super) fn prepare_unfinished_load(
        &self,
        from: Slot<'_>,
        to: Slot<'_>,
    ) -> Result<Option<AssetUndo>, DataError> {
        let source = self.places[self.place_at(from.0)?].pops.get(from.1);
        if source.ok_or_else(fail)?.consumption.night_soil_kcal == 0 {
            return Ok(None);
        }
        self.asset_undo(from, to).map(Some)
    }

    /// Once one person of `from` has joined `to` and `staying` people are left: divides the unfinished load of night soil by heads. An
    /// error can leave the economy half changed: the caller puts it back.
    pub(super) fn carry_unfinished_load(
        &mut self,
        rules: &Rules,
        from: Slot<'_>,
        to: Slot<'_>,
        staying: u64,
    ) -> Result<(), DataError> {
        let source = (self.place_at(from.0)?, from.1);
        let destination = (self.place_at(to.0)?, to.1);
        let kcal = self.places[source.0].pops[source.1]
            .consumption
            .night_soil_kcal;
        let pieces = vec![(source, staying), (destination, 1)];
        for (slot, kcal) in crate::night_soil::shares(kcal, pieces)? {
            let place = &mut self.places[slot.0];
            if slot == source {
                place.pops[slot.1].consumption.night_soil_kcal = kcal;
                continue;
            }
            let [made, lost] = crate::night_soil::arrive(rules, place, slot.1, kcal)?;
            self.supper
                .interval_flow(to.0, "made from meals", &made, true)?;
            self.supper
                .interval_flow(to.0, "moved goods lost", &lost, false)?;
        }
        Ok(())
    }

    /// Once the last person of `from` has joined `to`: they bring one vehicle, the goods that one pack and it carry, and the pop's
    /// pantry and balances; the rest passes on at the old place. An error can leave the economy half changed: the caller puts it back.
    pub(super) fn carry_last_person_assets(
        &mut self,
        rules: &Rules,
        from: Slot<'_>,
        to: Slot<'_>,
        mut snapshot: staged_assets::Snapshot,
    ) -> Result<(), DataError> {
        let (source, destination) = (self.place_at(from.0)?, self.place_at(to.0)?);
        let vehicle = best_vehicle(rules, &self.places[source], from.1)?;
        let mut taken = vec![0; rules.goods.len()];
        let mut lost = vec![0; rules.goods.len()];
        for (good, units) in carried_goods(rules, &self.places[source], from.1, vehicle)? {
            let mut age = draw(&mut self.places[source], from.1, good, units)?;
            let place = &mut self.places[destination];
            lost[good] = crate::receive_goods(rules, place, to.1, good, units, &mut age)?;
            taken[good] = units;
        }
        let pantry = snapshot.pop.consumption.pantry_kcal.clone();
        staged_assets::transfer_in_transaction(
            rules,
            self,
            (source, from.1),
            (destination, to.1),
            &mut snapshot,
            1,
        )?;
        self.carry_unfinished_load(rules, from, to, 0)?;
        if let Some(index) = vehicle {
            let mut vehicle = self.places[source].trade.vehicles.remove(index);
            vehicle.pop = u32::try_from(to.1).map_err(|_| fail())?;
            vehicle.back_home();
            // Vehicle numbers are the whole economy's, so it keeps its own; within a place it keeps its row too.
            let vehicles = &mut self.places[destination].trade.vehicles;
            let row = if source == destination {
                index
            } else {
                vehicles.len()
            };
            vehicles.insert(row, vehicle);
        }
        let left_lost = pass_on_left_assets(rules, &mut self.places[source], from.1)?;
        if source != destination {
            self.supper
                .interval_flow(from.0, "goods taken to another place", &taken, false)?;
            self.supper
                .interval_flow(to.0, "goods brought from another place", &taken, true)?;
            self.supper.leaving_pantry(from.0, &pantry)?;
            self.supper.returning_pantry(to.0, &pantry)?;
        }
        for (place, lost) in [(to.0, lost), (from.0, left_lost)] {
            self.supper
                .interval_flow(place, "moved goods lost", &lost, false)?;
        }
        Ok(())
    }

    fn place_at(&self, id: &str) -> Result<usize, DataError> {
        self.places
            .iter()
            .position(|place| place.id == id)
            .ok_or_else(|| missing_data(format!("places.{id}"), "no such place"))
    }
}

/// Whether nobody is left in a pop.
#[must_use]
pub fn nobody_left(pop: &PopState) -> bool {
    pop.workers == 0 && pop.dependents == 0
}

/// Whether a pop has no goods, opened food or feed, balances, trade jobs or vehicles, as every pop when a new game marries its characters.
fn holds_nothing(place: &PlaceState, slot: usize) -> bool {
    let empty = |units: &[u64]| units.iter().all(|units| *units == 0);
    place.pops.get(slot).is_some_and(|pop| {
        let held = &pop.consumption;
        empty(&pop.stock)
            && empty(&held.pantry_kcal)
            && held.open_feed.is_empty()
            && empty(&[
                held.salt_pantry_milli,
                held.necessities_centi,
                held.niceties_centi,
                held.luxuries_centi,
                held.food_niceties_centi,
                held.comfort_milli,
                held.night_soil_kcal,
                pop.clothing_state.balance_tenths,
            ])
    }) && place.buildings.iter().all(|building| {
        let accounts = building.storehouse_accounts.as_ref();
        accounts.is_none_or(|accounts| accounts.pops.get(slot).is_none_or(|row| empty(row)))
            && !stored_feed::has_open(building, slot)
    }) && !place.trade.jobs.iter().any(|job| job.pop as usize == slot)
        && !place
            .trade
            .vehicles
            .iter()
            .any(|vehicle| vehicle.pop as usize == slot)
}

/// Refuses a pop whose store, opened food or accounts do not have one amount for each good, and a storehouse whose stock or communal
/// account does not: the overflow route reads those.
fn check_lengths(rules: &Rules, place: &PlaceState, slot: usize) -> Result<(), DataError> {
    let goods = rules.goods.len();
    let pop = place.pops.get(slot).ok_or_else(fail)?;
    let pantry = pop.consumption.pantry_kcal.len();
    let accounts = place.buildings.iter().all(|building| {
        building
            .storehouse_accounts
            .as_ref()
            .is_none_or(|accounts| {
                [building.stock.len(), accounts.communal.len()] == [goods; 2]
                    && accounts
                        .pops
                        .get(slot)
                        .is_some_and(|row| row.len() == goods)
            })
    });
    if pop.stock.len() == goods && (pantry == 0 || pantry == goods) && accounts {
        Ok(())
    } else {
        Err(fail())
    }
}

/// The row of the free vehicle of a pop, with its whole team, that one person can crew and that carries the most.
fn best_vehicle(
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

/// What a pop has of a good on account in one building.
fn account(building: &BuildingState, slot: usize, good: usize) -> Result<u64, DataError> {
    building
        .storehouse_accounts
        .as_ref()
        .map_or(Ok(0), |accounts| {
            let row = accounts.pops.get(slot).and_then(|row| row.get(good));
            row.copied().ok_or_else(fail)
        })
}

/// What a pop has of a good in its store and on account.
fn held(place: &PlaceState, slot: usize, good: usize) -> Result<u64, DataError> {
    let stock = place.pops.get(slot).and_then(|pop| pop.stock.get(good));
    let mut total = *stock.ok_or_else(fail)?;
    for building in &place.buildings {
        total = total
            .checked_add(account(building, slot, good)?)
            .ok_or_else(fail)?;
    }
    Ok(total)
}

/// The goods and units one person takes: those dearest for their weight first, as many whole units as a pack and the vehicle carry.
fn carried_goods(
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
fn draw(
    place: &mut PlaceState,
    slot: usize,
    good: usize,
    units: u64,
) -> Result<spoilage::Ages, DataError> {
    let key = u32::try_from(good).map_err(|_| fail())?;
    let owner = u32::try_from(slot).map_err(|_| fail())?;
    let mut age = spoilage::Ages::default();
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
pub(super) fn pass_on_left_assets(
    rules: &Rules,
    place: &mut PlaceState,
    slot: usize,
) -> Result<Vec<u64>, DataError> {
    crate::overflow_routes::release_vehicles(rules, place, slot)
        .map_err(|problem| missing_data("last_person.vehicles".into(), problem))?;
    // Who moved has taken the opened trusses and sacks along. Nobody looks after what the dead leave.
    stored_feed::throw_away(place, slot);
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
