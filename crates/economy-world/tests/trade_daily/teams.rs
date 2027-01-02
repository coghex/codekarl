//! The living teams of vehicles: what they count for, how a lost animal is replaced, and what a home in need does with them (CK-882).

use ck_economy::fixtures::CLERGY;
use ck_economy::fixtures::THIRD;
use ck_economy::fixtures::expeditions::{at, hours, wood};
use ck_economy::fixtures::herd_rules;
use ck_economy::fixtures::own;
use ck_economy::herd_condition::FULL;
use ck_economy::{DailyConsumptionLedger, EconomyState, Job, JobKind, Rules, TakenApart};
use ck_economy_consumption::fixtures::teams::{
    CATTLE, cart, cold, date, food, hungry, saved, with_carts,
};
use ck_economy_consumption::internal::testing::butcher_emergency;
use ck_economy_trade::{run_trade_hour, validate_trade_state, validate_trade_state_at};
use ck_sim::GameTime;
use std::collections::BTreeMap;

/// What an ox gives to eat.
fn ox_kcal(rules: &Rules) -> u128 {
    let ox = ck_economy::herd_condition::HerdTransfer::healthy(1, 0);
    let goods = ck_economy::internal::trade::herd_condition::carcasses(rules, CATTLE, &ox).unwrap();
    let kcal = |(good, units): (usize, u64)| u128::from(units) * u128::from(rules.goods[good].kcal);
    goods.into_iter().map(kcal).sum()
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
        conditions: ck_economy::herd_condition::Conditions::default(),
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
        let food =
            ck_economy_consumption::food_energy::drawable_kcal(&rules, &place.pops[THIRD]).unwrap();
        butcher_emergency(&rules, place, THIRD, food + 1, &mut ledger).unwrap();
        assert!(place.trade.vehicles.is_empty() && place.trade.jobs.is_empty());
    }
    ck_economy::internal::consumption::trade_data::number_held(&mut state.places, &mut state.trade)
        .unwrap();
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
