//! The places and plans of the trade cases: a trip between two places, a farm with workers, and the clock of March 768.

use std::collections::BTreeMap;

use super::PEASANT;
use super::add_building;
use super::good;
use super::sync_levels;
use crate::trade_data::expedition::{
    Delays, Expedition, ExpeditionVehicle, Leg, Mode, Plan, ratio,
};
use crate::{
    EconomyState, Employment, OpeningPeasantReservations, PlaceState, Rules, SupperState,
    TradeCounters, Vehicle, Waters, contracts, food_expedition,
};

/// The number of a kind of vehicle.
pub fn kind(rules: &Rules, id: &str) -> u32 {
    u32::try_from(rules.vehicles.iter().position(|v| v.id == id).unwrap()).unwrap()
}

/// Unworn vehicles of these kinds, numbered from 1.
pub fn vehicles(rules: &Rules, kinds: &[&str]) -> Vec<ExpeditionVehicle> {
    kinds
        .iter()
        .enumerate()
        .map(|(index, id)| ExpeditionVehicle {
            number: u64::try_from(index).unwrap() + 1,
            kind: kind(rules, id),
            worn_hours: ratio(0, 1),
        })
        .collect()
}

/// A load of these goods.
pub fn goods(rules: &Rules, list: &[(&str, u64)]) -> Vec<u64> {
    let mut load = vec![0; rules.goods.len()];
    for (id, units) in list {
        load[good(rules, id)] = *units;
    }
    load
}

/// A date in March 768 at an hour.
pub fn at(day: u8, hour: u8) -> ck_sim::Date {
    ck_sim::Date {
        year: 768,
        month: 3,
        day,
        hour,
    }
}

/// The hours from the start of the calendar.
pub fn hours(date: ck_sim::Date) -> u64 {
    ck_sim::GameTime::from_date(date).unwrap().hours()
}

/// A leg that takes `hours` whatever the pace, so the clock is plain.
pub fn fixed_leg(mode: Mode, hours: u64) -> Leg {
    Leg {
        tide: None,
        mode,
        terms: Vec::new(),
        fixed: ratio(u128::from(hours), 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

/// The plan of the trip: the ox-cart and two of the peasant's own people, 10 barley out for 10 fish back, 8 oats as supplies, a way
/// each way of `out` and `back` hours.
pub fn the_plan(rules: &Rules, out: u64, back: u64) -> Plan {
    let mut plan = Plan {
        market_days: 1,
        back_load: None,
        planning_food: food_expedition::FoodRoster::default(),
        planned_food_kcal: 0,
        destination: 1,
        out: vec![fixed_leg(Mode::Land, out)],
        back: vec![fixed_leg(Mode::Land, back)],
        vehicles: vec![1],
        people: vec![(u32::try_from(PEASANT).unwrap(), 2)],
        cargo: vec![0; rules.goods.len()],
        wanted: vec![0; rules.goods.len()],
        supplies: vec![0; rules.goods.len()],
        arrival: None,
    };
    plan.cargo[good(rules, "barley")] = 10;
    plan.wanted[good(rules, "white_fish")] = 10;
    plan.supplies[good(rules, "oats")] = 8;
    plan
}

/// The first expedition of the first place.
pub fn trip_expedition(state: &EconomyState) -> &Expedition {
    &state.places[0].trade.expeditions[0]
}

/// The date of an hour.
pub fn date_of(hour: u64) -> ck_sim::Date {
    ck_sim::GameTime::from_hours(hour).date().unwrap()
}

/// Gives the peasant of the first place one more vehicle.
pub fn add_vehicle(state: &mut EconomyState, rules: &Rules, id: &str) -> u64 {
    state.trade.vehicles += 1;
    let number = state.trade.vehicles;
    state.places[0].trade.vehicles.push(
        Vehicle::given(rules, (number, kind(rules, id) as usize, PEASANT), |_| true).unwrap(),
    );
    number
}

/// A game of one place.
pub fn state_of(place: PlaceState) -> EconomyState {
    EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place],
        trade: TradeCounters::default(),
    }
}

/// The good that carts are built of.
pub fn wood(rules: &Rules) -> usize {
    good(rules, "hardwood")
}

/// Every pop but `only` has no workers at home, so no job can hire any of theirs.
pub fn only_workers(place: &mut PlaceState, only: usize, workers: u64) {
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.workers = if index == only { workers } else { 0 };
    }
}

/// A farm of no levels in which `pop` works with `workers`, whose committed offer is 6,000 (6 value units for each head
/// for a month), so one head for one day is worth 201.
pub fn farm_workers(rules: &Rules, place: &mut PlaceState, pop: usize, workers: u64) -> usize {
    let farm = add_building(rules, place, "farm", 0);
    let employment = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: if workers == 0 {
            BTreeMap::new()
        } else {
            BTreeMap::from([("peasant_labour".into(), workers)])
        },
        workers,
        labour: BTreeMap::new(),
    };
    place.buildings[farm].employment[pop] = employment.clone();
    place.pops[pop].employment[farm] = employment;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 6000);
    farm
}

/// Gives a farm one level of its first method.
pub fn activate_farm(rules: &Rules, place: &mut PlaceState, farm: usize) {
    place.buildings[farm].method_levels[0] = 1;
    sync_levels(rules, &mut place.buildings[farm]);
    place.buildings[farm].levels = 1;
}

/// Makes the state one whose noon has prepared its supper where nobody cooks: the prices of the noon, and nothing set apart.
pub fn seed_prepared_supper(rules: &Rules, state: &mut EconomyState, noon: u64) {
    let none = || vec![0; rules.goods.len()];
    let place = |place: &PlaceState| crate::supper_state::SupperPlace {
        prices: place.prices_milli.clone(),
        allowances: BTreeMap::new(),
        stage: None,
        noon_close: Vec::new(),
        noon_pantry: Vec::new(),
        pantry_returned: none(),
        pantry_left: none(),
        entered: BTreeMap::new(),
        left: BTreeMap::new(),
        keeping: Vec::new(),
    };
    let places = state
        .places
        .iter()
        .map(|home| (home.id.clone(), place(home)))
        .collect();
    state.supper.opened_at = Some(noon);
    state.supper.pending = Some(crate::supper_state::PendingSupper { noon, places });
}

/// What came into a place for one reason since the noon that waits for its supper.
#[must_use]
pub fn entered_since_noon<'a>(
    state: &'a EconomyState,
    place: &str,
    reason: &str,
) -> Option<&'a [u64]> {
    let pending = state.supper.pending.as_ref()?;
    pending
        .places
        .get(place)?
        .entered
        .get(reason)
        .map(Vec::as_slice)
}

/// What left a place for one reason since the noon that waits for its supper.
#[must_use]
pub fn left_since_noon<'a>(
    state: &'a EconomyState,
    place: &str,
    reason: &str,
) -> Option<&'a [u64]> {
    let pending = state.supper.pending.as_ref()?;
    pending
        .places
        .get(place)?
        .left
        .get(reason)
        .map(Vec::as_slice)
}

/// How many of each household work in a job.
pub fn workers(place: &PlaceState, building: usize, job: &str) -> Vec<u64> {
    place.buildings[building]
        .employment
        .iter()
        .map(|entry| entry.jobs.get(job).copied().unwrap_or(0))
        .collect()
}

/// Sets the job's animals as a swap would have, since the fixture has no seller of sheep.
pub fn give_the_job_its_sheep(rules: &Rules, state: &mut EconomyState, head: u64) {
    let species = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "sheep")
        .unwrap();
    state.places[0].trade.jobs[0].animals[species] = head;
}
