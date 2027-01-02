//! The living teams of vehicles: what they count for, how a lost animal is replaced, and what a home in need does with them (CK-882).

use super::*;
use crate::herd_condition::Condition;
use ck_economy_consumption::fixtures::teams::CATTLE;
use ck_economy_consumption::fixtures::teams::cart;
use ck_economy_consumption::fixtures::teams::date;
use ck_economy_consumption::fixtures::teams::saved;
use ck_economy_consumption::fixtures::teams::with_carts;

/// The cart's ox dies.
fn lose(state: &mut EconomyState, left: u64) {
    let cart = &mut state.places[0].trade.vehicles[0];
    cart.animals[CATTLE] = left;
    if left == 0 {
        cart.conditions.emptied(CATTLE);
    }
}

#[test]
fn ck882_a_lost_ox_is_sought_again_by_an_idle_owner_and_the_cart_waits_for_it() {
    let rules = herd_rules();
    let (mut state, farm) = with_carts(&rules, 1, 0);
    let now = hours(at(2, 0));
    let order = |state: &mut EconomyState| {
        trade::order_replacements(state, &rules, 0, THIRD, now, None).unwrap()
    };
    assert!(!order(&mut state), "a whole team needs nothing");
    lose(&mut state, 0);
    assert!(!state.places[0].trade.vehicles[0].complete(&rules));
    validate_trade_state(&rules, &state).unwrap();
    assert!(order(&mut state));
    assert!(!order(&mut state), "one order is enough");
    let job = &state.places[0].trade.jobs[0];
    assert!(matches!(job.kind, JobKind::Replace { vehicle: 1, .. }));
    assert_eq!(job.need_goods.iter().sum::<u64>(), 0, "no new wood");
    assert_eq!((job.need_animals[CATTLE], job.animals[CATTLE]), (1, 0));
    assert_eq!(state.trade.jobs, 1);
    let mut state = saved(&rules, &state);
    validate_trade_state(&rules, &state).unwrap();
    // The owner's herd gets an ox, as thin as it may be. It goes to the cart at the next noon and hour.
    let thin = Condition {
        points: 700_000,
        fed_on: herd_condition::day_number(date(now - 24)),
        ..Condition::default()
    };
    let herd = &mut state.places[0].buildings[farm];
    herd.herds[CATTLE] = 1;
    herd.recipe_state.conditions.set(CATTLE, thin);
    let prices = state.places[0].prices_milli.clone();
    trade::take_waiting(&rules, &mut state.places[0], &prices).unwrap();
    assert_eq!(head(&state.places[0], farm), 0);
    let harness = trade::in_harness(&state.places[0], CATTLE)[THIRD];
    assert_eq!(harness, 1, "an ox held for the cart counts as in harness");
    run_trade_hour(&rules, &mut state, date(now + 1)).unwrap();
    let place = &state.places[0];
    assert!(place.trade.jobs.is_empty());
    assert!(place.trade.vehicles[0].complete(&rules));
    assert_eq!(place.trade.vehicles[0].conditions.points(CATTLE), 700_000);
    assert_eq!(
        (place.trade.vehicles.len(), state.trade.vehicles),
        (1, 1),
        "the old cart"
    );
    validate_trade_state(&rules, &saved(&rules, &state)).unwrap();
}

#[test]
fn ck882_a_second_loss_while_the_order_waits_is_sought_after_the_first() {
    let mut rules = herd_rules();
    let kind = cart(&rules);
    rules.vehicles[kind].animals[0].count = 2;
    let (mut state, farm) = with_carts(&rules, 1, 0);
    let now = hours(at(2, 0));
    lose(&mut state, 1);
    trade::order_replacements(&mut state, &rules, 0, THIRD, now, None).unwrap();
    assert_eq!(state.places[0].trade.jobs[0].need_animals[CATTLE], 1);
    lose(&mut state, 0);
    validate_trade_state(&rules, &saved(&rules, &state)).unwrap();
    for lacking in [1, 0] {
        state.places[0].buildings[farm].herds[CATTLE] = 1;
        let prices = state.places[0].prices_milli.clone();
        trade::take_waiting(&rules, &mut state.places[0], &prices).unwrap();
        run_trade_hour(&rules, &mut state, date(now + 1)).unwrap();
        assert!(state.places[0].trade.jobs.is_empty());
        let missing = state.places[0].trade.vehicles[0].missing(&rules);
        assert_eq!(missing[CATTLE], lacking);
        let ordered = trade::order_replacements(&mut state, &rules, 0, THIRD, now + 1, None);
        assert_eq!(ordered.unwrap(), lacking > 0);
    }
}

#[test]
fn ck882_an_order_ends_when_its_cart_is_whole_or_gone() {
    let rules = herd_rules();
    let now = hours(at(2, 0));
    for gone in [false, true] {
        let (mut state, farm) = with_carts(&rules, 1, 5);
        lose(&mut state, 0);
        state.places[0].buildings[farm].herds[CATTLE] = 0;
        trade::order_replacements(&mut state, &rules, 0, THIRD, now, None).unwrap();
        if gone {
            state.places[0].trade.vehicles.clear();
        } else {
            lose(&mut state, 1);
        }
        run_trade_hour(&rules, &mut state, date(now + 1)).unwrap();
        assert!(state.places[0].trade.jobs.is_empty());
    }
}

#[test]
fn ck882_a_named_part_beside_a_category_of_the_same_good_keeps_its_own_line() {
    let mut rules = herd_rules();
    let (cart, oak) = (kind(&rules, "hand_cart") as usize, wood(&rules));
    let lines = &mut rules.vehicles[cart].inputs;
    assert_eq!((lines.len(), lines[0].amount), (1, 2));
    lines.push(VehicleInput {
        category: None,
        default: None,
        good: Some("hardwood".into()),
        amount: 1,
    });
    let mut place = place(&rules, 3);
    place.pops[PEASANT].stock[oak] = 3;
    let mut state = state_of(place);
    let now = hours(at(10, 5));
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", now)
        .unwrap();
    let line = |units| vec![(u32::try_from(oak).unwrap(), units)];
    let made_of = |parts: &BuildParts| assert_eq!(*parts, [line(2), line(1)]);
    let mut state = saved(&rules, &state);
    let job = &state.places[0].trade.jobs[0];
    assert_eq!((job.need_goods[oak], job.stock[oak]), (3, 3));
    let JobKind::Build { parts, .. } = &job.kind else {
        panic!("a build");
    };
    made_of(parts);
    validate_trade_state(&rules, &state).unwrap();
    // The sum of its lines says nothing of a line that has too much.
    let mut wrong = state.clone();
    let job = &mut wrong.places[0].trade.jobs[0];
    if let JobKind::Build { parts, .. } = &mut job.kind {
        parts[0] = line(3);
    }
    (job.need_goods[oak], job.stock[oak]) = (4, 4);
    assert!(validate_trade_state(&rules, &wrong).is_err());
    for hour in 5..10 {
        run_trade_hour(&rules, &mut state, at(10, hour)).unwrap();
    }
    let state = saved(&rules, &state);
    let built = &state.places[0].trade.vehicles[0];
    made_of(&built.parts);
    assert_eq!(built.gives_back(&rules)[oak], 2, "one of each line");
    validate_trade_state(&rules, &state).unwrap();
}

#[test]
fn ck882_a_given_up_order_holds_what_it_sought_or_what_that_gave_in_its_time() {
    let rules = herd_rules();
    let (oak, beef) = (wood(&rules), good(&rules, "beef"));
    let now = hours(at(2, 0));
    let over = now + rules.held_animal_hours;
    let (mut state, _) = with_carts(&rules, 1, 0);
    lose(&mut state, 0);
    trade::order_replacements(&mut state, &rules, 0, THIRD, now, None).unwrap();
    let job = &mut state.places[0].trade.jobs[0];
    job.given_up = Some(now);
    let change = |state: &EconomyState, by: &dyn Fn(&mut Job)| {
        let mut state = state.clone();
        by(&mut state.places[0].trade.jobs[0]);
        state
    };
    let stands = |state: &EconomyState, hour| validate_trade_state_at(&rules, state, hour).is_ok();
    let ox = |job: &mut Job| {
        job.animals[CATTLE] = 1;
        job.conditions.begin(CATTLE);
    };
    let meat = |job: &mut Job| job.stock[beef] = 1;
    let most =
        herd_condition::carcasses(&rules, CATTLE, &herd_condition::HerdTransfer::healthy(1, 0))
            .unwrap();
    let most = most.iter().find(|(good, _)| *good == beef).unwrap().1;
    for gone in [false, true] {
        if gone {
            state.places[0].trade.vehicles.clear();
        }
        // The living ox until its time is over, and then its meat, never both.
        assert!(stands(&change(&state, &ox), over));
        assert!(!stands(&change(&state, &ox), over + 1));
        assert!(!stands(&change(&state, &meat), over));
        assert!(stands(&change(&state, &meat), over + 1));
        for hour in [over, over + 1] {
            let both = |job: &mut Job| {
                ox(job);
                meat(job);
            };
            assert!(!stands(&change(&state, &both), hour));
            assert!(!stands(&change(&state, &|job| job.stock[oak] = 1), hour));
        }
        let all = |units| move |job: &mut Job| job.stock[beef] = units;
        assert!(stands(&change(&state, &all(most)), over + 1));
        assert!(!stands(&change(&state, &all(most + 1)), over + 1));
        // It never sought more than a whole team, for a cart that there was.
        let two = |job: &mut Job| {
            ox(job);
            (job.animals[CATTLE], job.need_animals[CATTLE]) = (2, 2);
        };
        assert!(!stands(&change(&state, &two), over));
        let cart = u32::try_from(cart(&rules)).unwrap();
        let hand_cart = kind(&rules, "hand_cart");
        for (vehicle, of) in [(0, cart), (2, cart), (1, hand_cart), (1, 99)] {
            let other = |job: &mut Job| job.kind = JobKind::Replace { vehicle, of };
            assert!(!stands(&change(&state, &other), over), "{vehicle} {of}");
        }
        assert!(stands(&saved(&rules, &change(&state, &ox)), over));
    }
}

#[test]
fn ck882_a_given_up_build_holds_no_more_than_its_parts_and_its_team() {
    let rules = herd_rules();
    let (oak, beef) = (wood(&rules), good(&rules, "beef"));
    let now = hours(at(2, 0));
    let over = now + rules.held_animal_hours;
    let (mut state, _) = with_carts(&rules, 0, 0);
    state.places[0].pops[THIRD].stock[oak] = 0;
    state.order_build(&rules, 0, THIRD, "ox_cart", now).unwrap();
    let held = |oxen, woods, meat| {
        let mut state = state.clone();
        let job = &mut state.places[0].trade.jobs[0];
        job.given_up = Some(now);
        job.animals[CATTLE] = oxen;
        if oxen > 0 {
            job.conditions.begin(CATTLE);
        }
        (job.stock[oak], job.stock[beef]) = (woods, meat);
        [over, over + 1].map(|hour| validate_trade_state_at(&rules, &state, hour).is_ok())
    };
    assert_eq!(held(0, 4, 0), [true, true]);
    assert_eq!(held(1, 4, 0), [true, false]);
    assert_eq!(held(0, 4, 1), [false, true]);
    assert_eq!(held(1, 4, 1), [false, false]);
    assert_eq!(held(2, 0, 0), [false, false]);
    assert_eq!(held(0, 5, 0), [false, false]);
}
