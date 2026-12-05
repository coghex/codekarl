//! CK-433 (trade part D): choosing a trade.
//!
//! The cases are the spec's coverage for D (section 12): one trip that pays, one refused, two that compete, the order of candidates not
//! mattering, equal destinations told apart by the rule, every reachable destination evaluated (no screen), the supplies' fixed point,
//! the clocks of looking and the forecast between two traders. They run on the swap tests' fixture places with a table of ways in place of
//! the network, so each way is exactly the hours the case gives it. Nothing sleeps and nothing reads a counter added for it.

use std::collections::BTreeMap;

use super::choose::{carrier_bound, fit_shares, share_weight, trips_in_a_year};
use super::expedition::{Delays, MOST_UNITS, ratio};
use super::expedition_tests::{self, at, date_of, hours};
use super::swap_tests::{
    CLERGY, PEASANT, THIRD, account, cattle_farm, good, herd_rules, place, set_price,
    settle_the_rest, spare, stock, storehouse, want,
};
use ck_sim::{Canonical, Reader};

use super::fixtures::{clipped_way, dest_place, home_place, rules_with, world};
use super::*;

/// A way of a whole number of hours at every pace, on land.
fn fixed(hours: u64) -> Leg {
    Leg {
        tide: None,
        mode: Mode::Land,
        terms: Vec::new(),
        fixed: ratio(u128::from(hours), 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

/// A way of `hundredths` hundredths of an hour at every pace, on land (2350 is 23.5 hours).
fn fixed_hours(hundredths: u64) -> Leg {
    Leg {
        fixed: ratio(u128::from(hundredths), 100),
        ..fixed(0)
    }
}

/// A way whose time depends on the pace: `work` hours at walking pace.
fn paced(work: u64) -> Leg {
    Leg {
        tide: None,
        mode: Mode::Land,
        terms: vec![Term {
            work: ratio(u128::from(work) * 1000, 1),
            speed: Speed::Plain(1000),
        }],
        fixed: ratio(0, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

/// A table of ways between places by id: `(from, to)` to its legs. What it was asked is kept for the cases that read it.
#[derive(Default)]
struct Table {
    ways: BTreeMap<(String, String), Vec<Leg>>,
    neighbours: Vec<(String, String)>,
    /// Reverses the order the destinations come in.
    reverse: bool,
    asked: Vec<(String, String, Modes)>,
    /// The parties the ways were asked for, as `(profile, boat only)`.
    parties: Vec<(String, bool)>,
    /// Which way each ask was for.
    directions: Vec<Way>,
    /// How many ways were asked for with their geometry frozen.
    frozen: u32,
    /// Ways with several itineraries to choose from, by `(from, to)`: the network gives the quickest at walking pace on the modes of the kind
    /// it is asked for (the usual route, CK-465), whatever the load.
    choices: BTreeMap<(String, String), Vec<Vec<Leg>>>,
    /// Gives no way to a party with no boat (the "cart" party), so that only the shapes that carry a boat are worked.
    only_with_a_boat: bool,
}

/// The hours of an itinerary at the paces, or `None` when a leg is by a mode with none.
fn at_paces(legs: &[Leg], paces: Paces) -> Option<Hours> {
    let mut total = ratio(0, 1);
    for leg in legs {
        let pace = paces.on(leg.mode);
        if pace == 0 {
            return None;
        }
        total += leg.hours(pace);
    }
    Some(total)
}

impl Table {
    /// Gives a pair of places several itineraries each way, from which the quickest at walking pace on the modes asked for is the way.
    fn either(mut self, a: &str, b: &str, options: Vec<Vec<Leg>>) -> Self {
        self.ways
            .insert((a.to_owned(), b.to_owned()), options[0].clone());
        self.ways
            .insert((b.to_owned(), a.to_owned()), options[0].clone());
        self.choices
            .insert((a.to_owned(), b.to_owned()), options.clone());
        self.choices.insert((b.to_owned(), a.to_owned()), options);
        self
    }

    fn both(mut self, a: &str, b: &str, out: Vec<Leg>, back: Vec<Leg>) -> Self {
        self.ways.insert((a.to_owned(), b.to_owned()), out);
        self.ways.insert((b.to_owned(), a.to_owned()), back);
        self
    }
}

impl Ways for Table {
    fn neighbours(&self, a: &str, b: &str) -> bool {
        self.neighbours
            .iter()
            .any(|(x, y)| (x == a && y == b) || (x == b && y == a))
    }

    fn destinations(&mut self, home: &str, _party: &Party) -> Result<Vec<String>, String> {
        let mut found: Vec<String> = self
            .ways
            .keys()
            .filter(|(from, to)| {
                from == home && self.ways.contains_key(&(to.clone(), home.to_owned()))
            })
            .map(|(_, to)| to.clone())
            .collect();
        if self.reverse {
            found.reverse();
        }
        Ok(found)
    }

    fn journey(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        self.asked.push((home.to_owned(), other.to_owned(), modes));
        self.parties.push((party.profile.clone(), party.boat_only));
        self.directions.push(way);
        if self.only_with_a_boat && party.profile == "cart" {
            return Ok(None);
        }
        let key = match way {
            Way::Out => (home.to_owned(), other.to_owned()),
            Way::Back => (other.to_owned(), home.to_owned()),
        };
        if let Some(options) = self.choices.get(&key) {
            let quickest = options
                .iter()
                .filter_map(|legs| at_paces(legs, modes.usual_paces()).map(|hours| (hours, legs)))
                .min_by(|a, b| a.0.cmp(&b.0));
            return Ok(quickest.map(|(_, legs)| Journey {
                legs: legs.clone(),
                arrival: [0, 0],
            }));
        }
        Ok(self.ways.get(&key).map(|legs| Journey {
            legs: legs.clone(),
            arrival: [0, 0],
        }))
    }

    fn freeze(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        self.frozen += 1;
        self.journey(home, other, party, modes, way)
    }
}

/// The rules of the cases that run with the peasant's own ox-cart and nothing else a trader could build.
fn rules() -> Rules {
    rules_with(&["ox_cart"])
}

/// Runs one hour's looks at the hour of `date`.
use super::fixtures::seed_planning_cells;

fn look(rules: &Rules, state: &mut EconomyState, ways: &mut Table, date: Date) -> LookReport {
    seed_planning_cells(state);
    let mut report = LookReport::default();
    run_trade_hour_with_looks(rules, state, date, ways, &mut report).unwrap();
    report
}

fn the_job(state: &EconomyState, place: usize) -> Option<&Plan> {
    state.places[place]
        .trade
        .jobs
        .iter()
        .chain(&[])
        .find_map(|job| match &job.kind {
            JobKind::Trade { plan } => Some(&**plan),
            _ => None,
        })
        .or_else(|| {
            state.places[place]
                .trade
                .expeditions
                .first()
                .map(|expedition| &expedition.plan)
        })
}

#[test]
fn a_trip_that_pays_is_made_a_job_and_the_trader_has_looked() {
    let rules = rules();
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    let date = at(10, 2);
    let report = look(&rules, &mut state, &mut ways, date);
    assert_eq!(
        report.looks, 6,
        "each pop of each place looks the first time"
    );
    assert_eq!(report.by_first, 6);
    let plan = the_job(&state, 0).expect("the peasant's trip pays");
    assert_eq!(plan.destination, 1);
    assert!(plan.wanted[good(&rules, "white_fish")] > 0);
    assert!(plan.cargo[good(&rules, "barley")] > 0);
    // The peasant's look is recorded, with nothing pending.
    let look = state.places[0].trade.looks[&u32::try_from(PEASANT).unwrap()];
    assert_eq!((look.last, look.rest), (hours(date), None));
    assert_eq!(
        ways.frozen, 2,
        "only the way chosen, out and back, has its geometry frozen"
    );
    let _ = (
        THIRD,
        stock(&rules, &state.places[0], PEASANT, "white_fish"),
    );
}

/// One game hour as the scheduler runs it with looks on: at noon the economy's daily step first, then the trade hour and the looks.
fn step(rules: &Rules, state: &mut EconomyState, ways: &mut Table, hour: u64) -> LookReport {
    let date = date_of(hour);
    seed_planning_cells(state);
    if date.hour == 12 {
        let prices: Vec<Vec<u64>> = state
            .places
            .iter()
            .map(|p| p.prices_milli.clone())
            .collect();
        for (place, opening) in state.places.iter_mut().zip(&prices) {
            trade::take_waiting(rules, place, opening).unwrap();
        }
        swap::run_noon_exchange(rules, state, &prices, &BTreeMap::new(), hour).unwrap();
        for place in &mut state.places {
            trade::start_ready(rules, place, &mut state.trade, hour, true).unwrap();
            trade::count_days_away(place);
            expedition::feed(rules, place, hour).unwrap();
        }
    }
    let mut report = LookReport::default();
    run_trade_hour_with_looks(rules, state, date, ways, &mut report).unwrap();
    report
}

fn peasant() -> u32 {
    u32::try_from(PEASANT).unwrap()
}

/// What the plan of the peasant's trip is, panicking if there is none.
fn plan_of(state: &EconomyState) -> &Plan {
    the_job(state, 0).expect("a trip was made")
}

#[test]
fn a_trip_that_does_not_gain_is_refused_and_the_look_is_still_recorded() {
    let rules = rules();
    // The destination has fish to spare but home values fish no more than the destination does: what is brought is worth what is given
    // up, and the trip costs its supplies.
    let mut home = home_place(&rules, "home", 40, 40);
    set_price(&rules, &mut home, "white_fish", 1);
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    let report = look(&rules, &mut state, &mut ways, at(10, 2));
    assert_eq!(report.trades + report.builds, 0, "{report:?}");
    assert!(the_job(&state, 0).is_none());
    assert_eq!(
        state.places[0].trade.looks[&peasant()].last,
        hours(at(10, 2))
    );
    // Nothing is wanted at a destination that has none of it.
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 0, 100),
    ]);
    let report = look(&rules, &mut state, &mut ways, at(10, 2));
    assert_eq!(report.trades + report.builds, 0);
}

#[test]
fn of_two_destinations_the_trader_goes_to_the_one_with_the_greater_gain_whatever_the_order_candidates_come_in()
 {
    let rules = rules();
    let build = |reverse: bool, swapped: bool| {
        let mut places = vec![
            home_place(&rules, "home", 40, 40),
            dest_place(&rules, "near", 5, 100),
            dest_place(&rules, "rich", 100, 100),
        ];
        if swapped {
            places.reverse();
        }
        let mut state = world(places);
        // Isolate this trader: other places looking first can reserve their own trips.
        all_looked(&mut state, hours(at(10, 2)));
        let home = state.places.iter().position(|p| p.id == "home").unwrap();
        state.places[home].trade.looks.remove(&peasant());
        let mut ways = Table {
            reverse,
            ..Table::default()
        }
        .both("home", "near", vec![fixed(6)], vec![fixed(6)])
        .both("home", "rich", vec![fixed(8)], vec![fixed(8)]);
        look(&rules, &mut state, &mut ways, at(10, 2));
        let plan = the_job(&state, home).expect("a trip").clone();
        (
            state.places[plan.destination as usize].id.clone(),
            plan.cargo,
            plan.wanted,
        )
    };
    let base = build(false, false);
    assert_eq!(base.0, "rich", "more fish to be had there");
    assert_eq!(
        build(true, false),
        base,
        "reversing the order of the destinations"
    );
    assert_eq!(
        build(false, true),
        base,
        "reversing the order of the places"
    );
    assert_eq!(build(true, true), base);
}

#[test]
fn two_destinations_of_equal_gain_are_told_apart_by_the_shorter_round_trip_then_the_place_id() {
    let rules = rules();
    let go = |out_a: u64, out_b: u64| {
        let mut state = world(vec![
            home_place(&rules, "home", 40, 40),
            dest_place(&rules, "alpha", 100, 100),
            dest_place(&rules, "beta", 100, 100),
        ]);
        let mut ways = Table::default()
            .both("home", "alpha", vec![fixed(out_a)], vec![fixed(out_a)])
            .both("home", "beta", vec![fixed(out_b)], vec![fixed(out_b)]);
        look(&rules, &mut state, &mut ways, at(10, 2));
        state.places[plan_of(&state).destination as usize]
            .id
            .clone()
    };
    assert_eq!(
        go(6, 6),
        "alpha",
        "equal in everything: the place id in sort order"
    );
    assert_eq!(go(8, 6), "beta", "the shorter round trip");
    assert_eq!(go(6, 8), "alpha");
}

#[test]
fn neighbours_are_never_destinations_and_every_other_reachable_place_is_evaluated() {
    let rules = rules();
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "close", 100, 100),
        dest_place(&rules, "far", 100, 100),
        dest_place(&rules, "farther", 100, 100),
    ]);
    let mut ways = Table::default()
        .both("home", "close", vec![fixed(1)], vec![fixed(1)])
        .both("home", "far", vec![fixed(300)], vec![fixed(300)])
        .both("home", "farther", vec![fixed(900)], vec![fixed(900)]);
    ways.neighbours
        .push(("home".to_owned(), "close".to_owned()));
    let report = look(&rules, &mut state, &mut ways, at(10, 2));
    // The peasant looks at far and farther (a round trip over its limit is evaluated and refused, not skipped); every other pop that is
    // due looks at the places it reaches, and home reaches only these three.
    let from_home: Vec<_> = ways
        .asked
        .iter()
        .filter(|(home, _, _)| home == "home")
        .map(|(_, other, _)| other.as_str())
        .collect();
    assert!(from_home.contains(&"far") && from_home.contains(&"farther"));
    assert!(
        !from_home.contains(&"close"),
        "a neighbour is not a destination"
    );
    assert!(report.destinations >= 2);
    assert!(
        the_job(&state, 0).is_none(),
        "both are beyond a peasant's 48 hours"
    );
}

/// The hours a trip takes by the plan's own legs at the paces its loads give, worked by the case from the pieces the plan holds and not by
/// the chooser, for a look at hour `now`: the travel hours (the clipped way out plus the clipped way back, which the limit measures, CK-461
/// rule 2) and the round trip with the wait for the noon exchange (what the supplies and the trips a year read, rule 3).
/// The hours of `legs` for a plan's people and vehicles with `load` aboard: each leg at the pace the load gives on its own mode.
fn way_hours(
    rules: &Rules,
    state: &EconomyState,
    plan: &Plan,
    legs: &[Leg],
    load: &[u64],
) -> Hours {
    let place = &state.places[0];
    let vehicles: Vec<ExpeditionVehicle> = plan
        .vehicles
        .iter()
        .map(|number| {
            let held = place
                .trade
                .vehicles
                .iter()
                .find(|vehicle| vehicle.number == *number)
                .unwrap();
            ExpeditionVehicle {
                number: *number,
                kind: held.kind,
                worn_hours: ratio(0, 1),
            }
        })
        .collect();
    let people: u64 = plan.people.iter().map(|(_, count)| count).sum();
    let mut total = ratio(0, 1);
    for leg in legs {
        let assigned =
            expedition::assign_leg(rules, &vehicles, people, load, &plan.supplies, leg.mode)
                .expect("the load assigns");
        let (leg_pace, _) = expedition::pace_of(
            rules,
            &vehicles,
            &assigned,
            leg.mode,
            false,
            vehicles.is_empty(),
        );
        total += leg.hours(leg_pace);
    }
    total
}

fn trip_hours(rules: &Rules, state: &EconomyState, plan: &Plan, now: u64) -> (Hours, Hours) {
    let way = |legs: &[Leg], load: &[u64]| way_hours(rules, state, plan, legs, load);
    let out = way(&plan.out, &plan.cargo);
    let back = way(&plan.back, &plan.wanted);
    // The first tick is the hour after the look; it arrives in the tick its travel ends; it trades at the noon after, if it came by 11:00.
    let ticks = |hours: &Hours| u64::try_from(hours.ceil().to_integer()).unwrap().max(1);
    let arrival = now + ticks(&out);
    let day = arrival / 24;
    let noon = if arrival % 24 <= 11 {
        day * 24 + 12
    } else {
        (day + 1) * 24 + 12
    };
    let travel = &out + &back;
    let with_wait = &travel + ratio(u128::from(noon - arrival), 1);
    (travel, with_wait)
}

fn travel_hours(rules: &Rules, state: &EconomyState, plan: &Plan, now: u64) -> Hours {
    trip_hours(rules, state, plan, now).0
}

/// A look at noon of day 10 (hour 12), so that the first tick is 13:00: the clean clock of CK-461's coverage.
#[test]
fn the_travel_at_the_limit_is_kept_and_the_noon_wait_is_not_counted_against_it() {
    let rules = rules();
    // A peasant's limit is 48 travel hours (CK-461). It looks at noon, so its first tick is 13:00; a way out of 23.5 hours ends in the
    // tick of 12:00 the next day, too late for that noon's exchange (only an arrival before noon trades that day), so it trades at the
    // noon after, 24 hours on: the trip with its wait is 72 hours and is home on the third day after the look.
    let tried = |out: u64, back: u64| {
        let mut state = world(vec![
            home_place(&rules, "home", 40, 40),
            dest_place(&rules, "dest", 100, 100),
        ]);
        let mut ways = Table::default().both(
            "home",
            "dest",
            vec![fixed_hours(out)],
            vec![fixed_hours(back)],
        );
        look(&rules, &mut state, &mut ways, at(10, 12));
        let plan = the_job(&state, 0).cloned();
        if let Some(plan) = &plan {
            let (travel, with_wait) = trip_hours(&rules, &state, plan, hours(at(10, 12)));
            assert!(
                travel <= ratio(48, 1),
                "a kept plan travels within the limit: {travel}"
            );
            assert!(
                with_wait > ratio(48, 1),
                "its trip with the wait is longer than the limit, which does not count it: {with_wait}"
            );
        }
        plan
    };
    // 23.5 out + 24.5 back = 48 travel hours: kept, though the trip with the wait is far over 48.
    let plan = tried(2350, 2450).expect("exactly the limit is kept");
    // Its supplies are for the three noons it eats at (the look is at noon of day 10; it is away through the noons of days 11, 12 and 13):
    // the people's food for three days, as many units of the food that costs least for its hunger as that takes, rounded up.
    let state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let (food, kcal) = rules
        .goods
        .iter()
        .enumerate()
        .filter(|(index, item)| item.kcal > 0 && state.places[0].prices_milli[*index] > 0)
        .min_by(|(a, left), (b, right)| {
            (num_bigint::BigInt::from(state.places[0].prices_milli[*a]) * right.kcal)
                .cmp(&(num_bigint::BigInt::from(state.places[0].prices_milli[*b]) * left.kcal))
        })
        .map(|(index, item)| (index, item.kcal))
        .expect("a food with a price");
    assert_eq!(
        plan.supplies[food],
        u64::try_from(
            (plan.planned_food_kcal.clone() / num_bigint::BigInt::from(kcal))
                .ceil()
                .to_integer()
        )
        .unwrap()
    );
    // 48.25: refused, whatever the clock.
    assert!(tried(2350, 2475).is_none(), "a quarter of an hour over");
    assert!(tried(2375, 2450).is_none(), "the way out over, the same");
    // A way out of 9 hours looked at 02:00 arrives by 11:00 and waits one hour: the wait is not counted, only 9 + 39 = 48 travel.
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(9)], vec![fixed(39)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    assert!(the_job(&state, 0).is_some(), "9 + 39 travel hours");
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(9)], vec![fixed(40)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    assert!(the_job(&state, 0).is_none(), "9 + 40 is over");
}

/// CK-461 rule 1: the shipped rules load with the limits of a day each way for peasants and labourers and three days each way for monks and
/// nobles, as round trips.
#[test]
fn the_shipped_rules_hold_the_limits_of_a_day_and_three_days_each_way() {
    // The fixtures' rules are the shipped economy rules, loaded as the game loads them.
    let rules = rules();
    let limits: Vec<(&str, u64)> = rules
        .expedition
        .limit_hours
        .iter()
        .map(|(kind, hours)| (kind.as_str(), *hours))
        .collect();
    assert_eq!(
        limits,
        [
            ("clergy", 144),
            ("labourer", 48),
            ("noble", 144),
            ("peasant", 48)
        ]
    );
}

/// CK-461 rule 3: the duration with the wait is kept for everything but the limit. A trip of 48 travel hours and a 24-hour wait is a
/// trip of 72 hours in the trace and in the trips a year (121 in 8,760 hours, not the 182 the travel alone would give).
#[test]
fn the_trip_with_its_wait_is_what_the_trace_and_the_trips_a_year_read_not_the_travel() {
    assert_eq!(trips_in_a_year(8760, &ratio(72, 1), &[(1_000_000, 1)]), 121);
    assert_eq!(trips_in_a_year(8760, &ratio(48, 1), &[(1_000_000, 1)]), 182);
    let rules = rules();
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both(
        "home",
        "dest",
        vec![fixed_hours(2350)],
        vec![fixed_hours(2450)],
    );
    let mut trace = LookTrace::default();
    seed_planning_cells(&mut state);
    run_trade_hour_with_looks(&rules, &mut state, at(10, 12), &mut ways, &mut trace).unwrap();
    let plan = the_job(&state, 0).expect("48 travel hours are kept");
    let (travel, with_wait) = trip_hours(&rules, &state, plan, hours(at(10, 12)));
    assert_eq!((travel, with_wait), (ratio(48, 1), ratio(72, 1)));
    assert!(
        trace.text.contains(" hours=72 "),
        "the chosen plan's trace holds the trip with its wait: {}",
        trace.text
    );
}

/// The way back with the load really carried is checked against the same travel limit: a return load that slows the way back over it
/// refuses the plan (the fixed-point test below holds the supplies' weight; here the way back is what is long).
#[test]
fn a_destination_whose_centre_to_centre_trip_is_over_the_limit_is_evaluated_and_chosen_when_its_clipped_trip_is_within_it()
 {
    // The network hands the look the clipped legs; there is no cut-off in the search it asks for, and nothing here drops a place for a
    // time before it is worked. A destination 47 hours round trip is within 48 whatever its centres' distance was.
    let rules = rules();
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    // 6 hours out + 41 back = 47 travel hours (the wait for noon is not counted).
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(41)]);
    let report = look(&rules, &mut state, &mut ways, at(10, 2));
    assert!(the_job(&state, 0).is_some());
    assert!(report.destinations >= 1);
}

#[test]
fn the_supplies_are_found_by_a_fixed_point_and_the_dispatched_load_decides_against_the_limit() {
    // Food so heavy that on foot nothing can be carried: only the free hand cart makes the trip, and its pace falls with the weight aboard.
    let mut rules = rules_with(&["hand_cart"]);
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 15_000;
        }
    }
    rules.expedition.foot_people = 1;
    let attempt = |limit: u64| {
        let mut rules = rules.clone();
        rules
            .expedition
            .limit_hours
            .insert("peasant".to_owned(), limit);
        let home = home_place(&rules, "home", 40, 40);
        let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
        let mut ways = Table::default().both("home", "dest", vec![paced(40)], vec![paced(40)]);
        look(&rules, &mut state, &mut ways, at(10, 2));
        let plan = the_job(&state, 0).cloned();
        (rules, state, plan)
    };
    let (rules_big, state_big, plan) = attempt(10_000);
    let plan = plan.expect("a trip within a very long limit");
    assert!(plan.vehicles.len() == 1, "the cart makes it");
    let hours_with_supplies = travel_hours(&rules_big, &state_big, &plan, hours(at(10, 2)));
    // The trip without the supplies' own weight would go faster: the dispatched load is what every check uses.
    let mut bare = plan.clone();
    bare.supplies = vec![0; rules.goods.len()];
    let bare_hours = travel_hours(&rules_big, &state_big, &bare, hours(at(10, 2)));
    assert!(
        bare_hours < hours_with_supplies,
        "{bare_hours} < {hours_with_supplies}"
    );
    let limit_down = u64::try_from(hours_with_supplies.floor().to_integer()).unwrap();
    let limit_up = u64::try_from(hours_with_supplies.ceil().to_integer()).unwrap();
    assert!(
        limit_down < limit_up,
        "the trip is not a whole number of hours"
    );
    assert!(
        limit_down >= u64::try_from(bare_hours.ceil().to_integer()).unwrap(),
        "the limit is above what the bare trip needs"
    );
    assert!(
        attempt(limit_down).2.is_none(),
        "over the limit by its supplies' weight"
    );
    assert!(attempt(limit_up).2.is_some(), "within it");
}

/// CK-461 rule 2, the way back with the load really carried: a return load that slows the cart takes the travel over the limit, which only
/// the load the exchange really gave shows (the plan is first settled with the load of the round before).
#[test]
fn a_return_load_that_slows_the_cart_takes_the_travel_over_the_limit() {
    let mut rules = rules_with(&["hand_cart"]);
    for item in &mut rules.goods {
        if item.id == "white_fish" {
            item.weight_g = 20_000;
        }
    }
    rules.expedition.foot_people = 1;
    let attempt = |limit: u64| {
        let mut rules = rules.clone();
        rules
            .expedition
            .limit_hours
            .insert("peasant".to_owned(), limit);
        let home = home_place(&rules, "home", 40, 40);
        let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
        let mut ways = Table::default().both("home", "dest", vec![paced(20)], vec![paced(20)]);
        let report = look(&rules, &mut state, &mut ways, at(10, 2));
        let plan = the_job(&state, 0).cloned();
        (rules, state, plan, report)
    };
    let (rules_big, state_big, plan, _) = attempt(10_000);
    let plan = plan.expect("a trip within a very long limit");
    let carried = travel_hours(&rules_big, &state_big, &plan, hours(at(10, 2)));
    // The same trip with nothing carried back goes faster: what the exchange gave home is what slows the way back.
    let mut empty = plan.clone();
    empty.wanted = vec![0; rules.goods.len()];
    let bare = travel_hours(&rules_big, &state_big, &empty, hours(at(10, 2)));
    assert!(&bare + ratio(2, 1) < carried, "{bare} against {carried}");
    let down = u64::try_from(carried.floor().to_integer()).unwrap();
    let up = u64::try_from(carried.ceil().to_integer()).unwrap();
    assert!(
        ratio(u128::from(down), 1) >= bare.clone(),
        "the limit is above what the trip needs with nothing carried back"
    );
    // At a limit between them the plan passes the settlement (it is worked in full: `plans` counts it) and is refused by the way back
    // with the load really carried, which no refusal at the settlement counts.
    let (_, _, refused, report) = attempt(down);
    assert!(refused.is_none(), "over the limit by the load carried back");
    assert!(
        report.plans > 0,
        "the plan was worked in full before it was refused: {report:?}"
    );
    // The positive control: a limit that holds the carried load keeps the plan, with the same load.
    let (_, _, kept, _) = attempt(up);
    let kept = kept.expect("within the limit with the load carried");
    assert_eq!(kept.wanted, plan.wanted);
}

/// Every pop of every place has looked at hour `last`, with nothing pending.
fn all_looked(state: &mut EconomyState, last: u64) {
    for place in &mut state.places {
        for pop in 0..place.pops.len() {
            place
                .trade
                .looks
                .insert(u32::try_from(pop).unwrap(), Look { last, rest: None });
        }
    }
}

fn quiet_world(rules: &Rules) -> EconomyState {
    // Nobody wants anything the other place has, so a look makes no job and only the clock is seen.
    let mut a = place(rules, 3);
    a.id = "a".to_owned();
    let mut b = place(rules, 3);
    b.id = "b".to_owned();
    for place in [&mut a, &mut b] {
        settle_the_rest(rules, place, &[]);
    }
    world(vec![a, b])
}

#[test]
fn a_trader_looks_again_after_720_hours_and_a_pending_rest_look_after_it_clears() {
    let rules = rules();
    let mut state = quiet_world(&rules);
    let mut ways = Table::default().both("a", "b", vec![fixed(2)], vec![fixed(2)]);
    let start = hours(at(2, 0));
    all_looked(&mut state, start);
    state.places[0]
        .trade
        .looks
        .get_mut(&peasant())
        .unwrap()
        .rest = Some(start + 100);
    // Nothing is due until the rest look's hour, the 720-hour timer's being later.
    for hour in start + 1..start + 100 {
        assert_eq!(
            step(&rules, &mut state, &mut ways, hour).looks,
            0,
            "hour {hour}"
        );
    }
    let rest = step(&rules, &mut state, &mut ways, start + 100);
    assert_eq!((rest.looks, rest.by_rest, rest.by_timer), (1, 1, 0));
    assert_eq!(
        state.places[0].trade.looks[&peasant()],
        Look {
            last: start + 100,
            rest: None
        },
        "a look sets the last look and clears the pending one"
    );
    assert_eq!(
        step(&rules, &mut state, &mut ways, start + 101).looks,
        0,
        "none the hour after"
    );
    // The others' timers fall due 720 hours after their last look.
    let mut seen = 0;
    for hour in start + 102..=start + 720 {
        let report = step(&rules, &mut state, &mut ways, hour);
        if report.looks > 0 {
            assert_eq!(hour, start + 720);
            assert_eq!(report.by_timer, 5, "the five that had not looked since");
            seen += 1;
        }
    }
    assert_eq!(seen, 1);
    // The peasant that looked at start + 100 is due at start + 820.
    assert_eq!(step(&rules, &mut state, &mut ways, start + 819).looks, 0);
    assert_eq!(step(&rules, &mut state, &mut ways, start + 820).by_timer, 1);
}

#[test]
fn an_early_timer_look_clears_the_rest_look_and_coincident_triggers_make_one_look() {
    let rules = rules_with(&["hand_cart"]);
    let mut state = quiet_world(&rules);
    let mut ways = Table::default().both("a", "b", vec![fixed(2)], vec![fixed(2)]);
    let now = hours(at(12, 6));
    all_looked(&mut state, now);
    // The timer and the rest fall due in the same hour: one look, counted under both.
    state.places[0].trade.looks.insert(
        peasant(),
        Look {
            last: now - 720,
            rest: Some(now),
        },
    );
    let report = step(&rules, &mut state, &mut ways, now);
    assert_eq!((report.looks, report.by_timer, report.by_rest), (1, 1, 1));
    assert_eq!(state.places[0].trade.looks[&peasant()].rest, None);
    // The timer comes first, with the rest look still seven hours away: the look clears it, so nothing is due then.
    state.places[0].trade.looks.insert(
        peasant(),
        Look {
            last: now + 1 - 720,
            rest: Some(now + 8),
        },
    );
    assert_eq!(step(&rules, &mut state, &mut ways, now + 1).by_timer, 1);
    assert_eq!(state.places[0].trade.looks[&peasant()].rest, None);
    for hour in now + 2..now + 12 {
        assert_eq!(
            step(&rules, &mut state, &mut ways, hour).looks,
            0,
            "hour {hour}"
        );
    }
}

#[test]
fn a_return_at_hour_100_gives_one_look_at_112_and_none_at_113_and_an_early_look_clears_it() {
    // A real trip, home in the hour it was expected, and the look that follows the rest.
    let mut rules = herd_rules();
    let mut state = expedition_tests::two_places(&mut rules);
    rules.expedition.looks = true;
    let mut ways = Table::default();
    let made = hours(at(10, 5));
    state
        .order_trade(
            &rules,
            0,
            PEASANT,
            expedition_tests::the_plan(&rules, 6, 5),
            made,
        )
        .unwrap();
    all_looked(&mut state, made - 1);
    let mut home_at = None;
    for hour in made..made + 200 {
        let report = step(&rules, &mut state, &mut ways, hour);
        if let Some(rest) = state.places[0].trade.looks[&peasant()].rest {
            home_at.get_or_insert((hour, rest));
        }
        if let Some((back, rest)) = home_at {
            assert_eq!(
                rest,
                back + 12,
                "the rest look is pending at the hour it unloaded plus 12"
            );
            if hour < rest {
                assert_eq!(report.looks, 0, "hour {hour}");
            } else if hour == rest {
                assert_eq!((report.looks, report.by_rest), (1, 1));
            } else if hour == rest + 1 {
                assert_eq!(report.looks, 0, "none at 113");
                return;
            }
        }
    }
    panic!("the trip never came home");
}

fn water(hours: u64) -> Leg {
    Leg {
        mode: Mode::Water,
        ..fixed(hours)
    }
}

/// A destination whose monks have the money to pay for all they want: the market funds a want from the value of what a pop has to spare
/// (at base prices), so a trade is as big as the monks' budget lets it be, which the cases that count on a size give them.
fn funded(rules: &Rules, mut place: PlaceState) -> PlaceState {
    spare(rules, &mut place, CLERGY, "oats", 1000);
    place
}

#[test]
fn two_traders_in_one_hour_the_first_ones_forecast_changes_the_seconds_choice() {
    let mut rules = rules();
    // Light barley, so what a cart carries is not what limits the trade.
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    // A second trader, the labourers, wants the same fish with the same barley to give, and has a cart of its own.
    want(&rules, &mut home, THIRD, "white_fish", 40);
    spare(&rules, &mut home, THIRD, "barley", 40);
    home.trade.vehicles.push(Vehicle {
        number: 2,
        kind: 0,
        pop: u32::try_from(THIRD).unwrap(),
        free: true,
        materials: None,
    });
    let build = |home: PlaceState| {
        let mut state = world(vec![
            home,
            funded(&rules, dest_place(&rules, "near", 25, 100)),
            funded(&rules, dest_place(&rules, "rich", 50, 100)),
        ]);
        let mut ways = Table::default()
            .both("home", "near", vec![fixed(6)], vec![fixed(6)])
            .both("home", "rich", vec![fixed(12)], vec![fixed(12)]);
        look(&rules, &mut state, &mut ways, at(10, 2));
        state
    };
    let state = build(home.clone());
    let destination = |state: &EconomyState, pop: usize| {
        let trade = &state.places[0].trade;
        let planned = trade
            .jobs
            .iter()
            .find(|job| job.pop as usize == pop)
            .and_then(|job| match &job.kind {
                JobKind::Trade { plan } => Some(plan.destination),
                _ => None,
            })
            .or_else(|| {
                trade
                    .expeditions
                    .iter()
                    .find(|expedition| expedition.trader as usize == pop)
                    .map(|expedition| expedition.plan.destination)
            });
        planned.map(|destination| state.places[destination as usize].id.clone())
    };
    assert_eq!(
        destination(&state, PEASANT).as_deref(),
        Some("rich"),
        "the first has the most fish to gain there"
    );
    assert_eq!(
        destination(&state, THIRD).as_deref(),
        Some("near"),
        "the fish the first is to take from rich is spoken for: 10 are left there against 25 at near"
    );
    // Alone, the second trader would have gone to the richer place.
    let mut alone = home;
    want(&rules, &mut alone, PEASANT, "white_fish", 0);
    let state = build(alone);
    assert_eq!(destination(&state, THIRD).as_deref(), Some("rich"));
}

#[test]
fn a_plan_on_foot_is_chosen_over_a_cart_when_it_costs_less_to_run() {
    let mut rules = rules();
    // The case is about what the trip costs, not the limit: a peasant's limit here is the 168 hours it was written for.
    rules
        .expedition
        .limit_hours
        .insert("peasant".to_owned(), 168);
    // The cart takes four people and eats for them all; a few on foot do the same trade for less food.
    for vehicle in &mut rules.vehicles {
        vehicle.crew_full = 4;
        vehicle.crew_fewest = 4;
    }
    let mut home = home_place(&rules, "home", 40, 40);
    // Barley is dearer than oats for its hunger, so the supplies are oats.
    set_price(&rules, &mut home, "barley", 2);
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    // A trip of some days, so that the food counts whole units of oats (1,800 hundredths each).
    let mut ways = Table::default().both("home", "dest", vec![fixed(60)], vec![fixed(60)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    assert!(plan.vehicles.is_empty(), "on foot, not the cart");
    assert!(
        plan.people.iter().map(|(_, count)| count).sum::<u64>() < 4,
        "fewer mouths than the cart's four"
    );
}

#[test]
fn of_two_free_carts_of_one_kind_the_lower_numbered_is_used() {
    let rules = rules();
    let go = |numbers: [u64; 2]| {
        let mut home = home_place(&rules, "home", 40, 40);
        home.trade.vehicles.clear();
        for number in numbers {
            home.trade.vehicles.push(Vehicle {
                number,
                kind: 0,
                pop: peasant(),
                free: true,
                materials: None,
            });
        }
        let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
        state.trade.vehicles = 2;
        let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
        look(&rules, &mut state, &mut ways, at(10, 2));
        plan_of(&state).vehicles.clone()
    };
    assert_eq!(go([1, 2]), vec![1]);
    assert_eq!(
        go([2, 1]),
        vec![1],
        "whatever order the vehicles are listed in"
    );
}

#[test]
fn a_boat_alone_is_a_plan_when_the_way_has_no_land_leg_and_the_party_says_so() {
    let rules = rules_with(&["simple_barge"]);
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![water(6)], vec![water(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    assert_eq!(plan.vehicles, vec![1], "the barge");
    assert!(plan.out.iter().all(|leg| leg.mode == Mode::Water));
    assert!(
        ways.parties.contains(&("barge".to_owned(), true)),
        "the way was asked for the boat-only party: {:?}",
        ways.parties
    );
}

#[test]
fn the_ways_out_and_home_are_the_usual_route_of_their_kind_whatever_the_load_they_carry() {
    // A hand cart carries cargo out and fish back: heavy one way, light the other, so the two loads give different paces. The network is
    // asked only for the kind (CK-465): the same on land for both ways, so the route cannot follow the load, and each way's hours are the
    // route's at the pace of its own load.
    let rules = rules_with(&["hand_cart"]);
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![paced(10)], vec![paced(10)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    assert_eq!(plan.vehicles, vec![1]);
    let asked: Vec<_> = ways
        .asked
        .iter()
        .zip(&ways.directions)
        .filter(|(asked, _)| asked.0 == "home")
        .collect();
    assert!(
        asked.iter().any(|(_, way)| **way == Way::Out)
            && asked.iter().any(|(_, way)| **way == Way::Back)
    );
    assert!(
        asked.iter().all(|(asked, _)| asked.2 == Modes::LAND),
        "a cart on land is asked for its usual route on land, whatever the load"
    );
    // The two loads do give different paces, so the same route takes a different time each way.
    assert_eq!(plan.out, plan.back, "the same route both ways");
    assert_ne!(
        way_hours(&rules, &state, plan, &plan.out, &plan.cargo),
        way_hours(&rules, &state, plan, &plan.back, &plan.wanted),
        "the loads differ, so the hours of the one route do"
    );
}

#[test]
fn a_look_builds_the_vehicle_a_trip_needs_when_the_year_pays_and_looks_again_when_it_is_built() {
    let mut rules = rules_with(&["hand_cart"]);
    // Food so heavy that nothing is carried on foot.
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 15_000;
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    home.trade.vehicles.clear();
    // Two hardwood for the cart, in the peasant's store.
    home.pops[PEASANT].stock[good(&rules, "hardwood")] += 2;
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    let made = hours(at(10, 2));
    let report = step(&rules, &mut state, &mut ways, made);
    assert_eq!(report.builds, 1, "{report:?}");
    let job = &state.places[0].trade.jobs[0];
    let JobKind::Build { trip, .. } = &job.kind else {
        panic!("a build");
    };
    assert_eq!(
        trip.as_ref().unwrap().destination,
        1,
        "built for the trip to dest"
    );
    // A rest look pending when the build is done is cleared by the look that follows it (rule 16).
    state.places[0]
        .trade
        .looks
        .get_mut(&peasant())
        .unwrap()
        .rest = Some(made + 100);
    // Four hours later the vehicle is done and its trader looks at once, deciding afresh.
    let mut report = LookReport::default();
    for hour in made + 1..=made + 4 {
        report = step(&rules, &mut state, &mut ways, hour);
    }
    assert_eq!(report.by_build, 1, "{report:?}");
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
    assert_eq!(
        state.places[0].trade.looks[&peasant()],
        Look {
            last: made + 4,
            rest: None
        },
        "the look at the hour it was built, which cleared the pending rest look"
    );
    assert!(
        state.places[0]
            .trade
            .jobs
            .iter()
            .any(|job| matches!(job.kind, JobKind::Trade { .. }))
            || !state.places[0].trade.expeditions.is_empty(),
        "and the trip is made now it has the cart"
    );
}

#[test]
fn nothing_looks_when_the_rules_have_looks_off_and_a_save_holds_the_clocks() {
    let mut rules = rules();
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    rules.expedition.looks = false;
    let report = look(&rules, &mut state, &mut ways, at(10, 2));
    assert_eq!(report, LookReport::default());
    assert!(
        state
            .places
            .iter()
            .all(|place| place.trade.looks.is_empty())
    );
    assert!(ways.asked.is_empty());
    // With looks on, the clocks are in the saved state and come back whole.
    rules.expedition.looks = true;
    look(&rules, &mut state, &mut ways, at(10, 2));
    state.places[0].trade.looks.insert(
        peasant(),
        Look {
            last: 5,
            rest: Some(9),
        },
    );
    fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, state);
    validate_trade_state_at(&rules, &loaded, hours(at(10, 3))).unwrap();
    // A look of a pop that does not exist, or one that has not happened yet, is refused.
    let mut bad = state.clone();
    bad.places[0].trade.looks.insert(
        99,
        Look {
            last: 5,
            rest: None,
        },
    );
    assert!(validate_trade_state_at(&rules, &bad, hours(at(10, 3))).is_err());
    let mut bad = state.clone();
    bad.places[0].trade.looks.insert(
        peasant(),
        Look {
            last: hours(at(10, 3)) + 1,
            rest: None,
        },
    );
    assert!(validate_trade_state_at(&rules, &bad, hours(at(10, 3))).is_err());
}

#[test]
fn a_game_saved_between_a_look_and_the_next_noon_goes_on_as_the_unbroken_game_would() {
    let rules = rules();
    let mut unbroken = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    let start = hours(at(10, 2));
    step(&rules, &mut unbroken, &mut ways, start);
    for hour in start + 1..start + 5 {
        step(&rules, &mut unbroken, &mut ways, hour);
    }
    fixtures::save_fixture_prices(&mut unbroken);
    let mut bytes = Vec::new();
    unbroken.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, unbroken);
    let mut ways_loaded = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    // Through the noons, then the payday of the 1st of April and its noon, which the looks' state must go through as well.
    let april = Date {
        month: 4,
        day: 1,
        ..at(1, 12)
    };
    let payday = hours(april);
    for hour in start + 5..payday {
        step(&rules, &mut unbroken, &mut ways, hour);
        step(&rules, &mut loaded, &mut ways_loaded, hour);
        assert_eq!(loaded, unbroken, "hour {hour}");
    }
    for game in [&mut unbroken, &mut loaded] {
        run_daily_economy(&rules, game, april).unwrap();
    }
    let mut report = [LookReport::default(), LookReport::default()];
    run_trade_hour_with_looks(&rules, &mut unbroken, april, &mut ways, &mut report[0]).unwrap();
    run_trade_hour_with_looks(&rules, &mut loaded, april, &mut ways_loaded, &mut report[1])
        .unwrap();
    assert_eq!(loaded, unbroken, "the payday and its noon");
    assert_eq!(report[0], report[1]);
}

#[test]
fn when_it_cannot_have_all_it_wants_the_worth_it_can_pay_is_divided_among_the_goods_in_the_ratio_of_their_deficits()
 {
    let mut rules = rules();
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    // The peasant lacks 30 fish and 10 honey and can pay 12 barley, at one a unit everywhere: not enough for both. Honey is the
    // smaller bulk and would be bought first and in full; the worth is divided 3 to 1 instead.
    let mut home = home_place(&rules, "home", 30, 12);
    want(&rules, &mut home, PEASANT, "honey", 10);
    set_price(&rules, &mut home, "honey", 4);
    let mut dest = dest_place(&rules, "dest", 100, 100);
    spare(&rules, &mut dest, CLERGY, "honey", 100);
    set_price(&rules, &mut dest, "honey", 1);
    let mut state = world(vec![home, dest]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    let (fish, honey) = (good(&rules, "white_fish"), good(&rules, "honey"));
    assert_eq!(
        (plan.wanted[fish], plan.wanted[honey]),
        (9, 3),
        "12 of worth in the ratio 30 to 10"
    );
}

#[test]
fn only_a_plan_that_gains_is_a_candidate_so_a_cheap_plan_that_does_nothing_does_not_hide_one_that_pays()
 {
    // On foot with one person nothing can be carried beside the food (barley weighs a pack): it costs least and gains nothing. The cart
    // costs more and pays; the trader takes it.
    let rules = rules();
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    assert!(
        !plan.cargo.iter().all(|units| *units == 0),
        "it carries something"
    );
    assert!(plan.wanted.iter().any(|units| *units > 0));
}

/// A destination whose monks hold all their fish in a private account in a storehouse, `fish` of it above their target.
fn storehouse_dest(rules: &Rules, id: &str, fish: u64, barley: u64) -> PlaceState {
    let mut dest = dest_place(rules, id, 0, barley);
    let house = storehouse(rules, &mut dest);
    let index = good(rules, "white_fish");
    let goal = std::mem::take(&mut dest.pops[CLERGY].stock[index]);
    account(&mut dest, house, CLERGY, index, goal + fish);
    dest
}

#[test]
fn goods_spoken_for_leave_what_a_place_would_offer_and_the_storehouse_accounts_still_balance() {
    let rules = rules();
    let fish = good(&rules, "white_fish");
    let mut dest = storehouse_dest(&rules, "dest", 30, 100);
    // What the monks keep for themselves, which no offer touches.
    let kept = {
        let bare = storehouse_dest(&rules, "dest", 0, 100);
        bare.buildings.iter().find_map(|building| {
            building
                .storehouse_accounts
                .as_ref()
                .map(|accounts| accounts.pops[CLERGY][fish])
        })
    }
    .unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[fish], 30, "the monks offer their account's fish");
    // Twenty are spoken for: the offer falls by twenty, the account with the physical stock, and the market still accepts the copy.
    let mut spoken = vec![0; rules.goods.len()];
    spoken[fish] = 20;
    swap::take_spoken(&rules, &mut dest, &spoken).unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[fish], 10);
    let house = dest
        .buildings
        .iter()
        .position(|building| building.storehouse_accounts.is_some())
        .unwrap();
    assert_eq!(
        dest.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[CLERGY][fish],
        kept + 10
    );
    assert_eq!(dest.buildings[house].stock[fish], kept + 10);
    // More than is on offer is spoken for in vain: nothing the place keeps is taken, and the offer is gone, not negative.
    spoken[fish] = 500;
    swap::take_spoken(&rules, &mut dest, &spoken).unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[fish], 0);
    assert_eq!(
        dest.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[CLERGY][fish],
        kept,
        "what the monks keep for themselves is not touched"
    );
    assert_eq!(dest.buildings[house].stock[fish], kept);
}

#[test]
fn two_successive_looks_at_a_destination_that_offers_account_backed_stock_both_succeed_and_the_second_finds_less()
 {
    let mut rules = rules();
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    want(&rules, &mut home, THIRD, "white_fish", 40);
    spare(&rules, &mut home, THIRD, "barley", 40);
    home.trade.vehicles.push(Vehicle {
        number: 2,
        kind: 0,
        pop: u32::try_from(THIRD).unwrap(),
        free: true,
        materials: None,
    });
    let mut state = world(vec![home, storehouse_dest(&rules, "rich", 50, 100)]);
    let mut ways = Table::default().both("home", "rich", vec![fixed(6)], vec![fixed(6)]);
    // The second look used to fail with "storehouse physical stock differs from its accounts" on the first trip's staged copy.
    look(&rules, &mut state, &mut ways, at(10, 2));
    let fish = good(&rules, "white_fish");
    let wanted = |pop: usize| {
        state.places[0]
            .trade
            .jobs
            .iter()
            .find(|job| job.pop as usize == pop)
            .and_then(|job| match &job.kind {
                JobKind::Trade { plan } => Some(plan.wanted[fish]),
                _ => None,
            })
            .or_else(|| {
                state.places[0]
                    .trade
                    .expeditions
                    .iter()
                    .find(|expedition| expedition.trader as usize == pop)
                    .map(|expedition| expedition.plan.wanted[fish])
            })
    };
    let (first, second) = (wanted(PEASANT).unwrap(), wanted(THIRD).unwrap());
    assert!(first > 0 && second > 0, "{first} {second}");
    assert!(
        first + second <= 50,
        "the second plans only what the first left: {first} + {second}"
    );
}

/// A land leg of `work` hours at walking pace.
fn land_work(work: u64) -> Leg {
    paced(work)
}

/// A water leg of `work` hours at walking pace.
fn water_work(work: u64) -> Leg {
    Leg {
        mode: Mode::Water,
        ..paced(work)
    }
}

#[test]
fn a_party_on_land_and_water_is_given_the_usual_route_and_not_the_one_that_is_quickest_at_the_paces_of_its_load()
 {
    // A wagon, slower on land than the currach is on water, carrying the currach over the land. Two ways, both land then water: one mostly on
    // land, one mostly on the water. At walking pace on every leg (the usual route, CK-465) the first is the shorter (41 against 49 hours);
    // at the paces each leg is really travelled at the second would be the quicker by far, and the only one that gets the round trip under
    // the peasant's 168 hours. Before CK-465 the search followed the load's paces and chose it. The route no longer depends on the load, so
    // the trip is made on the first and is over the limit: refused, and the second is never given.
    let mut rules = rules_with(&["covered_wagon", "currach"]);
    // The case is about paces, not the limit: a peasant's limit here is the 168 hours it was written for.
    rules
        .expedition
        .limit_hours
        .insert("peasant".to_owned(), 168);
    // A slow wagon (the only land vehicle with room for the currach), and light barley, so what it carries is not what limits the trade.
    rules.vehicles[0].land_pace_pm = Some(500);
    // Each carries the other: the currach rides in the wagon on land and the wagon, made smaller, rides in the currach on water.
    rules.vehicles[0].carried_ml = Some(2_000_000);
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    home.trade.vehicles.push(Vehicle {
        number: 2,
        kind: 1,
        pop: peasant(),
        free: true,
        materials: None,
    });
    let mostly_land = vec![land_work(40), water_work(1)];
    let mostly_water = vec![land_work(1), water_work(48)];
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    let mut ways = Table::default().either(
        "home",
        "dest",
        vec![mostly_land.clone(), mostly_water.clone()],
    );
    look(&rules, &mut state, &mut ways, at(10, 2));
    // The case's set-up: at walking pace on every leg the mostly-land way is the quicker, so it is the usual route; at the real paces it is
    // over the limit and the mostly-water way is inside it.
    let usual = Paces::uniform(1000);
    assert!(
        at_paces(&mostly_land, usual) < at_paces(&mostly_water, usual),
        "at walking pace on every leg the mostly-land way is the quicker"
    );
    assert!(
        the_job(&state, 0).is_none(),
        "the usual route is the mostly-land way, which the slow wagon takes over the limit: {:?}",
        the_job(&state, 0)
    );
    assert!(
        ways.asked
            .iter()
            .any(|(home, _, modes)| home == "home" && *modes == Modes::BOTH),
        "the wagon and the currach were asked for on both modes: {:?}",
        ways.asked
    );
}

/// The refusal case's rules: the wagon and the currach each carry the other (the currach rides in the wagon on land, the wagon, made
/// smaller, in the currach on water). With `fills` the wagon takes all of the currach's space, so the pair makes the water leg bare and no
/// provisions fit beside it; without, the wagon leaves room for them.
fn wagon_and_currach(fills: bool) -> Rules {
    let mut rules = rules_with(&["covered_wagon", "currach"]);
    rules.vehicles[0].carried_g = Some(rules.vehicles[1].carries_g.min(700_000));
    rules.vehicles[0].carried_ml = Some(if fills {
        rules.vehicles[1].carries_ml
    } else {
        rules.vehicles[1].carries_ml - 1_000_000
    });
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    rules
}

/// A trader holding the wagon (number 1) and the currach (number 2), with a destination.
fn wagon_and_currach_world(rules: &Rules) -> EconomyState {
    let mut home = home_place(rules, "home", 40, 40);
    home.trade.vehicles.push(Vehicle {
        number: 2,
        kind: 1,
        pop: peasant(),
        free: true,
        materials: None,
    });
    world(vec![home, dest_place(rules, "dest", 100, 100)])
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One case: the isolated pair, its control, the chosen all-land pair and the carrying facts."
)]
fn a_mixed_pair_that_fits_bare_and_not_with_its_supplies_is_refused_and_the_all_land_pair_takes_the_dry_way()
 {
    // CK-465 rule 3, reviews 1 and 2. Only the shapes that carry the currach are given ways (`only_with_a_boat`), so the wagon alone is no
    // competitor: the plans worked are the pair's. Home and the destination are joined by a mixed way (land, then water), the quicker at
    // walking pace, which is the usual route of the pair allowed both modes, and by a dry way, which is the usual route of the same pair
    // wholly on land.
    //   The pair allowed both modes needs its crew on the water leg (the currach's, the most any leg needs): it makes that leg bare, and once the
    // supplies for the trip come aboard (`settle`'s next pass, after the bare timing) the wagon, filling the currach, leaves them no room, so
    // the shape is refused there. It is not moved to the dry way: with only the mixed way given, no plan is made at all. The pair wholly on
    // land is a shape of its own with the dry way as its usual route, and it is the plan chosen, on the legs its last timing used.
    let rules = wagon_and_currach(true);
    let mixed = vec![land_work(2), water_work(2)];
    let dry = vec![land_work(10)];
    let usual = Paces::uniform(1000);
    assert!(
        at_paces(&mixed, usual) < at_paces(&dry, usual),
        "the mixed way is the quicker at walking pace on both modes"
    );
    assert_eq!(at_paces(&mixed, Modes::LAND.usual_paces()), None);
    let table = |options: Vec<Vec<Leg>>| {
        Table {
            only_with_a_boat: true,
            ..Table::default()
        }
        .either("home", "dest", options)
    };
    let run = |rules: &Rules, options: Vec<Vec<Leg>>| {
        let mut state = wagon_and_currach_world(rules);
        let mut ways = table(options);
        let report = look(rules, &mut state, &mut ways, at(10, 2));
        let plan = the_job(&state, 0).cloned();
        (report, plan, ways)
    };
    // Isolated: with only the mixed way given the pair is tried on both modes and refused, and no other shape has a way.
    let (alone, none, ways) = run(&rules, vec![mixed.clone()]);
    assert!(none.is_none(), "no trip is made over the mixed way alone");
    assert_eq!(alone.plans, 0, "no plan is worked in full");
    assert!(
        alone.refused > 0,
        "the pair was tried and refused: {alone:?}"
    );
    assert!(
        ways.asked
            .iter()
            .zip(&ways.parties)
            .any(|((_, _, modes), (profile, boat_only))| {
                profile == "currach" && !boat_only && *modes == Modes::BOTH
            }),
        "the shape allowed both modes was tried: {:?}",
        ways.asked
    );
    // The control: the same trader and way with room left beside the wagon makes the trip over the mixed way, so it is the carrying fit
    // with the supplies aboard that refuses it.
    let roomy = wagon_and_currach(false);
    let (with_room, plan, _) = run(&roomy, vec![mixed.clone()]);
    assert!(with_room.plans > 0, "the pair with room left is worked");
    assert_eq!(
        plan.expect("a trip over the mixed way").out,
        mixed,
        "and it takes the mixed way"
    );
    // With both ways given the plan chosen is the pair wholly on land, by the dry way out and back: its last timing's legs.
    let (case, plan, _) = run(&rules, vec![mixed.clone(), dry.clone()]);
    let plan = plan.expect("a trip is made, the pair wholly on land");
    assert_eq!(
        plan.vehicles,
        vec![1, 2],
        "the wagon carrying the currach, not the wagon alone"
    );
    assert_eq!(
        plan.out, dry,
        "the dry way out is the route the last timing used"
    );
    assert_eq!(plan.back, dry, "and the dry way back");
    assert!(case.plans > alone.plans, "the all-land pair is worked");
    // With room left beside the wagon the same two ways give the mixed one, the quicker: it is only the fit with the supplies that sent
    // the pair to the dry way.
    let (_, roomy_plan, _) = run(&roomy, vec![mixed.clone(), dry.clone()]);
    assert_eq!(
        roomy_plan.expect("a trip with room left").out,
        mixed,
        "the pair with room left takes the quicker mixed way"
    );
    // The facts on the pair and the crews of the mixed shape (the currach's fewest and full crews), with the supplies the plan chosen
    // carries: bare the water leg is made, with supplies aboard it is not, and the supplies go by land.
    let vehicles: Vec<ExpeditionVehicle> = [(1, 0), (2, 1)]
        .iter()
        .map(|(number, kind)| ExpeditionVehicle {
            number: *number,
            kind: *kind,
            worn_hours: ratio(0, 1),
        })
        .collect();
    let nothing = vec![0; rules.goods.len()];
    assert!(
        plan.supplies.iter().any(|units| *units > 0),
        "the trip needs supplies: {:?}",
        plan.supplies
    );
    for people in [rules.vehicles[1].crew_fewest, rules.vehicles[1].crew_full] {
        assert!(
            expedition::assign_leg(&rules, &vehicles, people, &nothing, &nothing, Mode::Water)
                .is_some(),
            "bare, the pair with {people} people makes the water leg"
        );
        assert!(
            expedition::assign_leg(
                &rules,
                &vehicles,
                people,
                &nothing,
                &plan.supplies,
                Mode::Water
            )
            .is_none(),
            "with the supplies aboard the water leg has no room for them ({people} people)"
        );
    }
    let land_people: u64 = plan.people.iter().map(|(_, count)| count).sum();
    assert!(
        expedition::assign_leg(
            &rules,
            &vehicles,
            land_people,
            &nothing,
            &plan.supplies,
            Mode::Land
        )
        .is_some(),
        "and on land the pair with its {land_people} people takes them"
    );
}

#[test]
fn the_yearly_test_counts_the_trips_the_need_left_unmet_needs_not_the_year_s_gross_use() {
    // A cart that costs 60,000 to build (two hardwood at 30) against a trip that gains 26,000: it pays only if the need takes three trips
    // or more. The peasant lacks 9 fish and a trip brings 9, so the need is one trip, and a year of trips on that need would be a
    // single one however many the hours would allow: no vehicle is built. Lacking 40, it takes five trips and the cart is built.
    let build = |lack: u64, at_home: u64, hardwood: u64| {
        let mut rules = rules_with(&["hand_cart"]);
        for item in &mut rules.goods {
            if item.id == "barley" {
                item.weight_g = 15_000;
            }
        }
        let mut home = home_place(&rules, "home", lack, 40);
        home.trade.vehicles.clear();
        home.pops[PEASANT].stock[good(&rules, "hardwood")] += 2;
        set_price(&rules, &mut home, "hardwood", hardwood);
        // What another pop of the place has to spare of the fish the trader lacks.
        if at_home > 0 {
            spare(&rules, &mut home, THIRD, "white_fish", at_home);
        }
        let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
        let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
        step(&rules, &mut state, &mut ways, hours(at(10, 2)));
        // The builds of the peasant's place (the destination's own pops look too).
        state.places[0]
            .trade
            .jobs
            .iter()
            .filter(|job| matches!(job.kind, JobKind::Build { .. }))
            .count()
    };
    assert_eq!(
        build(9, 0, 30),
        0,
        "one trip fills the need and cannot pay for the cart"
    );
    assert_eq!(build(40, 0, 30), 1, "five trips can");
    assert_eq!(
        build(40, 40, 30),
        0,
        "with the fish to be had at home the need that cannot be met there is none, and one trip does not pay"
    );
    // The cart cheap enough for one trip to finance (two hardwood at 1: 2,000 against 26,000 a trip): it is built for a need that is
    // real, and not for one the home market covers (the one-trip floor used to build it for no need at all).
    assert_eq!(build(40, 0, 1), 1, "a real need builds the cheap cart");
    assert_eq!(
        build(40, 40, 1),
        0,
        "zero fish unmet at home builds nothing, however cheap the cart"
    );
}

#[test]
fn the_trips_a_year_are_the_fewer_of_the_whole_round_trips_that_fit_and_the_trips_the_unmet_need_takes()
 {
    // 100.9 hours a trip: 86 fit in 8,760, not the 87 that flooring the trip to 100 hours would give.
    assert_eq!(trips_in_a_year(8760, &ratio(1009, 10), &[(1000, 1)]), 86);
    assert_eq!(trips_in_a_year(8760, &ratio(100, 1), &[(1000, 1)]), 87);
    // The need counts: 40 short and 9 a trip is five trips, 9 short is one, however many the year holds.
    assert_eq!(trips_in_a_year(8760, &ratio(16, 1), &[(40, 9)]), 5);
    assert_eq!(trips_in_a_year(8760, &ratio(16, 1), &[(9, 9)]), 1);
    // The goods share trips: the trips are the most any of them takes.
    assert_eq!(trips_in_a_year(8760, &ratio(16, 1), &[(9, 9), (25, 10)]), 3);
    // A need of nothing is no trip: what home and the trips coming cover is not a reason to build.
    assert_eq!(trips_in_a_year(8760, &ratio(16, 1), &[]), 0);
    assert_eq!(trips_in_a_year(8760, &ratio(16, 1), &[(0, 9)]), 0);
}

#[test]
fn a_wagon_carrying_a_currach_is_tried_on_a_way_wholly_on_land_with_its_load_fitted_to_the_land_alone()
 {
    // With the shipped sizes the wagon cannot ride in the currach, so the pair can never make a leg on water, yet it makes a way wholly on
    // land: the plan restricted to land is asked for as the kind of travel on land alone (11d.2: the load must assign on
    // the itinerary's legs, not on every mode of the shape).
    let mut rules = rules_with(&["covered_wagon", "currach"]);
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    home.trade.vehicles.push(Vehicle {
        number: 2,
        kind: 1,
        pop: peasant(),
        free: true,
        materials: None,
    });
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let on_land =
        ways.asked
            .iter()
            .zip(&ways.parties)
            .any(|((_, _, modes), (profile, boat_only))| {
                profile == "currach" && !boat_only && *modes == Modes::LAND
            });
    assert!(on_land, "{:?} {:?}", ways.asked, ways.parties);
    assert!(
        ways.asked
            .iter()
            .all(|(_, _, modes)| modes.land || modes.water),
        "a way is never asked for with no mode allowed"
    );
}

#[test]
fn live_animals_spoken_for_leave_the_herd_offer_and_the_given_up_jobs_offer() {
    // A farm of nine cattle with a standard of seven offers two. One head spoken for leaves one on offer, and what is spoken for beyond
    // what is offered takes nothing from the herd's standard. (The staged copy is where the book is read; the real place is untouched.)
    let rules = rules();
    let cattle = good(&rules, "cattle");
    let mut dest = dest_place(&rules, "dest", 0, 100);
    cattle_farm(&rules, &mut dest, 9, &[(CLERGY, 1)]);
    let untouched = dest.clone();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[cattle], 2, "nine head over a standard of seven");
    let mut spoken = vec![0; rules.goods.len()];
    spoken[cattle] = 1;
    swap::take_spoken(&rules, &mut dest, &spoken).unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[cattle], 1);
    spoken[cattle] = 5;
    swap::take_spoken(&rules, &mut dest, &spoken).unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[cattle], 0);
    let farm = dest
        .buildings
        .iter()
        .position(|building| !building.herds.is_empty())
        .unwrap();
    assert_eq!(
        dest.buildings[farm].herds[0], 7,
        "the standard herd is kept"
    );
    // The animals a given-up job offers go the same way.
    let mut dest = untouched;
    dest.trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(CLERGY).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals: Vec::new(),
        stock: vec![0; rules.goods.len()],
        animals: {
            let mut held = vec![0; rules.herd_species.len()];
            held[0] = 3;
            held
        },
        fleece: BTreeMap::default(),
        hands: None,
        given_up: Some(0),
    });
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(
        offered[cattle], 5,
        "two from the herd and three from the job"
    );
    spoken[cattle] = 4;
    swap::take_spoken(&rules, &mut dest, &spoken).unwrap();
    let (_, offered) = swap::place_totals(&rules, &dest).unwrap();
    assert_eq!(offered[cattle], 1);
}

#[test]
fn a_departing_trader_s_cargo_and_supplies_leave_its_holding_before_the_visit_counts_them_aboard() {
    // The trader's holding at home is 50 barley, 20 of which travel as cargo, and 10 more of its own oats are the supplies. The visit adds
    // what it carries to what the pop holds, so the pop must hold only what stays behind: 30 and 0 (never 70 and 10, which would count the
    // cargo twice and hand the visitor the wealth tie-break it does not have).
    let rules = rules();
    let (barley, oats) = (good(&rules, "barley"), good(&rules, "oats"));
    let mut home = home_place(&rules, "home", 40, 0);
    home.pops[PEASANT].stock[barley] = 50;
    home.pops[PEASANT].stock[oats] = 10;
    let (mut cargo, mut supplies) = (vec![0; rules.goods.len()], vec![0; rules.goods.len()]);
    cargo[barley] = 20;
    supplies[oats] = 10;
    swap::stage_departure(&rules, &mut home, PEASANT, &cargo, &supplies).unwrap();
    assert_eq!(home.pops[PEASANT].stock[barley], 30);
    assert_eq!(home.pops[PEASANT].stock[oats], 0);
    // What the pop does not hold is not taken (a job that did not gather it all), and a storehouse account gives up its part with the
    // physical stock.
    let mut home = home_place(&rules, "home", 40, 0);
    home.pops[PEASANT].stock[barley] = 0;
    let house = storehouse(&rules, &mut home);
    account(&mut home, house, PEASANT, barley, 15);
    cargo[barley] = 20;
    swap::stage_departure(
        &rules,
        &mut home,
        PEASANT,
        &cargo,
        &vec![0; rules.goods.len()],
    )
    .unwrap();
    assert_eq!(
        home.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[PEASANT][barley],
        0
    );
    assert_eq!(home.buildings[house].stock[barley], 0);
    swap::place_totals(&rules, &home).expect("the accounts still balance");
}

#[test]
fn when_the_pack_binds_the_return_load_is_shared_among_the_wanted_goods_in_the_ratio_of_their_deficits_not_filled_in_order()
 {
    // On foot, a person's pack takes ten units of fish or honey (alike in weight and room): the trader lacks 30 fish and 10 honey and the
    // destination has plenty of both. The load is shared three to one in the ratio of the deficits, not eight of the first and none of
    // the second.
    let mut rules = rules_with(&[]);
    for item in &mut rules.goods {
        match item.id.as_str() {
            "white_fish" | "honey" => {
                item.weight_g = 1000;
                item.volume_ml = 2000;
            }
            "barley" => {
                item.weight_g = 100;
                item.volume_ml = 100;
            }
            _ => {}
        }
    }
    rules.expedition.foot_people = 1;
    let mut home = home_place(&rules, "home", 30, 40);
    set_price(&rules, &mut home, "white_fish", 40);
    set_price(&rules, &mut home, "honey", 40);
    want(&rules, &mut home, PEASANT, "honey", 10);
    let mut dest = dest_place(&rules, "dest", 100, 100);
    set_price(&rules, &mut dest, "honey", 1);
    spare(&rules, &mut dest, CLERGY, "honey", 100);
    let mut state = world(vec![home, dest]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    let (fish, honey) = (
        plan.wanted[good(&rules, "white_fish")],
        plan.wanted[good(&rules, "honey")],
    );
    assert!(
        fish > 0 && honey > 0,
        "both are carried: {fish} fish, {honey} honey"
    );
    assert!(
        fish > honey && fish <= 3 * honey + 3,
        "in the ratio of 30 to 10 deficits, in whole units: {fish} fish, {honey} honey"
    );
}

#[test]
fn a_fitting_load_is_not_skipped_when_whole_units_move_value_to_a_lighter_good() {
    // Two goods of equal weight in the split, prices 1,000 and 2,000, 14 and 13 to be had, masses 10 and 1, room for 21. Worth 2,000
    // gives (2, 0) and fits, 3,000 gives (3, 0) and does not, 4,000 gives (2, 1) and fits again: halving stops at (2, 0), and the lighter
    // good is left behind. The search must give the load that fits and has the most: (2, 1).
    let price = |good: usize| [1000_u128, 2000][good];
    let mass = |units: &[u64]| 10 * units[0] + units[1];
    let fits = |units: &[u64]| mass(units) <= 21;
    let fitted = fit_shares(&[(0, 1_000_000), (1, 1_000_000)], &[14, 13], price, &fits);
    assert_eq!(fitted, [2, 1]);
    // The second case of review 4: prices 1,000 and 3,000, 41 and 99 to be had, masses 3 and 1, room for 12. The budget of 6,000 splits to
    // (3, 1) at mass 10; a search that stepped over that interval returned (4, 0). The load that grows by the smaller share of its weight
    // keeps both goods, reaches that split and then uses the room that is left: (3, 3), to which nothing can be added.
    let price = |good: usize| [1000_u128, 3000][good];
    let fits = |units: &[u64]| 3 * units[0] + units[1] <= 12;
    let fitted = fit_shares(&[(0, 1_000_000), (1, 1_000_000)], &[41, 99], price, &fits);
    assert_eq!(fitted, [3, 3]);
    assert!(!fits(&[4, 3]) && !fits(&[3, 4]), "nothing can be added");
    // Review 5: four identical packs, first-fit. Goods 0 to 2 at their limits of 3, 3 and 7, good 3 at its limit of 1 (three more aboard as
    // supplies): [3, 3, 3, 1] fits, [3, 3, 4, 1] does not, [3, 3, 5, 1] does again (the packing is not monotone). A good dropped after
    // one refused unit stops at 3; the load nothing can be added to has 5.
    let price = |good: usize| [2000_u128, 4000, 4000, 5000][good];
    let packing = |units: &[u64]| {
        units[0] <= 3 && units[1] <= 3 && units[3] <= 1 && matches!(units[2], 0..=3 | 5)
    };
    let weights = [(0, 1_u128), (1, 1), (2, 1), (3, 3)];
    assert_eq!(
        fit_shares(&weights, &[3, 3, 7, 1], price, &packing),
        [3, 3, 5, 1]
    );
    // A load that fits whole is taken whole, and the share of an unequal split is kept where it fits.
    let price = |good: usize| [1000_u128, 2000][good];
    let mass = |units: &[u64]| 10 * units[0] + units[1];
    let fits = |units: &[u64]| mass(units) <= 21;
    assert_eq!(fit_shares(&[(0, 1), (1, 1)], &[1, 1], price, &fits), [1, 1]);
}

#[test]
fn the_split_is_by_the_share_of_each_target_not_by_the_units_short() {
    // Worked example G (r5 3.5 item 3): 40 short of a target of 100 fish is a 40 % share, 200 short of 1,000 barley is 20 %: the fish
    // weigh twice the barley, though the barley is five times the units.
    let (fish, barley) = (share_weight(40, 100), share_weight(200, 1000));
    assert_eq!(fish, 2 * barley);
    // After a trip already coming brings 20 of the fish the shares are alike, and nothing about the units has changed.
    assert_eq!(share_weight(20, 100), barley);
    assert_eq!(
        share_weight(5, 0),
        share_weight(9, 0),
        "a good with no target counts whole"
    );
}

#[test]
fn the_payment_out_is_fitted_to_the_modes_of_the_way_out_and_the_return_to_those_of_the_way_home() {
    // A wagon carrying a currach goes out wholly by land and comes home wholly by water. On land the wagon has room for nine of the
    // heavy barley it pays with; on water the currach (carrying the wagon) has room for two. The payment is fitted to the way out, so it
    // is more than the water would hold, and the return (fish) is fitted to the way home, so it is what the water holds.
    let mut rules = rules_with(&["covered_wagon", "currach"]);
    rules.vehicles[0].carried_ml = Some(2_000_000);
    rules.vehicles[0].carries_g = 3_000_000;
    rules.vehicles[1].carries_g = 1_000_000;
    for item in &mut rules.goods {
        match item.id.as_str() {
            "barley" => {
                item.weight_g = 120_000;
                item.volume_ml = 1000;
            }
            "white_fish" => {
                item.weight_g = 10_000;
                item.volume_ml = 1000;
            }
            _ => {}
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    // The supplies are oats, which are light, not the heavy barley, and a fish is worth the trip.
    set_price(&rules, &mut home, "barley", 5);
    set_price(&rules, &mut home, "white_fish", 400);
    home.trade.vehicles.push(Vehicle {
        number: 2,
        kind: 1,
        pop: peasant(),
        free: true,
        materials: None,
    });
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    state.trade.vehicles = 2;
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![water(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = the_job(&state, 0).expect("the trip is made");
    assert_eq!(plan.vehicles.len(), 2, "the wagon and the currach");
    assert!(plan.out.iter().all(|leg| leg.mode == Mode::Land));
    assert!(plan.back.iter().all(|leg| leg.mode == Mode::Water));
    let barley = plan.cargo[good(&rules, "barley")];
    assert!(
        barley > 2,
        "{barley} barley out: more than the water would hold"
    );
}

#[test]
fn four_identical_foot_packs_with_the_real_packer_take_the_load_a_refused_unit_did_not_end() {
    // Review 5 through the real `assign_leg`: four people on foot, each pack 21 litres and 14 kg; four goods of (5 L, 1 kg), (6 L, 1 kg),
    // (7 L, 1 kg) and (1 L, 6 kg), and three units of the last aboard as supplies. First-fit takes [3, 3, 3, 1], refuses [3, 3, 4, 1] and
    // takes [3, 3, 5, 1]: the fill goes on past the refusal.
    let mut rules = rules_with(&[]);
    rules.expedition.pack_g = 14_000;
    rules.expedition.pack_ml = 21_000;
    let goods = ["oats", "barley", "white_fish", "honey"].map(|id| good(&rules, id));
    for (index, (volume, weight)) in [(5000, 1000), (6000, 1000), (7000, 1000), (1000, 6000)]
        .into_iter()
        .enumerate()
    {
        rules.goods[goods[index]].volume_ml = volume;
        rules.goods[goods[index]].weight_g = weight;
    }
    let load = |units: [u64; 4]| {
        let mut load = vec![0_u64; rules.goods.len()];
        for (index, count) in units.into_iter().enumerate() {
            load[goods[index]] = count;
        }
        load
    };
    let mut supplies = vec![0_u64; rules.goods.len()];
    supplies[goods[3]] = 3;
    let fits = |trial: &[u64]| {
        let mut four = [0_u64; 4];
        for (index, slot) in four.iter_mut().enumerate() {
            *slot = trial[goods[index]];
        }
        expedition::assign_leg(&rules, &[], 4, &load(four), &supplies, Mode::Land).is_some()
    };
    let fits4 = |units: [u64; 4]| fits(&load(units));
    assert!(fits4([3, 3, 3, 1]));
    assert!(
        !fits4([3, 3, 4, 1]),
        "first-fit refuses one more of the third good"
    );
    assert!(fits4([3, 3, 5, 1]), "and takes two more");
    let price = |good: usize| [2000_u128, 4000, 4000, 5000][good];
    // The chooser works over the four goods as indices 0 to 3.
    let packing = |units: &[u64]| fits4([units[0], units[1], units[2], units[3]]);
    let fitted = fit_shares(
        &[(0, 1), (1, 1), (2, 1), (3, 3)],
        &[3, 3, 7, 1],
        price,
        &packing,
    );
    assert_eq!(fitted, [3, 3, 5, 1]);
}

#[test]
fn a_good_no_pack_can_hold_has_no_sizes_to_try_however_much_the_market_has() {
    // One shipped hardwood load on foot is heavier than a pack can hold: the bound is zero for any amount the market has to give, so the
    // fill never repacks 100,000 sizes of it; and the bound of a good that fits is what the carriers hold (a cart's room, the packs').
    let rules = rules();
    let hardwood = good(&rules, "hardwood");
    assert!(
        rules.goods[hardwood].weight_g > rules.expedition.pack_g,
        "the load is heavier than a pack"
    );
    assert_eq!(carrier_bound(&rules, &[], 4, hardwood, Mode::Land), 0);
    assert_eq!(carrier_bound(&rules, &[], 4, hardwood, Mode::Water), 0);
    let oats = good(&rules, "oats");
    let per_pack = (u128::from(rules.expedition.pack_g) / u128::from(rules.goods[oats].weight_g))
        .min(u128::from(rules.expedition.pack_ml) / u128::from(rules.goods[oats].volume_ml));
    assert_eq!(
        u128::from(carrier_bound(&rules, &[], 4, oats, Mode::Land)),
        4 * per_pack
    );
    // With a cart the carriers are the cart: its room, not the market's, is the most.
    let rules = rules_with(&["hand_cart"]);
    let cart = 0;
    let vehicles = [ExpeditionVehicle {
        number: 1,
        kind: u32::try_from(cart).unwrap(),
        worn_hours: ratio(0, 1),
    }];
    let bound = carrier_bound(&rules, &vehicles, 1, oats, Mode::Land);
    assert!(bound > 0 && bound < MOST_UNITS, "{bound}");
    assert_eq!(carrier_bound(&rules, &vehicles, 1, oats, Mode::Water), 0);
}

#[test]
fn a_look_plans_from_the_traders_own_shortfall_not_from_what_its_market_budget_funds() {
    // Review 6 (designer-7 on CK-445): the trader lacks 40 fish against its own target. What the market funds of that want (from the value
    // of what it has to spare) is another thing and does not limit the trip, nor does a waiting job's lack of the same fish take the
    // household's want away.
    let rules = rules();
    let fish = good(&rules, "white_fish");
    let mut home = home_place(&rules, "home", 40, 40);
    assert_eq!(
        swap::trader_view(&rules, &home, PEASANT).unwrap().deficit[fish],
        40
    );
    // Almost nothing to spare, so the market would fund little of the want.
    home.pops[PEASANT].stock[good(&rules, "barley")] -= 39;
    assert_eq!(
        swap::trader_view(&rules, &home, PEASANT).unwrap().deficit[fish],
        40
    );
    // A waiting job of the pop lacks five fish: the household's want of fish is still the 40, the job's five its own.
    let mut need = vec![0; rules.goods.len()];
    need[fish] = 5;
    home.trade.jobs.push(Job {
        number: 1,
        pop: peasant(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: need,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        hands: None,
        given_up: None,
    });
    assert_eq!(
        swap::trader_view(&rules, &home, PEASANT).unwrap().deficit[fish],
        40
    );
}

#[test]
fn a_waiting_ox_carts_draught_cattle_are_the_jobs_want_not_the_traders_deficit_or_target() {
    // Review 7: a real ox-cart build order that lacks one head of cattle, for a pop that owns no herds. The cattle are the job's own want
    // (the exchange funds it), so the look's cattle deficit and share target stay what the pop's own herd position makes them, as the
    // fish case keeps the household's own.
    let rules = rules();
    let (cattle, fish) = (good(&rules, "cattle"), good(&rules, "white_fish"));
    let species = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    let mut home = home_place(&rules, "home", 40, 40);
    let before = swap::trader_view(&rules, &home, PEASANT).unwrap();
    assert_eq!((before.deficit[cattle], before.target[cattle]), (0, 0));
    let mut need_animals = vec![0; rules.herd_species.len()];
    need_animals[species] = 1;
    home.trade.jobs.push(Job {
        number: 1,
        pop: peasant(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals,
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        hands: None,
        given_up: None,
    });
    let (_, job_animals) = trade::lacks(&rules, &home);
    assert_eq!(job_animals[PEASANT][species], 1, "the order lacks the head");
    let after = swap::trader_view(&rules, &home, PEASANT).unwrap();
    assert_eq!(
        (after.deficit[cattle], after.target[cattle]),
        (0, 0),
        "the build's draught animal is no want of the trader's own herd"
    );
    assert_eq!(after.deficit[fish], 40, "the fish case is as it was");
    assert_eq!(after.deficit, before.deficit);
    assert_eq!(after.target, before.target);
}

#[test]
fn live_animals_are_bounded_by_the_drovers_on_land_and_the_room_aboard_on_water() {
    // Review 7: a high-stock market of cattle made the fill ask the packer about 100,001 sizes although 20 head fit. The bound of a live
    // good is what the real packer allows: one drover for every `animals_per_drover` of the people left after the moving vehicles' fewest
    // crews, and on water what the boats hold of the species' space aboard. It is the largest load the packer accepts, for every species.
    let rules = rules();
    let none = vec![0; rules.goods.len()];
    let packs = |rules: &Rules, vehicles: &[ExpeditionVehicle], people, good, units, mode| {
        let mut cargo = vec![0; rules.goods.len()];
        cargo[good] = units;
        expedition::assign_leg(rules, vehicles, people, &cargo, &none, mode).is_some()
    };
    let largest = |rules: &Rules, vehicles: &[ExpeditionVehicle], people, good, mode| {
        (0..=MOST_UNITS.min(400))
            .take_while(|units| packs(rules, vehicles, people, good, *units, mode))
            .last()
            .unwrap()
    };
    let cattle = good(&rules, "cattle");
    // One person on foot drives 20 head and no more.
    let per = rules.expedition.animals_per_drover;
    assert_eq!(carrier_bound(&rules, &[], 1, cattle, Mode::Land), per);
    assert!(packs(&rules, &[], 1, cattle, per, Mode::Land));
    assert!(!packs(&rules, &[], 1, cattle, per + 1, Mode::Land));
    assert_eq!(carrier_bound(&rules, &[], 3, cattle, Mode::Land), 3 * per);
    assert_eq!(carrier_bound(&rules, &[], 3, cattle, Mode::Water), 0);
    // Two people with an ox-cart: the cart takes its fewest crew first, one person drives.
    let cart = [ExpeditionVehicle {
        number: 1,
        kind: 0,
        worn_hours: ratio(0, 1),
    }];
    assert_eq!(carrier_bound(&rules, &cart, 2, cattle, Mode::Land), per);
    assert!(packs(&rules, &cart, 2, cattle, per, Mode::Land));
    assert!(!packs(&rules, &cart, 2, cattle, per + 1, Mode::Land));
    // Every species, on land with a few people and aboard a currach: the bound is exactly the most the packer accepts.
    let boats = rules_with(&["currach"]);
    let boat = [ExpeditionVehicle {
        number: 1,
        kind: 0,
        worn_hours: ratio(0, 1),
    }];
    for name in ["cattle", "sheep", "pigs"] {
        let animal = good(&boats, name);
        for people in [1, 2, 5] {
            assert_eq!(
                carrier_bound(&boats, &[], people, animal, Mode::Land),
                largest(&boats, &[], people, animal, Mode::Land).min(400),
                "{name} on foot, {people} people"
            );
        }
        let aboard = carrier_bound(&boats, &boat, 4, animal, Mode::Water);
        assert!(aboard < MOST_UNITS, "{name} aboard: {aboard}");
        assert_eq!(
            aboard,
            largest(&boats, &boat, 4, animal, Mode::Water),
            "{name} aboard a currach"
        );
    }
}

#[test]
fn a_trip_is_planned_whatever_the_base_price_that_funds_the_market_budget() {
    // The same stocks, quotes and shortfall of 40 fish, with the barley's base price (what the market values a pop's spare at when it
    // funds wants) changed: the look still plans the trip, paid in the barley it takes (a barter trip is not limited by the home budget).
    let planned = |base: u64| {
        let mut rules = rules();
        for item in &mut rules.goods {
            if item.id == "barley" {
                item.base_price = base;
            }
        }
        let mut state = world(vec![
            home_place(&rules, "home", 40, 40),
            dest_place(&rules, "dest", 100, 100),
        ]);
        let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
        look(&rules, &mut state, &mut ways, at(10, 2));
        the_job(&state, 0).is_some()
    };
    assert!(planned(1));
    assert!(planned(5));
    assert!(planned(100));
}

/// A tidal stretch of no length whose planned wait, the worst the tide can give (CK-493 rule 6), is `wait` hours.
fn strand(wait: u64) -> Leg {
    Leg {
        fixed: ratio(u128::from(wait), 1),
        delays: Delays::AtStart,
        key: [1, 0, 0, 0],
        tide: Some([450_000, 0]),
        ..fixed(0)
    }
}

/// CK-493 rule 6, what the chooser packs: the planned worst wait of a tidal stretch is hours of the trip for the supplies and the wear it
/// takes, on the way out and on the way back alike (each tried alone: a trip with both over this cart's capacity is not made). A cart
/// wears a unit for each 12 hours, and a wait of 12 hours at the start of a way is one unit more than the same trip with none; the chosen
/// plan's supplies are those of the same trip with the wait as an ordinary delay. The return is long enough that its wait puts it over a
/// noon the bare trip is home before: the plan then plans, and packs, a meal more.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture, the three trips and what each must pack are read together."
)]
fn the_worst_wait_of_a_tidal_stretch_is_packed_as_supplies_and_wear_in_both_directions() {
    let mut rules = rules_with(&["hand_cart"]);
    rules.expedition.wear_hours = 12;
    // The trip is made by the cart (which wears): the barley is too heavy to carry on foot. A unit of food is small, so each noon more
    // is some units more.
    rules.expedition.foot_people = 1;
    let wear_id = rules.vehicles[0].wear.good.clone();
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 15_000;
        }
        // The wear goods are light: the cart carries what the long waits wear.
        if item.id == wear_id {
            item.weight_g = 1;
            item.volume_ml = 1;
        }
    }
    rules
        .expedition
        .limit_hours
        .insert("peasant".to_owned(), 10_000);
    let plan_of = |out: Vec<Leg>, back: Vec<Leg>| {
        let shown = format!(
            "{:?} {:?}",
            out.len(),
            back.last().map(|leg| leg.fixed.clone())
        );
        let mut home = home_place(&rules, "home", 40, 40);
        // The peasant holds the cart's wear goods the longer trips need.
        let wear_good = good(&rules, &rules.vehicles[0].wear.good);
        home.pops[PEASANT].stock[wear_good] += 1000;
        let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
        let mut ways = Table::default().both("home", "dest", out, back);
        look(&rules, &mut state, &mut ways, at(10, 2));
        the_job(&state, 0)
            .cloned()
            .unwrap_or_else(|| panic!("the trip is made: {shown}"))
    };
    let kind = rules
        .vehicles
        .iter()
        .find(|kind| kind.id == "hand_cart")
        .unwrap();
    let wear = (good(&rules, &kind.wear.good), kind.wear.units);
    // The kcal of the food a plan packs.
    let packed_kcal = |plan: &Plan| -> u64 {
        rules
            .goods
            .iter()
            .zip(&plan.supplies)
            .filter(|(item, _)| item.kcal > 0)
            .map(|(item, units)| item.kcal * units)
            .sum()
    };
    // A wait of one unit of wear.
    let wait = rules.expedition.wear_hours;
    // The way out reaches the destination before its first noon, the exchange is at that noon, and the way back starts then: a return of 16
    // walking hours is home before the next noon at any pace the cart has, and with the 12-hour wait it is not.
    for (label, bare_back, out, back, oracle_out, oracle_back, meal) in [
        (
            "out only",
            vec![paced(4)],
            vec![strand(wait), paced(4)],
            vec![paced(4)],
            vec![fixed(wait), paced(4)],
            vec![paced(4)],
            false,
        ),
        (
            "back only",
            vec![paced(16)],
            vec![paced(4)],
            vec![strand(wait), paced(16)],
            vec![paced(4)],
            vec![fixed(wait), paced(16)],
            true,
        ),
    ] {
        let bare = plan_of(vec![paced(4)], bare_back);
        assert!(
            !bare.vehicles.is_empty(),
            "{label}: the cart makes the trip"
        );
        let planned = plan_of(out, back);
        let oracle = plan_of(oracle_out, oracle_back);
        assert_eq!(
            planned.supplies, oracle.supplies,
            "{label}: the worst wait is packed as the same hours of delay are"
        );
        assert!(
            planned.supplies[wear.0] >= bare.supplies[wear.0] + wear.1,
            "{label}: the wear of the waited hours is packed"
        );
        assert_ne!(
            planned.supplies, bare.supplies,
            "{label}: more than the bare trip"
        );
        assert!(
            planned.planned_food_kcal >= bare.planned_food_kcal,
            "{label}: and the food of its noons"
        );
        if meal {
            assert!(
                planned.planned_food_kcal > bare.planned_food_kcal,
                "{label}: the wait puts the return over a noon: a meal more is planned, {} against {}",
                planned.planned_food_kcal,
                bare.planned_food_kcal
            );
            // The food packed covers the planned energy (the meal more included), and is no less than the bare trip's.
            assert!(
                num_rational::BigRational::from_integer(packed_kcal(&planned).into())
                    >= planned.planned_food_kcal
                    && packed_kcal(&planned) >= packed_kcal(&bare),
                "{label}: and the food packed covers it, {:?} against {:?}",
                planned.supplies,
                bare.supplies
            );
        }
    }
}

/// CK-494 rule 6, two boundaries in one trip (each turns by itself, so their effects add up), on the ways the two clippers make of a real
/// round trip (`fixtures::clipped_way`: the application's tests hold that they are what the clippers make): the two directions of one pair
/// of places of the shipped network, each cut so that the exact clipper's way takes a little over a whole number of hours and the
/// whole-number clipper's way takes it or less (an hour for the way out and a day for the way back, the first movement at 11:00). The
/// exact trip arrives at 12:00, trades at the next noon and is home at the noon after it: three noon meals. The whole-number trip arrives
/// at 11:00, trades that noon and is home at 11:00 the next day: one meal. Each plan is what its own ways give, walked at their pace.
#[test]
fn two_boundaries_in_one_trip_turn_together_and_each_plan_counts_what_its_own_hours_give() {
    let mut rules = rules_with(&[]);
    rules
        .expedition
        .limit_hours
        .insert("peasant".to_owned(), 10_000);
    let (out_exact, out_whole) = (
        clipped_way("meal_out", "exact"),
        clipped_way("meal_out", "whole"),
    );
    let (back_exact, back_whole) = (
        clipped_way("meal_back", "exact"),
        clipped_way("meal_back", "whole"),
    );
    assert_eq!(
        (out_exact.target, back_exact.target),
        (1, 24),
        "the boundaries the trip's times are set at"
    );
    assert_eq!(
        out_exact.pace, back_exact.pace,
        "the two directions of the trip are walked at one pace"
    );
    // The party is on foot, at the pace the ways were searched at (their hours are the hours of that pace).
    rules.expedition.walking_pace_pm = out_exact.pace;
    assert_eq!(
        out_exact.nodes,
        (back_exact.nodes.1, back_exact.nodes.0),
        "the way back runs between the places of the way out, the other way"
    );
    let plan_of = |out: Vec<Leg>, back: Vec<Leg>| {
        let home = home_place(&rules, "home", 40, 40);
        let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
        let mut ways = Table::default().both("home", "dest", out, back);
        // The look at 10:00 starts the trip, which moves from 11:00.
        look(&rules, &mut state, &mut ways, at(10, 10));
        the_job(&state, 0).cloned().expect("the trip is made")
    };
    let exact = plan_of(out_exact.legs, back_exact.legs);
    let whole = plan_of(out_whole.legs, back_whole.legs);
    // One noon meal of the trip's four people on foot, which the trip of an hour out and a day back (one meal) plans: the noons are
    // what the plans differ by.
    let meal = plan_of(vec![fixed(1)], vec![fixed(24)]).planned_food_kcal;
    assert_eq!(
        whole.planned_food_kcal, meal,
        "one noon meal on the whole-number ways"
    );
    assert_eq!(
        exact.planned_food_kcal,
        &meal * ratio(3, 1),
        "three noon meals on the exact ways"
    );
    // The same trips timed by whole hours that have the meals the spec counts: 1 and 49 hours are three.
    assert_eq!(
        plan_of(vec![fixed(1)], vec![fixed(49)]).planned_food_kcal,
        exact.planned_food_kcal
    );
    assert_eq!(
        plan_of(vec![fixed(1)], vec![fixed(48)]).planned_food_kcal,
        &meal * ratio(2, 1),
        "the noons are counted by the hours"
    );
}
