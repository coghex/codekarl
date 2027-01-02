//! What a named person takes along when they join another pop, and where what a pop leaves behind with its last person goes.

use super::BuildingState;
use super::DataError;
use super::EconomyState;
use super::PlaceState;
use super::PopState;
use super::Rules;
use super::SupperState;
use super::missing_data;
use super::staged_assets;
use super::stored_feed;

/// A pop's place and slot.
pub type Slot<'a> = (&'a str, usize);

/// The places and the supper ledger as they were before a pop's assets changed hands.
pub(super) type AssetUndo = Box<(Vec<PlaceState>, SupperState)>;

/// The error of holdings that do not match the rules, or do not fit.
#[must_use]
pub fn fail() -> DataError {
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

    /// The index of the place with this id.
    ///
    /// # Errors
    /// Returns an error if there is none.
    pub fn place_at(&self, id: &str) -> Result<usize, DataError> {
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
pub fn holds_nothing(place: &PlaceState, slot: usize) -> bool {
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
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn check_lengths(rules: &Rules, place: &PlaceState, slot: usize) -> Result<(), DataError> {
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

/// What a pop has of a good on account in one building.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn account(building: &BuildingState, slot: usize, good: usize) -> Result<u64, DataError> {
    building
        .storehouse_accounts
        .as_ref()
        .map_or(Ok(0), |accounts| {
            let row = accounts.pops.get(slot).and_then(|row| row.get(good));
            row.copied().ok_or_else(fail)
        })
}

/// What a pop has of a good in its store and on account.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn held(place: &PlaceState, slot: usize, good: usize) -> Result<u64, DataError> {
    let stock = place.pops.get(slot).and_then(|pop| pop.stock.get(good));
    let mut total = *stock.ok_or_else(fail)?;
    for building in &place.buildings {
        total = total
            .checked_add(account(building, slot, good)?)
            .ok_or_else(fail)?;
    }
    Ok(total)
}
