//! The places and plans of the trade cases: a trip between two places, a farm with workers, and the clock of March 768.

use std::collections::BTreeMap;

use super::{
    CLERGY, PEASANT, THIRD, add_building, good, herd_rules, place, prepare_test_people,
    seed_planning_cells, set_price, settle_the_rest, spare, sync_levels, want,
};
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

/// A home place whose peasant holds the cargo (10 barley) and the supplies (8 oats) of a trip to a destination whose monks want the
/// barley and have fish to spare, and an ox-cart of the peasant's. Everything else at both places is at its target, so nothing else
/// is swapped.
pub fn two_places(rules: &mut Rules) -> EconomyState {
    let mut home = place(rules, 3);
    "home".clone_into(&mut home.id);
    let mut dest = place(rules, 3);
    "dest".clone_into(&mut dest.id);
    for place in [&mut home, &mut dest] {
        for id in ["oats", "barley", "white_fish"] {
            set_price(rules, place, id, 1);
        }
        settle_the_rest(rules, place, &[]);
    }
    home.pops[PEASANT].stock[good(rules, "barley")] += 10;
    home.pops[PEASANT].stock[good(rules, "oats")] += 8;
    want(rules, &mut dest, CLERGY, "barley", 10);
    dest.pops[CLERGY].stock[good(rules, "white_fish")] += 10;
    // Keep the resident's payment order funded at base values as the visiting cargo trades at local prices.
    spare(rules, &mut dest, CLERGY, "herbs", 1000);
    // Give dest a shared place market pool (units=1, levels=0 matching empty method_levels so save/load
    // roundtrips cleanly, and unowned so dest's pop employment is untouched).
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.market_capacity_ml_per_unit = 10_000_000;
    farm.market_capacity_g_per_unit = 10_000_000;
    let pool_building = add_building(rules, &mut dest, "farm", 1);
    dest.buildings[pool_building].levels = 0;
    home.trade.vehicles.push(
        Vehicle::given(rules, (1, kind(rules, "ox_cart") as usize, PEASANT), |_| {
            true
        })
        .unwrap(),
    );
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![home, dest],
        trade: TradeCounters {
            vehicles: 1,
            jobs: 0,
            expeditions: 0,
        },
    };
    seed_planning_cells(&mut state);
    state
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

/// A place where the only hand at home works on a farm, and every pop has the wood for a hand-cart.
pub fn one_hand_at_home() -> (Rules, EconomyState) {
    let mut rules = herd_rules();
    // Keep the active job and grain output, without non-cattle herd outputs
    // whose production seasons this trade fixture does not provide.
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods[0];
    method.annual_output.retain(|good, _| good == "oats");
    method.made_by.retain(|good, _| good == "oats");
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood"]);
    only_workers(&mut place, PEASANT, 1);
    let farm = farm_workers(&rules, &mut place, PEASANT, 1);
    // The saved job must belong to an active method for the cell-aware roster.
    place.buildings[farm].method_levels[0] = 1;
    sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].levels = 1;
    // The peasants' store is empty, so it has room for the wage whatever the day's eating and payday leave of its people.
    place.pops[PEASANT].stock.fill(0);
    for pop in [PEASANT, CLERGY, THIRD] {
        place.pops[pop].stock[wood(&rules)] = 2;
    }
    for pop in [CLERGY, THIRD] {
        spare(&rules, &mut place, pop, "oats", 5);
    }
    prepare_test_people(&mut place);
    let state = state_of(place);
    (rules, state)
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
