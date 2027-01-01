//! Visiting expeditions, cargo capacity and staged forecasts.

#[cfg(any(test, feature = "test-fixtures"))]
use super::Book;
use crate::herd_condition::{Conditions, Group};
use crate::trade_data::expedition::Expedition;
use crate::{DataError, PlaceState, Rules, missing_data};
#[cfg(any(test, feature = "test-fixtures"))]
use crate::{building_market_sells, live_species, pop_market_holding};
use std::collections::BTreeMap;

/// An expedition waiting at its destination for the noon's exchange, with what it has traded so far (CK-432, r5 3.6 and 3.7).
#[derive(Clone)]
pub(crate) struct Visit {
    /// The home place's index, which the expedition returns to.
    pub(crate) home: usize,
    /// The expedition itself.
    pub(crate) expedition: Expedition,
    /// The trader pop's status in per-mille when noon began (CK-473 rule 5d).
    pub(crate) trader_status_pm: u16,
    /// What it still has to trade, in rules order: its cargo less what it has given.
    pub(crate) cargo: Vec<u64>,
    /// Fleece on unsold live cargo.
    pub(crate) cargo_fleece: BTreeMap<String, u64>,
    /// How the unsold live cargo stands.
    pub(crate) cargo_conditions: Conditions,
    /// What it has traded for so far, in rules order, which is what it will bring home.
    pub(crate) received: Vec<u64>,
    /// Fleece on animals acquired by this visit.
    pub(crate) received_fleece: BTreeMap<String, u64>,
    /// How the acquired animals stand.
    pub(crate) received_conditions: Conditions,
    /// Whether this noon's market filled a trade for the caravan.
    pub(crate) traded_today: bool,
    /// Whether the remaining pool barred a feasible trade.
    pub(crate) pool_barred: bool,
}

/// The most units, up to `most`, for which `fits` holds, where `fits` is not known to hold below the largest amount that does: a
/// first-fit assignment can take three units of a good and refuse two, and the amounts that fit can be runs with gaps between them
/// (11c.2 rule 5 makes the placement depend on the amounts). So the amounts are tried from `most` down, one by one, until one fits:
/// the first to do so is the largest, exactly. No plan holds more than [`crate::trade_data::expedition::MOST_UNITS`] of a good, which bounds the
/// amounts tried; `most` above it is brought down to it.
pub fn max_fitting(most: u128, fits: &dyn Fn(u128) -> bool) -> u128 {
    let most = most.min(u128::from(crate::trade_data::expedition::MOST_UNITS));
    let mut units = most;
    loop {
        if fits(units) {
            return units;
        }
        match units.checked_sub(1) {
            Some(less) => units = less,
            None => return 0,
        }
    }
}

/// The most units of a good any assignment of the expedition could carry, found from what an assignment must give each unit: a unit of
/// a good takes its weight and its space in some carrier, so the units cannot outweigh or outspace all the carriers together (each
/// limit counted only where the good has that size); a live animal driven on land takes none of that but needs its share of a drover.
/// This is a true upper bound for the search, never a guess: it keeps [`max_fitting`] to the amounts that could fit.
pub(crate) fn capacity_bound(rules: &Rules, expedition: &Expedition, good: usize) -> u128 {
    let (weight, space) = (
        u128::from(rules.goods[good].weight_g),
        u128::from(rules.goods[good].volume_ml),
    );
    let people = u128::from(expedition.people());
    let (mut weight_room, mut space_room) = (
        people * u128::from(rules.expedition.pack_g),
        people * u128::from(rules.expedition.pack_ml),
    );
    for vehicle in &expedition.vehicles {
        if let Some(kind) = rules.vehicles.get(vehicle.kind as usize) {
            weight_room += u128::from(kind.carries_g);
            space_room += u128::from(kind.carries_ml);
        }
    }
    let by = |room: u128, each: u128| room.checked_div(each);
    if crate::trade_data::expedition::species_of(rules, good).is_some() {
        // On land it walks, one drover for each `animals_per_drover` of the people; on water it is carried by its weight.
        let driven = people * u128::from(rules.expedition.animals_per_drover);
        return driven.max(by(weight_room, weight).unwrap_or(u128::MAX));
    }
    match (by(weight_room, weight), by(space_room, space)) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => u128::MAX,
    }
}

impl Visit {
    /// A visitor made of an expedition of the pop `expedition.trader` of `home_place` (the place at index `home`).
    /// Carries everything of its home it needs for the noon market (CK-473 rule 5d).
    pub(crate) fn new(
        _rules: &Rules,
        home_place: &PlaceState,
        home: usize,
        expedition: Expedition,
    ) -> Result<Self, DataError> {
        let trader = expedition.trader as usize;
        let pop = home_place.pops.get(trader).ok_or_else(|| {
            missing_data(
                format!("expeditions.{}.trader", expedition.number),
                "expedition trader is outside home pops",
            )
        })?;
        pop.workers
            .checked_add(pop.dependents)
            .ok_or_else(|| missing_data("swap.pop.size".to_owned(), "population size overflow"))?;
        let trader_status_pm = pop.consumption.status_pm;
        let cargo = expedition.cargo.clone();
        let cargo_fleece = expedition.fleece.clone();
        let cargo_conditions = expedition.conditions.clone();
        let received_conditions = expedition.received_conditions.clone();
        let received = expedition.received_live.clone();
        let received_fleece = expedition.received_fleece.clone();
        Ok(Self {
            home,
            expedition,
            trader_status_pm,
            cargo,
            cargo_fleece,
            cargo_conditions,
            received,
            received_fleece,
            received_conditions,
            traded_today: false,
            pool_barred: false,
        })
    }

    /// The unsold animals of a species, whose live good is `good`.
    pub(crate) fn cargo_herd<'a>(
        &'a mut self,
        rules: &'a Rules,
        species: usize,
        good: usize,
    ) -> Group<'a> {
        Group {
            species,
            name: &rules.herd_species[species].animal,
            heads: &mut self.cargo[good],
            fleece: &mut self.cargo_fleece,
            conditions: &mut self.cargo_conditions,
        }
    }

    /// The acquired animals of a species, whose live good is `good`.
    pub(crate) fn received_herd<'a>(
        &'a mut self,
        rules: &'a Rules,
        species: usize,
        good: usize,
    ) -> Group<'a> {
        Group {
            species,
            name: &rules.herd_species[species].animal,
            heads: &mut self.received[good],
            fleece: &mut self.received_fleece,
            conditions: &mut self.received_conditions,
        }
    }
}

/// Takes the goods that trips already under way are to take from a place out of what it could offer, on a copy (r5 3.5 item 9: a
/// forecast moves no goods and reserves none in the game, so this is only for the copy a look works on). Only the goods the place's
/// owners and pops would offer today go: a building's share of its stock that it sells, then each pop's spare above its own target,
/// never what they keep. A storehouse's goods leave its accounts as well as its physical stock, so the copy still passes the market's
/// accounting; the pop's own store goes before its account.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn take_spoken(rules: &Rules, place: &mut PlaceState, spoken: &[u64]) -> Result<(), DataError> {
    let opening = place.prices_milli.clone();
    let mut sells = building_market_sells(rules, place, &opening)?;
    let live = live_species(rules);
    let food = crate::food_lots::PlaceFood::now(rules, place, &opening, None)?;
    for (building, row) in sells.iter_mut().enumerate() {
        for (good, units) in row.iter_mut().enumerate() {
            if crate::food_lots::is_market_food(rules, &live, good) {
                *units = food.offered(building, good);
            }
        }
    }
    let book = Book::new_with(rules, place, &opening, &[])?;
    for (good, units) in spoken.iter().enumerate().take(rules.goods.len()) {
        let mut left = *units;
        if let Some(species) = live[good] {
            // A live animal is offered from a herd above its standard level and from the animals given-up jobs hold (CK-430, 11b.1), never
            // from a stock: the herd and the jobs' animals fall by what is spoken for, within what is on offer.
            for (index, building) in place.buildings.iter_mut().enumerate() {
                let offer = u64::try_from(sells[index][good]).unwrap_or(u64::MAX);
                let Some(&herd) = building.herds.get(species) else {
                    continue;
                };
                let taken = left.min(offer).min(herd);
                building.take_heads(rules, species, taken)?;
                left -= taken;
            }
            for job in place
                .trade
                .jobs
                .iter_mut()
                .filter(|job| job.given_up.is_some())
            {
                let taken = left.min(job.animals[species]);
                job.herd(rules, species).take(taken)?;
                left -= taken;
            }
            continue;
        }
        for (index, building) in place.buildings.iter_mut().enumerate() {
            if left == 0 {
                break;
            }
            let offer = u64::try_from(sells[index][good]).unwrap_or(u64::MAX);
            let held = building
                .storehouse_accounts
                .as_ref()
                .map_or(building.stock[good], |accounts| accounts.communal[good]);
            let taken = left.min(offer).min(held).min(building.stock[good]);
            building.stock[good] -= taken;
            if let Some(accounts) = &mut building.storehouse_accounts {
                accounts.communal[good] -= taken;
            }
            left -= taken;
        }
        for pop in 0..place.pops.len() {
            if left == 0 {
                break;
            }
            let spare = u64::try_from(book.position(pop, good).spare).unwrap_or(u64::MAX);
            let owed = left.min(spare);
            left -= owed - take_from_pop(place, pop, good, owed);
        }
    }
    Ok(())
}

/// Takes up to `units` of a good out of a pop's holding on a copy: its own store first, then its account in a storehouse (whose physical
/// stock falls with it, so the accounts still balance). Returns how many it could not take.
#[cfg(any(test, feature = "test-fixtures"))]
fn take_from_pop(place: &mut PlaceState, pop: usize, good: usize, units: u64) -> u64 {
    let own = units.min(place.pops[pop].stock[good]);
    place.pops[pop].stock[good] -= own;
    let mut owed = units - own;
    for building in &mut place.buildings {
        if owed == 0 {
            break;
        }
        if let Some(accounts) = &mut building.storehouse_accounts {
            let taken = owed.min(accounts.pops[pop][good]).min(building.stock[good]);
            accounts.pops[pop][good] -= taken;
            building.stock[good] -= taken;
            owed -= taken;
        }
    }
    owed
}

/// Stages the departure of an expedition of the pop `pop` on a copy of its home: what the job gathers from the pop (its cargo and its
/// supplies, as far as it holds them) has left its holding, as it has by the time the expedition stands at the destination, so the visit
/// counts it once, aboard, and not also at home (T45).
///
/// # Errors
/// A holding that cannot be read.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn stage_departure(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    cargo: &[u64],
    supplies: &[u64],
) -> Result<(), DataError> {
    for good in 0..rules.goods.len() {
        let wanted = cargo[good].saturating_add(supplies[good]);
        let held = u64::try_from(pop_market_holding(place, pop, good)?).unwrap_or(u64::MAX);
        take_from_pop(place, pop, good, wanted.min(held));
    }
    Ok(())
}
