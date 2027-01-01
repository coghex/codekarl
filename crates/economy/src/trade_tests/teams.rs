//! The living teams of vehicles: what they count for, how a lost animal is replaced, and what a home in need does with them (CK-882).

use super::*;
use crate::herd_condition::{Condition, FULL};

const CATTLE: usize = 0;

fn cart(rules: &Rules) -> usize {
    kind(rules, "ox_cart") as usize
}

/// An ox cart of the third household, numbered `number`.
fn given(rules: &Rules, number: u64) -> Vehicle {
    Vehicle::given(rules, (number, cart(rules), THIRD), |_| true).unwrap()
}

fn saved(rules: &Rules, state: &EconomyState) -> EconomyState {
    let mut state = state.clone();
    fixtures::save_fixture_prices(&mut state);
    let mut loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(rules, &mut loaded).unwrap();
    assert_eq!(loaded, state);
    loaded
}

/// A world of one place whose third household has `carts` ox carts, and a farm with room for ten cattle and `cattle` there.
fn with_carts(rules: &Rules, carts: u64, cattle: u64) -> (EconomyState, usize) {
    let mut place = place(rules, 3);
    let farm = cattle_farm(rules, &mut place, cattle, &[(THIRD, 1)]);
    if cattle > 0 {
        place.buildings[farm].recipe_state.conditions.begin(CATTLE);
    }
    place.trade.vehicles = (1..=carts).map(|number| given(rules, number)).collect();
    let mut state = state_of(place);
    state.trade.vehicles = carts;
    (state, farm)
}

/// The cart's ox dies.
fn lose(state: &mut EconomyState, left: u64) {
    let cart = &mut state.places[0].trade.vehicles[0];
    cart.animals[CATTLE] = left;
    if left == 0 {
        cart.conditions.emptied(CATTLE);
    }
}

fn date(hour: u64) -> Date {
    GameTime::from_hours(hour).date().unwrap()
}

/// The food of `pop` at home, in kcal.
fn food(rules: &Rules, state: &EconomyState, pop: usize) -> u128 {
    food_energy::drawable_kcal(rules, &state.places[0].pops[pop]).unwrap()
}

/// What an ox gives to eat.
fn ox_kcal(rules: &Rules) -> u128 {
    let ox = herd_condition::HerdTransfer::healthy(1, 0);
    let goods = herd_condition::carcasses(rules, CATTLE, &ox).unwrap();
    let kcal = |(good, units): (usize, u64)| u128::from(units) * u128::from(rules.goods[good].kcal);
    goods.into_iter().map(kcal).sum()
}

fn hungry(rules: &Rules, state: &mut EconomyState, missing: u128) -> DailyConsumptionLedger {
    let mut ledger = DailyConsumptionLedger::place_totals(rules);
    let wanted = food(rules, state, THIRD) + missing;
    butcher_emergency(rules, &mut state.places[0], THIRD, wanted, &mut ledger).unwrap();
    trade::number_held(&mut state.places, &mut state.trade).unwrap();
    ledger
}

#[test]
fn ck882_a_lost_ox_is_sought_again_by_an_idle_owner_and_the_cart_waits_for_it() {
    let rules = herd_rules();
    let (mut state, farm) = with_carts(&rules, 1, 0);
    let now = hours(at(2, 0));
    let order = |state: &mut EconomyState| {
        state
            .order_replacements(&rules, 0, THIRD, now, None)
            .unwrap()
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
    state
        .order_replacements(&rules, 0, THIRD, now, None)
        .unwrap();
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
        let ordered = state.order_replacements(&rules, 0, THIRD, now + 1, None);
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
        state
            .order_replacements(&rules, 0, THIRD, now, None)
            .unwrap();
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
fn ck882_half_a_days_food_comes_from_loose_animals_first_and_then_from_one_cart() {
    let rules = herd_rules();
    let ox = ox_kcal(&rules);
    assert!(ox > 1);
    let (mut state, farm) = with_carts(&rules, 2, 10);
    // The farm is somebody else's, so that only the household's own animals feed it. It has no room for an ox.
    own(&mut state.places[0], farm, THIRD, 0);
    own(&mut state.places[0], farm, CLERGY, 1);
    let now = hours(at(2, 18));
    state.places[0].now = GameTime::from_hours(now);
    let mut animals = vec![0; rules.herd_species.len()];
    animals[CATTLE] = 2;
    state.places[0].trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(THIRD).unwrap(),
        kind: JobKind::Held {
            origin: animals.clone(),
        },
        made: now - 5,
        need_goods: vec![0; rules.goods.len()],
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals,
        fleece: BTreeMap::new(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: Some(now - 5),
    });
    state.places[0].trade.jobs[0].conditions.begin(CATTLE);
    state.trade.jobs = 1;
    let start = state.clone();
    // One of the two loose cattle is enough, and its meat is there at once.
    let ledger = hungry(&rules, &mut state, 1);
    let place = &state.places[0];
    assert_eq!(place.trade.offered(THIRD, CATTLE), 1);
    assert_eq!(place.trade.jobs[0].given_up, Some(now - 5), "its own hour");
    assert_eq!(place.trade.jobs[0].stock.iter().sum::<u64>(), 0);
    assert_eq!(place.trade.vehicles.len(), 2);
    assert!(ledger.butchered.iter().sum::<u64>() > 0);
    assert_eq!(ledger.taken_apart.iter().sum::<u64>(), 0);
    validate_trade_state_at(&rules, &saved(&rules, &state), now + 1).unwrap();
    // Both are gone, and then a cart, when they are not enough. The other cart stays.
    let mut state = start.clone();
    let before = state.places[0].pops[THIRD].stock[wood(&rules)];
    let ledger = hungry(&rules, &mut state, 2 * ox + 1);
    let place = &state.places[0];
    assert!(place.trade.jobs.is_empty(), "an empty offer ends");
    let left = place.trade.vehicles.iter().map(|cart| cart.number);
    assert_eq!(left.collect::<Vec<_>>(), [2]);
    assert_eq!(ledger.taken_apart[wood(&rules)], 3, "three of four wood");
    assert_eq!(place.pops[THIRD].stock[wood(&rules)], before + 3);
    assert_eq!(food(&rules, &state, THIRD) / ox, 3);
    validate_trade_state(&rules, &saved(&rules, &state)).unwrap();
    // Without any need nothing happens.
    let mut state = start;
    let same = state.places[0].clone();
    hungry(&rules, &mut state, 0);
    let place = &state.places[0];
    assert_eq!((&place.trade, &place.pops), (&same.trade, &same.pops));
}

#[test]
fn ck882_what_a_home_does_not_eat_of_a_team_is_held_on_offer_and_numbered() {
    let mut rules = herd_rules();
    let kind = cart(&rules);
    rules.vehicles[kind].animals[0].count = 2;
    let (mut state, farm) = with_carts(&rules, 1, 10);
    own(&mut state.places[0], farm, THIRD, 0);
    own(&mut state.places[0], farm, CLERGY, 1);
    state.places.push(state.places[0].clone());
    state.places[1].id = "other".into();
    state.places[1].trade.vehicles[0].number = 2;
    (state.trade.vehicles, state.trade.jobs) = (2, 7);
    let now = hours(at(2, 18));
    for place in &mut state.places {
        place.now = GameTime::from_hours(now);
        let mut ledger = DailyConsumptionLedger::place_totals(&rules);
        let food = food_energy::drawable_kcal(&rules, &place.pops[THIRD]).unwrap();
        butcher_emergency(&rules, place, THIRD, food + 1, &mut ledger).unwrap();
        assert!(place.trade.vehicles.is_empty() && place.trade.jobs.is_empty());
    }
    trade::number_held(&mut state.places, &mut state.trade).unwrap();
    assert_eq!(state.trade.jobs, 9);
    for (place, number) in state.places.iter().zip([8, 9]) {
        let [job] = &place.trade.jobs[..] else {
            panic!("one offer");
        };
        assert_eq!((job.number, job.given_up), (number, Some(now)));
        assert_eq!(job.animals[CATTLE], 1);
        assert_eq!(job.conditions.points(CATTLE), FULL);
    }
    validate_trade_state_at(&rules, &saved(&rules, &state), now + 1).unwrap();
    // It is slaughtered when its time is over, like any other.
    let last = now + rules.held_animal_hours;
    run_trade_hour(&rules, &mut state, date(last - 1)).unwrap();
    assert_eq!(state.places[0].trade.offered(THIRD, CATTLE), 1);
    run_trade_hour(&rules, &mut state, date(last)).unwrap();
    assert_eq!(state.places[0].trade.offered(THIRD, CATTLE), 0);
}

/// Lets the third household burn at noon, when it lacks `lacking` thousandths of fuel. Its prices put hardwood before all else.
fn cold(rules: &Rules, state: &mut EconomyState, lacking: u128) -> DailyConsumptionLedger {
    let place = &mut state.places[0];
    let need = fuel::fuel_daily_need_at(rules, &place.pops[THIRD], 0).unwrap();
    for (stock, good) in place.pops[THIRD].stock.iter_mut().zip(&rules.goods) {
        if good.category_supplied("fuel", 1) > 0 {
            *stock = 0;
        }
    }
    let home = &mut place.pops[THIRD].consumption;
    home.hearth_milli = u64::try_from(need - lacking).unwrap();
    (home.fuel_need_month, home.fuel_burned_month) = (0, 0);
    let mut ledger = DailyConsumptionLedger::place_totals(rules);
    let prices = place.prices_milli.clone();
    fuel::draw_and_burn_with_owners(rules, place, THIRD, &prices, &mut ledger, &[], &mut [], 0)
        .unwrap();
    trade::number_held(&mut state.places, &mut state.trade).unwrap();
    ledger
}

#[test]
fn ck882_a_cold_home_burns_the_wood_of_one_cart_and_its_ox_feeds_it_in_the_evening() {
    let rules = herd_rules();
    let (mut state, farm) = with_carts(&rules, 2, 10);
    own(&mut state.places[0], farm, THIRD, 0);
    own(&mut state.places[0], farm, CLERGY, 1);
    let place = &mut state.places[0];
    place.now = GameTime::from_hours(hours(at(2, 12)));
    let warm = state.clone();
    let mut state = warm.clone();
    assert_eq!(
        cold(&rules, &mut state, 0).taken_apart,
        vec![0; rules.goods.len()]
    );
    assert_eq!(
        state.places[0].trade.vehicles.len(),
        2,
        "nothing is lacking"
    );
    let mut state = warm;
    let ledger = cold(&rules, &mut state, 1);
    assert_eq!(ledger.taken_apart[wood(&rules)], 3);
    assert_eq!(ledger.opened[wood(&rules)], 1, "one load is enough");
    let home = &state.places[0].pops[THIRD];
    assert_eq!(home.stock[wood(&rules)], 2);
    let burned = home.consumption.fuel_burned_month;
    assert_eq!(burned, home.consumption.fuel_need_month);
    assert_eq!(state.places[0].trade.offered(THIRD, CATTLE), 1, "alive");
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
    // In the evening the loose ox goes before the other cart, once.
    let mut state = saved(&rules, &state);
    state.places[0].now = GameTime::from_hours(hours(at(2, 18)));
    hungry(&rules, &mut state, 1);
    let place = &state.places[0];
    assert_eq!(place.trade.offered(THIRD, CATTLE), 0);
    assert!(place.trade.jobs.is_empty() && place.trade.vehicles.len() == 1);
    hungry(&rules, &mut state, 0);
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
}

#[test]
fn ck882_an_ox_set_free_joins_its_owners_herd_when_that_has_room() {
    let rules = herd_rules();
    let (mut state, farm) = with_carts(&rules, 1, 4);
    let thin = Condition {
        points: 500_000,
        ..Condition::default()
    };
    state.places[0].trade.vehicles[0]
        .conditions
        .set(CATTLE, thin);
    cold(&rules, &mut state, 1);
    let place = &state.places[0];
    assert!(place.trade.jobs.is_empty() && place.trade.vehicles.is_empty());
    assert_eq!(head(place, farm), 5);
    let conditions = &place.buildings[farm].recipe_state.conditions;
    assert_eq!(conditions.points(CATTLE), (4 * FULL + 500_000) / 5);
}

#[test]
fn ck882_an_away_cart_is_neither_taken_apart_nor_ordered_for_and_still_counts() {
    let rules = herd_rules();
    let (mut state, farm) = with_carts(&rules, 1, 0);
    own(&mut state.places[0], farm, THIRD, 0);
    // No trip at the place has it, as while a market holds the trip.
    state.places[0].trade.vehicles[0].free = false;
    assert_eq!(state.places[0].trade.at_home(), [false]);
    let same = state.places[0].trade.clone();
    cold(&rules, &mut state, 1);
    hungry(&rules, &mut state, 1);
    assert_eq!(state.places[0].trade, same);
    assert_eq!(trade::in_harness(&state.places[0], CATTLE)[THIRD], 1);
}

#[test]
fn ck882_one_kcal_below_the_half_of_an_odd_burn_costs_an_ox_only_where_no_grain_is_marked() {
    for marked in [false, true] {
        let mut rules = herd_rules();
        if marked {
            let oats = good(&rules, "oats");
            rules.goods[oats].unmilled_kcal = std::mem::take(&mut rules.goods[oats].kcal);
        }
        let (mut state, farm) = with_carts(&rules, 1, 0);
        own(&mut state.places[0], farm, THIRD, 0);
        state.places[0].now = GameTime::from_hours(hours(at(2, 18)));
        let burn = 2 * u64::try_from(food(&rules, &state, THIRD)).unwrap() + 1;
        let need = u128::from(food_energy::last_resort::emergency_half(&rules, burn));
        assert_eq!(need, u128::from(burn / 2) + u128::from(!marked));
        let mut ledger = DailyConsumptionLedger::place_totals(&rules);
        butcher_emergency(&rules, &mut state.places[0], THIRD, need, &mut ledger).unwrap();
        let carts = state.places[0].trade.vehicles.len();
        assert_eq!(carts, usize::from(marked));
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
    state
        .order_replacements(&rules, 0, THIRD, now, None)
        .unwrap();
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

#[test]
fn ck882_a_place_knows_for_a_month_what_was_taken_apart_and_why() {
    let rules = herd_rules();
    let (mut state, farm) = with_carts(&rules, 3, 10);
    own(&mut state.places[0], farm, THIRD, 0);
    own(&mut state.places[0], farm, CLERGY, 1);
    let noon = hours(at(2, 12));
    state.places[0].now = GameTime::from_hours(noon);
    cold(&rules, &mut state, 1);
    state.places[0].now = GameTime::from_hours(noon + 6);
    hungry(&rules, &mut state, ox_kcal(&rules) + 1);
    let mut state = saved(&rules, &state);
    validate_trade_state_at(&rules, &state, noon + 7).unwrap();
    let oak = u32::try_from(wood(&rules)).unwrap();
    let known = |state: &EconomyState| {
        let taken = state.places[0].trade.taken_apart.iter();
        taken
            .map(|item| {
                (
                    item.number,
                    item.hour - noon,
                    item.for_food,
                    item.parts.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let wood = vec![(oak, 3)];
    let both = [(1, 0, false, wood.clone()), (2, 6, true, wood.clone())];
    assert_eq!(known(&state), both);
    for by in [
        |item: &mut TakenApart| item.number = 3,
        |item: &mut TakenApart| item.number = 4,
        |item: &mut TakenApart| item.hour += 24,
        |item: &mut TakenApart| item.pop = 99,
        |item: &mut TakenApart| item.parts[0].0 = u32::MAX,
    ] {
        let mut wrong = state.clone();
        by(&mut wrong.places[0].trade.taken_apart[1]);
        assert!(validate_trade_state_at(&rules, &wrong, noon + 7).is_err());
    }
    state.places[0].now = GameTime::from_hours(noon + 30 * 24);
    cold(&rules, &mut state, 1);
    let last = [(2, 6, true, wood.clone()), (3, 720, false, wood)];
    assert_eq!(known(&state), last);
}
