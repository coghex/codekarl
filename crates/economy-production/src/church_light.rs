//! Light for services (CK-801): what the lamps of a church burn each day, the month of light it keeps, and the light it has opened.

use std::collections::BTreeMap;

use ck_sim::Date;

use crate::contracts::{PlaceEstateLocks, Resource};
use crate::daily_production::{DrawSource, debit_building};
use crate::food_rules::class_burning_order;
use crate::{BuildingState, DataError, PlaceState, Rules, missing_data};

/// The class of goods that lamps burn.
pub const LIGHT: &str = "light";

/// The people of a choir that one lamp more is lit for.
const PEOPLE_PER_LAMP: u64 = 25;

/// The light a lamp takes in a day from April to September, and in the longer nights of the other months.
const SUMMER: u64 = 24;
const WINTER: u64 = 36;

/// The days of April to September.
const SUMMER_DAYS: u64 = 183;

/// The days of light a church keeps.
const DAYS_KEPT: u128 = 30;

fn overflow() -> DataError {
    missing_data("church.light".into(), "light overflow")
}

/// Whether services are held in the building: a church with a level, at work or paused.
pub(crate) fn stands(rules: &Rules, building: &BuildingState) -> bool {
    building.levels > 0
        && !building.abandoned
        && rules
            .buildings
            .iter()
            .any(|kind| kind.id == building.kind && kind.church)
}

/// The lamps of each church of the place that has a choir, by building. The place's clergy, at work or not, are divided equally among its
/// churches, the odd people one each to the first.
///
/// # Errors
/// Returns an error if the staffing is inconsistent.
pub fn lamps(rules: &Rules, place: &PlaceState) -> Result<BTreeMap<usize, u64>, DataError> {
    let churches = (0..place.buildings.len())
        .filter(|&building| stands(rules, &place.buildings[building]))
        .collect::<Vec<_>>();
    if churches.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut clergy = 0_u64;
    for pop in place.pops.iter().filter(|pop| pop.kind == "clergy") {
        clergy = pop
            .workers
            .checked_add(pop.dependents)
            .and_then(|people| clergy.checked_add(people))
            .ok_or_else(overflow)?;
    }
    let count = u64::try_from(churches.len()).map_err(|_| overflow())?;
    Ok(churches
        .into_iter()
        .zip(0..)
        .filter_map(|(building, position)| {
            let choir = clergy / count + u64::from(position < clergy % count);
            (choir > 0).then(|| (building, 1 + choir.div_ceil(PEOPLE_PER_LAMP)))
        })
        .collect())
}

/// The light that lamps take on a day of the month.
///
/// # Errors
/// Returns an error when the light overflows.
pub fn day_need(lamps: u64, month: u8) -> Result<u64, DataError> {
    let each = if (4..=9).contains(&month) {
        SUMMER
    } else {
        WINTER
    };
    lamps.checked_mul(each).ok_or_else(overflow)
}

/// What a church's month of light still lacks, in parts of a unit of light: the year has that many parts as it has days.
#[derive(Debug)]
pub(crate) struct Month {
    left: u128,
    days: u128,
}

impl Month {
    /// Thirty days of what these lamps take in the year, less the light already opened.
    pub(crate) fn new(lamps: u64, opened: u64, year: u16) -> Self {
        let days = if ck_sim::is_leap_year(year.max(1)) {
            366
        } else {
            365
        };
        let year = u128::from(lamps)
            * u128::from(SUMMER_DAYS * SUMMER + (days - SUMMER_DAYS) * WINTER)
            * DAYS_KEPT;
        let days = u128::from(days);
        Self {
            left: year.saturating_sub(u128::from(opened) * days),
            days,
        }
    }

    /// The whole units of a good, each supplying `supply`, that fill what the month lacks.
    pub(crate) fn lacks(&self, supply: u128) -> u128 {
        self.left.div_ceil(supply * self.days)
    }

    /// Counts what the month takes of `free` units of a good.
    fn take(&mut self, supply: u128, free: u64) -> u64 {
        let units = u64::try_from(self.lacks(supply)).map_or(free, |units| units.min(free));
        let light = u128::from(units) * supply * self.days;
        self.left = self.left.saturating_sub(light);
        units
    }
}

/// The units by good that a church keeps for its month out of what is free to it, the first to burn first, and what the month still lacks.
pub(crate) fn kept(
    rules: &Rules,
    building: &BuildingState,
    lamps: u64,
    year: u16,
    prices: &[u64],
    free: impl Fn(usize) -> u64,
) -> (Vec<(usize, u64)>, Month) {
    let mut month = Month::new(lamps, building.recipe_state.church_light, year);
    let goods = class_burning_order(rules, LIGHT, prices)
        .into_iter()
        .map(|(good, supply)| (good, month.take(supply, free(good))))
        .filter(|&(_, units)| units > 0)
        .collect();
    (goods, month)
}

/// What every church of the place keeps for its month, by building and then by good. `free` gives the units of a good in a building that
/// nothing else has spoken for.
///
/// # Errors
/// Returns an error for lamps or a store that cannot be read.
pub fn kept_by_building(
    rules: &Rules,
    place: &PlaceState,
    year: u16,
    prices: &[u64],
    free: impl Fn(usize, usize) -> u64,
) -> Result<BTreeMap<usize, Vec<u64>>, DataError> {
    let mut rows = BTreeMap::new();
    for (index, lamps) in lamps(rules, place)? {
        let building = &place.buildings[index];
        let (goods, _) = kept(rules, building, lamps, year, prices, |good| {
            free(index, good)
        });
        if goods.is_empty() {
            continue;
        }
        let mut row = vec![0; rules.goods.len()];
        for (good, units) in goods {
            row[good] = units;
        }
        rows.insert(index, row);
    }
    Ok(rows)
}

/// What the churches of a place in play keep from the homes, beyond what the buildings protect for their other work.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn kept_from_homes(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
    locks: &PlaceEstateLocks,
    protected: &[Vec<u64>],
) -> Result<BTreeMap<usize, Vec<u64>>, DataError> {
    kept_by_building(rules, place, place.supply_year, prices, |building, good| {
        unlocked(place, locks, building, good)
            .unwrap_or(0)
            .saturating_sub(protected[building][good])
    })
}

fn unlocked(
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    building: usize,
    good: usize,
) -> Option<u64> {
    let key = Resource::Good(u32::try_from(good).ok()?);
    locks.building_available(building, key, place.buildings[building].stock[good])
}

/// The units of a good that a church may burn: neither locked nor kept for the building's other work.
fn free_to_burn<'a>(
    rules: &Rules,
    place: &'a PlaceState,
    locks: &'a PlaceEstateLocks,
    building: usize,
    prices: &[u64],
) -> Result<impl Fn(usize) -> u64 + 'a, DataError> {
    let plan = if place.buildings[building].level_records.is_empty() {
        None
    } else {
        let view = locks
            .building_supply_view(place, building, rules)
            .ok_or_else(|| missing_data("church.light".into(), "invalid estate locks"))?;
        Some(crate::supply::cached_plan_arc_for_building(
            rules,
            place,
            &view,
            building,
            prices,
            "church.light",
        )?)
    };
    Ok(move |good: usize| {
        let kept = plan.as_ref().map_or(0, |plan| plan.protected[good]);
        unlocked(place, locks, building, good)
            .unwrap_or(0)
            .saturating_sub(kept)
    })
}

/// The goods that would each fill what a church is short of for its month, with the units it would take, the first to burn first.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn orders(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    building: usize,
    lamps: u64,
) -> Result<Vec<(usize, u64)>, DataError> {
    let prices = &place.prices_milli;
    let (_, month) = kept(
        rules,
        &place.buildings[building],
        lamps,
        place.supply_year,
        prices,
        free_to_burn(rules, place, locks, building, prices)?,
    );
    let mut orders = Vec::new();
    for (good, supply) in class_burning_order(rules, LIGHT, prices) {
        let units = u64::try_from(month.lacks(supply)).map_err(|_| overflow())?;
        if units > 0 {
            orders.push((good, units));
        }
    }
    Ok(orders)
}

/// Lights the lamps of every church of the place for a day of play: first from the light already opened, then from the church's own store,
/// its month included, until the lamps are lit or nothing is left. `opened` counts the whole units by good.
///
/// # Errors
/// Returns an error for invalid locks, plans or balances. The place and the count keep what was burned before it.
pub fn burn(
    rules: &Rules,
    place: &mut PlaceState,
    date: Date,
    prices: &[u64],
    locks: &PlaceEstateLocks,
    opened: &mut [u64],
) -> Result<(), DataError> {
    let fail = |problem| missing_data("church.light".into(), problem);
    for (index, lamps) in lamps(rules, place)? {
        let need = day_need(lamps, date.month)?;
        let mut balance = place.buildings[index].recipe_state.church_light;
        let mut taken = Vec::new();
        if balance < need {
            let free = free_to_burn(rules, place, locks, index, prices)?;
            (balance, taken) = open(rules, prices, balance, need, free)?;
        }
        let mut building = place.buildings[index].clone();
        for &(good, units) in &taken {
            let key = u32::try_from(good).map_err(|_| overflow())?;
            let held = building.stock[good];
            building
                .recipe_state
                .stock_spoilage
                .transfer(
                    &mut crate::spoilage::Ages::default(),
                    key,
                    held,
                    units,
                    0,
                    1,
                )
                .ok_or_else(|| fail("invalid age of burned light"))?;
            let locked = locks
                .building_good_split(index, key)
                .ok_or_else(|| fail("invalid building lock"))?;
            debit_building(&mut building, good, units, locked, DrawSource::Ordinary)
                .ok_or_else(|| fail("invalid building stock"))?;
        }
        let mut counts = opened.to_vec();
        for &(good, units) in &taken {
            counts[good] = counts[good].checked_add(units).ok_or_else(overflow)?;
        }
        building.recipe_state.church_light = balance.saturating_sub(need);
        place.buildings[index] = building;
        opened.copy_from_slice(&counts);
    }
    Ok(())
}

/// Opens whole units of light in the order they burn until `balance` reaches `need` or nothing is free: the balance then, and the units
/// opened by good.
///
/// # Errors
/// Returns an error when the light overflows.
pub fn open(
    rules: &Rules,
    prices: &[u64],
    mut balance: u64,
    need: u64,
    free: impl Fn(usize) -> u64,
) -> Result<(u64, Vec<(usize, u64)>), DataError> {
    let mut taken = Vec::new();
    for (good, supply) in class_burning_order(rules, LIGHT, prices) {
        let supply = u64::try_from(supply).map_err(|_| overflow())?;
        let units = need
            .saturating_sub(balance)
            .div_ceil(supply)
            .min(free(good));
        if units > 0 {
            balance = units
                .checked_mul(supply)
                .and_then(|light| balance.checked_add(light))
                .ok_or_else(overflow)?;
            taken.push((good, units));
        }
    }
    Ok((balance, taken))
}

/// Whether a saved balance of opened light is one that a day can leave: less than the largest unit of light, and none where no services are
/// held.
pub(crate) fn valid(rules: &Rules, building: &BuildingState) -> bool {
    let light = building.recipe_state.church_light;
    let most = rules
        .goods
        .iter()
        .map(|good| good.category_supplied(LIGHT, 1));
    light == 0
        || (stands(rules, building) && most.max().is_some_and(|most| u128::from(light) < most))
}
