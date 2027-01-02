//! Travel limits, noon waits and supply convergence.

use super::*;
use ck_economy_consumption::fixtures::{dest_place, home_place};

/// A way of `hundredths` hundredths of an hour at every pace, on land (2350 is 23.5 hours).
fn fixed_hours(hundredths: u64) -> Leg {
    Leg {
        fixed: ratio(u128::from(hundredths), 100),
        ..fixed(0)
    }
}

#[test]
fn ck474_market_day_limit_refuses_the_look_and_reports_it() {
    let run = |capacity| {
        let mut rules = rules();
        for id in ["barley", "white_fish"] {
            let item = good(&rules, id);
            rules.goods[item].weight_g = 500;
        }
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        farm.market_capacity_ml_per_unit = 1_000_000_000;
        farm.market_capacity_g_per_unit = capacity;
        let mut dest = dest_place(&rules, "dest", 100, 100);
        fixtures::add_building(&rules, &mut dest, "farm", 1);
        let mut state = world(vec![home_place(&rules, "home", 40, 40), dest]);
        all_looked(&mut state, hours(at(10, 2)));
        state.places[0].trade.looks.remove(&peasant());
        let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
        let report = look(&rules, &mut state, &mut ways, at(10, 2));
        (report, the_job(&state, 0).is_some())
    };
    let (normal, has_plan) = run(1_000_000_000);
    assert!(
        has_plan,
        "the same exchange is feasible with an ample pool: {normal:?}"
    );
    let (limited, has_plan) = run(1);
    assert!(!has_plan, "a 1 g daily pool cannot carry a 500 g exchange");
    assert!(
        limited.refused > normal.refused,
        "the E-limit refusal is observed: {limited:?}"
    );
}

#[test]
fn ck474_a_second_market_noon_adds_exactly_one_meal_to_the_look() {
    let make_plan = |capacity| {
        let mut rules = rules_with(&[]);
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        farm.market_capacity_ml_per_unit = 1_000_000_000;
        farm.market_capacity_g_per_unit = capacity;
        let mut dest = dest_place(&rules, "dest", 100, 100);
        fixtures::add_building(&rules, &mut dest, "farm", 1);
        let mut state = world(vec![home_place(&rules, "home", 40, 40), dest]);
        all_looked(&mut state, hours(at(10, 2)));
        state.places[0].trade.looks.remove(&peasant());
        let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(7)]);
        look(&rules, &mut state, &mut ways, at(10, 2));
        the_job(&state, 0).cloned()
    };
    let one = make_plan(1_000_000_000).expect("the one-noon trip pays");
    assert_eq!(one.market_days, 1);
    let two = (1..=100)
        .map(|n| n * 1_000)
        .filter_map(make_plan)
        .find(|plan| plan.market_days == 2 && plan.people == one.people)
        .expect("a pool size gives the same party two market noons");
    assert_eq!(two.planned_food_kcal, one.planned_food_kcal * 2);
}

#[test]
fn ck474_non_agreeing_rounds_keep_the_fourth_result() {
    type Round = (Vec<u64>, u64, Vec<u64>, u64, Vec<u64>);
    #[derive(Default)]
    struct Rounds {
        rows: Vec<Round>,
        plans: u64,
    }
    impl LookObserver for Rounds {
        fn observe(&mut self, event: LookEvent) {
            if matches!(event, LookEvent::Plan) {
                self.plans += 1;
            }
        }
        fn convergence_round(
            &mut self,
            back: &[u64],
            days: u64,
            loaded: &[u64],
            next_days: u64,
            supplies: &[u64],
        ) {
            self.rows.push((
                back.to_vec(),
                days,
                loaded.to_vec(),
                next_days,
                supplies.to_vec(),
            ));
        }
    }
    let mut found = false;
    let mut max_rows = 0;
    let mut four_rounds = 0;
    let mut with_job = 0;
    for capacity in (500..=50_000).step_by(500) {
        let mut rules = rules_with(&[]);
        for item in &mut rules.goods {
            if item.kcal > 0 {
                item.kcal = 12_000;
            }
        }
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        farm.market_capacity_ml_per_unit = 1_000_000_000;
        farm.market_capacity_g_per_unit = capacity;
        let mut dest = dest_place(&rules, "dest", 100, 100);
        fixtures::add_building(&rules, &mut dest, "farm", 1);
        let mut state = world(vec![home_place(&rules, "home", 40, 40), dest]);
        all_looked(&mut state, hours(at(10, 2)));
        state.places[0].trade.looks.remove(&peasant());
        seed_planning_cells(&mut state);
        let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
        let mut observer = Rounds::default();
        run_trade_hour_with_looks(&rules, &mut state, at(10, 2), &mut ways, &mut observer).unwrap();
        max_rows = max_rows.max(observer.rows.len());
        four_rounds += usize::from(observer.rows.len() >= 4);
        with_job += usize::from(the_job(&state, 0).is_some());
        let Some(plan) = the_job(&state, 0) else {
            continue;
        };
        for rounds in observer.rows.windows(4) {
            if rounds[0].1 != 1 || rounds[0].0.iter().any(|&n| n != 0) {
                continue;
            }
            if !(0..3).all(|i| rounds[i].2 == rounds[i + 1].0 && rounds[i].3 == rounds[i + 1].1) {
                continue;
            }
            if rounds.iter().map(|row| (row.1, row.3)).collect::<Vec<_>>()
                != [(1, 2), (2, 1), (1, 2), (2, 1)]
            {
                continue;
            }
            if rounds[1].4.iter().sum::<u64>() <= rounds[0].4.iter().sum::<u64>() {
                continue;
            }
            if rounds[1].2.iter().sum::<u64>() >= rounds[0].2.iter().sum::<u64>() {
                continue;
            }
            let last = &rounds[3];
            if last.0 == last.2 && last.1 == last.3 {
                continue;
            }
            if plan.back_load.as_ref() == Some(&last.2) && u64::from(plan.market_days) == last.3 {
                found = true;
                break;
            }
        }
        if found {
            break;
        }
    }
    assert!(
        found,
        "a real look must exercise four non-agreeing rounds and keep the last: max={max_rows}, four={four_rounds}, jobs={with_job}"
    );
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
        u64::try_from(plan.planned_food_kcal.div_ceil(u128::from(kcal))).unwrap()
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
