use super::*;
use ck_economy_consumption::fixtures::{settle_the_rest, spare};

#[test]
fn hired_hands_are_paid_in_goods_when_the_job_starts_and_eat_at_supper() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood"]);
    only_workers(&mut place, CLERGY, 5);
    let farm = farm_workers(&rules, &mut place, CLERGY, 5);
    place.pops[CLERGY].stock[good(&rules, "oats")] = 0;
    spare(&rules, &mut place, PEASANT, "oats", 5);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let paid_before = stock(&rules, &place, PEASANT, "oats");
    prepare_test_people(&mut place);
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(14, 8)))
        .unwrap();
    let before_out = state.places[0].pops[PEASANT]
        .consumption
        .food_out_history
        .expected_kcal();
    let before_in = state.places[0].pops[CLERGY]
        .consumption
        .food_history
        .expected_kcal();
    // Before noon nothing has started on its own accord at 08:00 but the hand is hired by the hourly phase at once; this case wants
    // the noon's step, so no hourly run comes first.
    run_noon_economy(&rules, &mut state, at(14, 12)).unwrap();
    let hands = state.places[0].trade.jobs[0].hands.clone().unwrap();
    assert_eq!(
        state.places[0].pops[PEASANT]
            .consumption
            .food_out_history
            .expected_kcal()
            - before_out,
        40_600
    );
    assert_eq!(
        state.places[0].pops[CLERGY]
            .consumption
            .food_history
            .expected_kcal()
            - before_in,
        40_600
    );
    assert_eq!(
        hands.pop as usize, CLERGY,
        "the only pop with a hand at home"
    );
    assert_eq!(
        hands.started,
        hours(at(14, 12)),
        "it starts at the noon step"
    );
    assert_eq!(
        hands.paid,
        [(u32::try_from(good(&rules, "oats")).unwrap(), 1)],
        "the fewest whole units worth the wage (201 of a 1,000 bushel), of the good the hired pop most lacks"
    );
    assert!(
        stock(&rules, &state.places[0], PEASANT, "oats") < paid_before,
        "the payer gave it"
    );
    assert!(stock(&rules, &state.places[0], CLERGY, "oats") > 0);
    for hour in 12..18 {
        run_trade_hour(&rules, &mut state, at(14, hour)).unwrap();
    }
    run_supper(&rules, &mut state, at(14, 18), &BTreeMap::new()).unwrap();
    assert_eq!(
        stock(&rules, &state.places[0], CLERGY, "oats"),
        0,
        "the hired pop ate its wage at supper"
    );
    assert_eq!(
        state.places[0]
            .trade
            .days_away
            .get(&(u32::try_from(farm).unwrap(), 1)),
        None,
        "a job started at noon counts away from the next day"
    );
}

#[test]
fn two_builds_held_at_once_charge_their_hands_to_different_positions_of_the_pop() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    // The peasants have two workers, one in each of two farms; the other pops have none at home.
    only_workers(&mut place, PEASANT, 2);
    let first = farm_workers(&rules, &mut place, PEASANT, 1);
    let second = farm_workers(&rules, &mut place, PEASANT, 1);
    activate_farm(&rules, &mut place, first);
    activate_farm(&rules, &mut place, second);
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    prepare_test_people(&mut place);
    let mut state = state_of(place);
    for _ in 0..2 {
        state
            .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(14, 8)))
            .unwrap();
    }
    run_trade_hour(&rules, &mut state, at(14, 8)).unwrap();
    let places = &state.places[0];
    let by_building: Vec<_> = places
        .trade
        .jobs
        .iter()
        .map(|job| job.hands.clone().unwrap().by_building)
        .collect();
    let (a, b) = (
        u32::try_from(first).unwrap(),
        u32::try_from(second).unwrap(),
    );
    assert_eq!(by_building, [vec![(a, 1)], vec![(b, 1)]]);
    run_daily_economy(&rules, &mut state, at(14, 12)).unwrap();
    let away = &state.places[0].trade.days_away;
    assert_eq!(away.get(&(a, 0)), Some(&1));
    assert_eq!(away.get(&(b, 0)), Some(&1));
    assert_eq!(away.len(), 2, "one absence against each farm");
}
