//! Profitable trips, destination selection and competing forecasts.

use super::*;
use ck_economy_consumption::fixtures::{dest_place, home_place, spare, want};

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
    // The monks go the other way for barley.
    assert_eq!(report.trades, 2);
    assert_eq!(
        ways.frozen, 4,
        "only the way each of the two chose, out and back, has its geometry frozen"
    );
    let _ = (
        THIRD,
        stock(&rules, &state.places[0], PEASANT, "white_fish"),
    );
}

#[test]
fn a_trip_that_does_not_gain_is_refused_and_the_look_is_still_recorded() {
    let rules = rules();
    // The destination has fish to spare but asks four times what fish costs at home: even at the most that home would pay, one and a
    // half times its price, what is brought is worth less than what is given up.
    let mut home = home_place(&rules, "home", 40, 40);
    set_price(&rules, &mut home, "white_fish", 1);
    let mut dest = dest_place(&rules, "dest", 100, 100);
    set_price(&rules, &mut dest, "white_fish", 4);
    let mut state = world(vec![home, dest]);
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
    home.trade
        .vehicles
        .push(Vehicle::given(&rules, (2, 0, THIRD), |_| true).unwrap());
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
