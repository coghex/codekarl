//! Fixtures that run whole days. The tests of `ck-economy` take this file by path, as they take `step.rs`.

#![expect(
    clippy::must_use_candidate,
    reason = "test fixtures: a caller that drops one only wastes its time"
)]

use std::collections::BTreeMap;

use crate::TradeOrders as _;
use crate::{
    EconomyState, LandCounts, PopConsumption, Rules, Vehicle,
    fixtures::{
        CLERGY, PEASANT, THIRD, fishery, good, place, rules_with, save_fixture_prices,
        seed_planning_cells, set_price, settle_the_rest, spare, want, world,
    },
};

/// One daily run with every place on the same land.
///
/// # Errors
/// The day's own.
pub fn run_day_on(
    rules: &Rules,
    state: &mut EconomyState,
    date: ck_sim::Date,
    land: &LandCounts,
) -> Result<crate::ProductionLedger, crate::DataError> {
    let nothing = BTreeMap::new();
    let lands = state
        .places
        .iter()
        .map(|place| (place.id.clone(), land.clone()))
        .collect();
    crate::run_daily_economy_with_land(
        rules,
        state,
        date,
        &BTreeMap::new(),
        &nothing,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &lands,
    )
}

/// One moment of [`household_meal_life`].
pub struct MealMoment {
    /// What has just happened.
    pub name: &'static str,
    /// The day.
    pub date: ck_sim::Date,
    /// The world as it stands then.
    pub state: EconomyState,
}

/// A household's meals at each moment the food figures tell apart (CK-641, CK-642), run by the real noon, supper and trade hour in
/// March 768. The household is place 0's [`PEASANT`] pop, two men. All of it is away at the second supper and home before the
/// third. A newcomer, place 0's last pop, is formed after the second noon.
pub fn household_meal_life() -> (Rules, Vec<MealMoment>) {
    let at = |day, hour| ck_sim::Date {
        year: 768,
        month: 3,
        day,
        hour,
    };
    let hours = |date| ck_sim::GameTime::from_date(date).unwrap().hours();
    let men = |adults| crate::population::Population {
        men: crate::population::Stages {
            adults,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut rules = rules_with(&["ox_cart"]);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.market_capacity_ml_per_unit = 10_000_000;
    farm.market_capacity_g_per_unit = 10_000_000;
    let mut home = place(&rules, 3);
    let household = &mut home.pops[PEASANT];
    household.cells = men(2);
    (household.workers, household.dependents) = (2, 0);
    let mut away = place(&rules, 3);
    for (id, place) in [("home", &mut home), ("away", &mut away)] {
        id.clone_into(&mut place.id);
        for item in ["oats", "barley", "white_fish"] {
            set_price(&rules, place, item, 1);
        }
        settle_the_rest(&rules, place, &[]);
    }
    want(&rules, &mut away, CLERGY, "barley", 10);
    spare(&rules, &mut away, CLERGY, "white_fish", 10);
    spare(&rules, &mut away, CLERGY, "herbs", 1000);
    fishery(&rules, &mut away);
    // A market pool of one unit that no pop works.
    let pool = away.buildings.last_mut().unwrap();
    (pool.levels, pool.units) = (0, 1);
    pool.method_levels.fill(0);
    home.trade
        .vehicles
        .push(Vehicle::given(&rules, (1, 0, PEASANT), |_| true).unwrap());
    let mut state = world(vec![home, away]);
    for (id, pop) in (1_u64..).zip(state.places.iter_mut().flat_map(|place| &mut place.pops)) {
        pop.id = ck_sim::pop_id(id);
    }
    state.next_pop_serial = 7;
    save_fixture_prices(&mut state);
    crate::initialize_supper(&rules, &mut state, hours(at(9, 0))).unwrap();

    let mut moments = Vec::new();
    for hour in hours(at(9, 0))..=hours(at(11, 19)) {
        let date = ck_sim::GameTime::from_hours(hour).date().unwrap();
        let name = match (date.day, date.hour) {
            (9, 0) => "opening",
            (9, 13) => "first noon",
            (9, 19) => "first supper",
            (10, 13) => "formed",
            (10, 19) => "away",
            (11, 0) => "back",
            (11, 19) => "fed again",
            _ => "",
        };
        if name == "formed" {
            form_newcomer(&rules, &mut state, men(1));
        }
        if !name.is_empty() {
            moments.push(MealMoment {
                name,
                date,
                state: state.clone(),
            });
        }
        if name == "first supper" {
            order_whole_household_trip(&rules, &mut state, hour);
        }
        match date.hour {
            12 => {
                crate::run_noon_economy(&rules, &mut state, date).unwrap();
            }
            18 => {
                crate::run_supper(&rules, &mut state, date, &BTreeMap::new()).unwrap();
            }
            _ => {}
        }
        crate::run_trade_hour(&rules, &mut state, date).unwrap();
    }
    (rules, moments)
}

/// Adds a pop to place 0 with the saved zeros a pop formed by a move starts with.
fn form_newcomer(rules: &Rules, state: &mut EconomyState, cells: crate::population::Population) {
    let mut newcomer = state.places[0].pops[THIRD].clone();
    newcomer.id = ck_sim::pop_id(state.next_pop_serial);
    state.next_pop_serial += 1;
    "paganism".clone_into(&mut newcomer.religion);
    newcomer.cells = cells;
    (newcomer.workers, newcomer.dependents) = (1, 0);
    newcomer.stock.fill(0);
    newcomer.disease_state = crate::disease::DiseaseStates::default();
    newcomer.consumption = PopConsumption {
        pantry_kcal: vec![0; rules.goods.len()],
        ticking_carries: vec![0; rules.goods.len()],
        ..PopConsumption::default()
    };
    state.places[0].pops.push(newcomer);
    seed_planning_cells(state);
}

/// Both men of [`household_meal_life`] take barley six hours out, trade at the next noon and are ten hours coming home.
fn order_whole_household_trip(rules: &Rules, state: &mut EconomyState, now: u64) {
    let leg = |hours: u64| crate::Leg {
        tide: None,
        mode: crate::Mode::Land,
        terms: Vec::new(),
        fixed: crate::Hours::from(hours),
        delays: crate::Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    let load = |id: &str, units| {
        let mut goods = vec![0; rules.goods.len()];
        goods[good(rules, id)] = units;
        goods
    };
    // Given after supper, so the trip does not depend on what the noon market left the household.
    for (id, units) in [("barley", 10), ("oats", 8)] {
        state.places[0].pops[PEASANT].stock[good(rules, id)] += units;
    }
    let plan = crate::Plan {
        destination: 1,
        out: vec![leg(6)],
        back: vec![leg(10)],
        vehicles: vec![1],
        people: vec![(u32::try_from(PEASANT).unwrap(), 2)],
        cargo: load("barley", 10),
        wanted: load("white_fish", 10),
        market_days: 1,
        back_load: None,
        supplies: load("oats", 8),
        planning_food: crate::food_expedition::FoodRoster::default(),
        planned_food_kcal: 0,
        arrival: None,
    };
    state.order_trade(rules, 0, PEASANT, plan, now).unwrap();
}
