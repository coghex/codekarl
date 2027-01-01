//! A trip between two fixture places: the places, the plan, and its hours.

use std::collections::BTreeMap;

use ck_sim::{Date, GameTime};

use super::{
    CLERGY, PEASANT, add_building, cattle_farm, good, place, set_price, settle_the_rest, spare,
    want,
};
use crate::expedition::{Delays, ratio};
use crate::{
    EconomyState, Expedition, ExpeditionVehicle, Leg, Mode, OpeningPeasantReservations, Plan,
    Rules, Speed, SupperState, Term, TradeCounters, Vehicle, Waters, contracts, fixtures,
    food_expedition, run_trade_hour, swap, trade,
};

pub fn kind(rules: &Rules, id: &str) -> u32 {
    u32::try_from(rules.vehicles.iter().position(|v| v.id == id).unwrap()).unwrap()
}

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

/// A level road of 6,000 work at a base speed of 1,500 metres an hour, which takes 4 hours at walking pace (spec 11b.3 rule 8).
pub fn four_hour_road() -> Leg {
    Leg {
        tide: None,
        mode: Mode::Land,
        terms: vec![Term {
            work: ratio(6000, 1),
            speed: Speed::Plain(1500),
        }],
        fixed: ratio(0, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

pub fn goods(rules: &Rules, list: &[(&str, u64)]) -> Vec<u64> {
    let mut load = vec![0; rules.goods.len()];
    for (id, units) in list {
        load[good(rules, id)] = *units;
    }
    load
}

/// A date in March 768 at an hour.
pub fn at(day: u8, hour: u8) -> Date {
    Date {
        year: 768,
        month: 3,
        day,
        hour,
    }
}

pub fn hours(date: Date) -> u64 {
    GameTime::from_date(date).unwrap().hours()
}

/// One game hour as the scheduler runs it: at noon the economy's daily step first (the jobs' take, the exchange with the expeditions
/// that arrived by 11:00, the starts, the days away and the expeditions' eating), then the trade hour (11c.1).
pub fn tick(rules: &Rules, state: &mut EconomyState, date: Date) {
    if date.hour == 12 {
        let now = hours(date);
        let prices: Vec<Vec<u64>> = state
            .places
            .iter()
            .map(|p| p.prices_milli.clone())
            .collect();
        for (place, opening) in state.places.iter_mut().zip(&prices) {
            trade::take_waiting(rules, place, opening).unwrap();
        }
        swap::run_noon_exchange(rules, state, &prices, &BTreeMap::new(), now).unwrap();
        for place in &mut state.places {
            trade::start_ready(rules, place, &mut state.trade, now, true).unwrap();
            trade::attendance::count_days_away(place);
        }
    }
    if date.hour == 18 {
        for place in &mut state.places {
            food_expedition::feed(rules, place, hours(date)).unwrap();
        }
    }
    run_trade_hour(rules, state, date).unwrap();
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
    fixtures::seed_planning_cells(&mut state);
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

// These timing witnesses end their first exchange once four fish have been bought.
pub fn first_noon_plan(rules: &Rules, out: u64, back: u64) -> Plan {
    let mut plan = the_plan(rules, out, back);
    plan.wanted[good(rules, "white_fish")] = 4;
    plan
}

pub fn trip_expedition(state: &EconomyState) -> &Expedition {
    &state.places[0].trade.expeditions[0]
}

pub fn date_of(hour: u64) -> Date {
    GameTime::from_hours(hour).date().unwrap()
}

/// A leg of `work` over a speed of 1,500 metres an hour and `fixed` hours of delay.
pub fn road(work: u128, fixed: (u128, u128)) -> Leg {
    Leg {
        tide: None,
        mode: Mode::Land,
        terms: vec![Term {
            work: ratio(work, 1),
            speed: Speed::Plain(1500),
        }],
        fixed: ratio(fixed.0, fixed.1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

pub fn add_vehicle(state: &mut EconomyState, rules: &Rules, id: &str) -> u64 {
    state.trade.vehicles += 1;
    let number = state.trade.vehicles;
    state.places[0].trade.vehicles.push(
        Vehicle::given(rules, (number, kind(rules, id) as usize, PEASANT), |_| true).unwrap(),
    );
    number
}

/// A trip of the ox-cart and two of the peasant's people that takes one head of cattle to a destination that does not want it and
/// brings it home.
pub fn cattle_trip(rules: &mut Rules, owns_a_herd: bool) -> EconomyState {
    let mut state = two_places(rules);
    if owns_a_herd {
        // A herd of three of ten is below its standard level of seven.
        cattle_farm(rules, &mut state.places[0], 3, &[(PEASANT, 1)]);
    }
    let mut plan = first_noon_plan(rules, 6, 5);
    plan.cargo = vec![0; rules.goods.len()];
    plan.cargo[good(rules, "cattle")] = 1;
    plan.wanted = vec![0; rules.goods.len()];
    plan.supplies = vec![0; rules.goods.len()];
    plan.supplies[good(rules, "oats")] = 2;
    let made = hours(at(10, 5));
    state.order_trade(rules, 0, PEASANT, plan, made).unwrap();
    state.places[0].trade.jobs[0].animals[0] = 1;
    state
}

pub fn run_trip(rules: &Rules, state: &mut EconomyState) {
    for hour in 5..24 {
        tick(rules, state, at(10, hour));
    }
}
