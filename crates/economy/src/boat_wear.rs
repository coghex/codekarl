//! The wear of the boats that levels cutting across the water hold (CK-741).
//!
//! A level counts the staffed days its boat has worked since the last wear was paid. On the 1st of a month it pays, from its
//! building's stock, for every whole interval of its boat's kind; a level that cannot pay stays home until it can.

use std::collections::BTreeMap;

use ck_sim::Date;
use ck_sim::exact_ratio::ExactRatio;

use crate::{
    BuildingState, DataError, EconomyState, LandCounts, LevelRecord, Method, PlaceState, Rules,
    missing_data,
};

/// The longest round trip that a level's boat makes, in thousandths of an hour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoatWay {
    /// On the water, out empty and back full.
    pub under_way: u64,
    /// From one start to the next: under way, loading, landing and the rest at home.
    pub cycle: u64,
}

/// What a level's record keeps of its boat's wear.
#[derive(Clone, Debug)]
pub struct BoatWear {
    /// Staffed days since the boat's wear was last paid.
    pub(crate) days: ExactRatio,
    /// The boat's way. It is worked out from the level's cells, is not saved and does not participate in state equality.
    pub(crate) way: Option<BoatWay>,
}

impl PartialEq for BoatWear {
    fn eq(&self, other: &Self) -> bool {
        self.days == other.days
    }
}

impl Eq for BoatWear {}

impl Default for BoatWear {
    fn default() -> Self {
        Self {
            days: ExactRatio::ZERO,
            way: None,
        }
    }
}

impl LevelRecord {
    /// Adds a day's staffed days to its boat's balance in whole millionths, rounded down. Exact, a balance that is never cleared would gather the
    /// fractions of every day of repair for years, until no save could hold it.
    /// A level without a boat keeps none, nor does one whose boat goes no metres, or whose land the caller never gave.
    pub(crate) fn add_boat_day(&mut self, staffed: &ExactRatio) {
        if self.boat.is_none() || self.boat_wear.way.is_none_or(|way| way.under_way == 0) {
            return;
        }
        let micro = (staffed * ExactRatio::from(MICRO)).floor();
        self.boat_wear.days += micro / ExactRatio::from(MICRO);
    }
}

/// The parts of a staffed day that a balance counts.
const MICRO: u64 = 1_000_000;

/// The hour of the economy's day. A save of that hour is of the moment before it.
const NOON: u8 = 12;

fn fail(problem: &str) -> DataError {
    missing_data("boats.wear".into(), problem)
}

/// The staffed days for which a level's boat uses up one wear of its kind; none for a level without a boat, and for a boat whose
/// way has no metres.
pub(crate) fn due_days(
    rules: &Rules,
    method: &Method,
    record: &LevelRecord,
) -> Result<Option<ExactRatio>, DataError> {
    let Some(kind) = record.boat else {
        return Ok(None);
    };
    let kind = rules
        .vehicles
        .get(kind as usize)
        .ok_or_else(|| fail("a level's boat is of no kind"))?;
    let way = record
        .boat_wear
        .way
        .ok_or_else(|| fail("a level's boat has no way"))?;
    let places = record
        .all_places(method)
        .ok_or_else(|| fail("places overflow"))?;
    if way.under_way == 0 || places == 0 {
        return Ok(None);
    }
    let worked = u128::from(kind.wear_hours(rules))
        .checked_mul(u128::from(places))
        .and_then(|value| value.checked_mul(u128::from(way.cycle)))
        .ok_or_else(|| fail("interval overflow"))?;
    Ok(Some(ExactRatio::from_unsigned(
        worked,
        24 * u128::from(way.under_way),
    )))
}

/// Whether a level's boat owes wear. After the settling of the 1st the level is then in arrears.
///
/// # Errors
/// Returns an error if the level has no boat that the rules know.
pub fn owes(rules: &Rules, method: &Method, record: &LevelRecord) -> Result<bool, DataError> {
    Ok(!record.boat_wear.days.is_zero()
        && due_days(rules, method, record)?.is_some_and(|due| record.boat_wear.days >= due))
}

/// Pays the wear that is due on the 1st, in the order of the buildings and of their levels, and adds what it took to `taken`.
pub(crate) fn settle(
    rules: &Rules,
    place: &mut PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
    taken: &mut [u64],
) -> Result<(), DataError> {
    for (index, building) in place.buildings.iter_mut().enumerate() {
        if building
            .level_records
            .iter()
            .all(|record| record.boat.is_none() || record.boat_wear.days.is_zero())
        {
            continue;
        }
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(|| fail("unknown building"))?;
        for level in 0..building.level_records.len() {
            let record = &building.level_records[level];
            if record.boat_wear.days.is_zero() {
                continue;
            }
            let method = definition
                .methods
                .get(record.method as usize)
                .ok_or_else(|| fail("unknown method"))?;
            let Some((due, kind)) = due_days(rules, method, record)?.zip(record.boat) else {
                continue;
            };
            let wear = &rules.vehicles[kind as usize].wear;
            let good = crate::trade_data::good_index(rules, &wear.good)?;
            let locked = u32::try_from(good)
                .ok()
                .and_then(|good| locks.building_good_split(index, good))
                .ok_or_else(|| fail("invalid building locks"))?;
            while building.level_records[level].boat_wear.days >= due {
                if !take_whole(building, good, wear.units, locked)? {
                    break;
                }
                building.level_records[level].boat_wear.days -= &due;
                taken[good] = taken[good]
                    .checked_add(wear.units)
                    .ok_or_else(|| fail("total overflow"))?;
            }
        }
    }
    Ok(())
}

/// Takes whole units that no estate and no repair holds, or nothing where there are too few.
fn take_whole(
    building: &mut BuildingState,
    good: usize,
    units: u64,
    locked: crate::daily_production::HoldSplit,
) -> Result<bool, DataError> {
    let invalid = || fail("invalid building stock");
    let communal = building.storehouse_accounts.is_some();
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |accounts| &accounts.communal)
        .get(good)
        .copied()
        .ok_or_else(invalid)?;
    let held = locked.old.checked_add(locked.made).ok_or_else(invalid)?;
    if physical.checked_sub(held).ok_or_else(invalid)? < units {
        return Ok(false);
    }
    let id = u32::try_from(good).map_err(|_| invalid())?;
    let ages = if communal {
        &mut building.recipe_state.communal_spoilage
    } else {
        &mut building.recipe_state.stock_spoilage
    };
    let mut used = crate::spoilage::Ages::default();
    ages.transfer(&mut used, id, physical, units, 0, 1)
        .ok_or_else(invalid)?;
    crate::daily_production::debit_building(
        building,
        good,
        units,
        locked,
        crate::daily_production::DrawSource::Ordinary,
    )
    .ok_or_else(invalid)?;
    Ok(true)
}

/// Works out the way of every level's boat from the level's cells.
///
/// # Errors
/// Identifies the place, building and level whose boat has none.
pub fn set_ways(
    rules: &Rules,
    land_by_place: &BTreeMap<String, LandCounts>,
    state: &mut EconomyState,
) -> Result<(), String> {
    for place in &mut state.places {
        let land = land_by_place.get(&place.id);
        for building in &mut place.buildings {
            set_ways_of(rules, land, building)
                .map_err(|reason| format!("place {} {reason}", place.id))?;
        }
    }
    Ok(())
}

/// Works out the way of every boat of one building.
///
/// # Errors
/// Returns an error for a building or level that the rules do not have, or a way that cannot be worked out.
pub fn set_ways_of(
    rules: &Rules,
    land: Option<&LandCounts>,
    building: &mut BuildingState,
) -> Result<(), String> {
    let kind = &building.kind;
    for record in &mut building.level_records {
        record.boat_wear.way = if record.boat.is_some() {
            let way = way_of(rules, land, kind, record)
                .map_err(|reason| format!("building {kind} level {}: {reason}", record.number))?;
            Some(way)
        } else {
            None
        };
    }
    Ok(())
}

/// Works out the ways still missing in the places whose land is given. The game's start and its loading give every way before the first
/// noon; a caller that runs days on a state of its own need not.
pub(crate) fn fill_ways(
    rules: &Rules,
    land_by_place: &BTreeMap<String, LandCounts>,
    state: &mut EconomyState,
) -> Result<(), DataError> {
    for place in &mut state.places {
        let Some(land) = land_by_place.get(&place.id) else {
            continue;
        };
        for building in &mut place.buildings {
            let kind = &building.kind;
            for record in &mut building.level_records {
                if record.boat.is_some() && record.boat_wear.way.is_none() {
                    record.boat_wear.way =
                        Some(way_of(rules, Some(land), kind, record).map_err(fail)?);
                }
            }
        }
    }
    Ok(())
}

fn way_of(
    rules: &Rules,
    land: Option<&LandCounts>,
    kind: &str,
    record: &LevelRecord,
) -> Result<BoatWay, &'static str> {
    let method = rules
        .buildings
        .iter()
        .find(|item| item.id == *kind)
        .and_then(|item| item.methods.get(record.method as usize))
        .ok_or("unknown method")?;
    crate::ore_claims::standing_way(rules, land, method, record)
}

/// Refuses a loaded balance that no game reaches by `now`: a noon adds at most a day for each place, and the 1st's settling leaves
/// a working level less than one wear.
///
/// # Errors
/// Identifies the place, building and level.
pub fn validate(rules: &Rules, state: &EconomyState, now: Date) -> Result<(), String> {
    let noons = noons_since_settling(now)?;
    for place in &state.places {
        for building in &place.buildings {
            let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind)
            else {
                continue;
            };
            for record in &building.level_records {
                let refuse = |reason: &str| {
                    format!(
                        "place {} building {} level {}: {reason}",
                        place.id, building.kind, record.number
                    )
                };
                let Some(method) = definition.methods.get(record.method as usize) else {
                    continue;
                };
                if record.boat.is_none() {
                    continue;
                }
                let due =
                    due_days(rules, method, record).map_err(|error| refuse(&error.problem))?;
                let Some(due) = due else {
                    if record.boat_wear.days.is_zero() {
                        continue;
                    }
                    return Err(refuse("a boat that goes no way has worked"));
                };
                if !counts_in(&record.boat_wear.days, &due) {
                    return Err(refuse(
                        "its boat's days are no sum of whole millionths and wears",
                    ));
                }
                let days = if record.paused { 31 } else { noons };
                let places = record.all_places(method).unwrap_or(0);
                if record.boat_wear.days >= due + ExactRatio::from(u128::from(days * places)) {
                    return Err(refuse("its boat has worked more days than there were"));
                }
            }
        }
    }
    Ok(())
}

/// Whether a balance is a sum of whole millionths of a day less some number of wears. A longer fraction could outgrow what a later
/// save may hold.
fn counts_in(days: &ExactRatio, due: &ExactRatio) -> bool {
    let parts = due.denom();
    // The smallest common multiple of a million and of the wear's own parts.
    let common = ExactRatio::new(MICRO.into(), parts.clone()).numer() * parts;
    (days * common).is_integer()
}

/// The noons run since the last settling, which is part of the noon of each 1st.
fn noons_since_settling(now: Date) -> Result<u64, String> {
    let noon_done = now.hour > NOON;
    if now.day > 1 || noon_done {
        return Ok(u64::from(now.day) - u64::from(!noon_done));
    }
    let (year, month) = if now.month == 1 {
        (now.year.saturating_sub(1), 12)
    } else {
        (now.year, now.month - 1)
    };
    ck_sim::days_in_month(year, month)
        .map(u64::from)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
pub(crate) mod tests;
