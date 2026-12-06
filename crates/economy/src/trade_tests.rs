//! CK-431 (trade part B): vehicles and jobs.
//!
//! The cases are the spec's coverage for B (section 12): a build from a given order, the timed build and its ownership; hired hands
//! paid in goods at the start and fed that noon; an animal got by a swap and the order of wants; a given-up job's animal; hands held;
//! two jobs competing for a hand a build frees at noon, and saves. Each runs on the swap tests' fixture place and its rules (cattle the
//! only herd, a standard level of 7 of 10). Nothing sleeps and nothing reads a counter added for it.

use std::path::Path;

use ck_sim::{Canonical, GameTime, Reader};

use super::swap_tests::{
    CLERGY, PEASANT, THIRD, add_building, capacity, cattle_farm, good, head, herd_rules, place,
    set_price, settle_the_rest, spare, stock, want,
};
use super::*;

/// Four-method fixture for the existing demographic transition witnesses. Animal-method integration has separate shipped-rule tests.
fn demography_fixture_rules() -> Rules {
    let mut rules = herd_rules();
    let shipped = fixtures::shipped();
    let source = shipped
        .buildings
        .iter()
        .find(|building| building.id == "demesne")
        .unwrap();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    farm.methods.truncate(4);
    let demesne = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "demesne")
        .unwrap();
    let jobs = [
        ("milking", "milkers", 2),
        ("cattle_herding", "herder", 1),
        ("butchering", "butcher", 1),
    ]
    .into_iter()
    .map(|(method, job, places)| {
        let mut value = source
            .methods
            .iter()
            .find(|item| item.id == method)
            .unwrap()
            .jobs
            .iter()
            .find(|item| item.id == job)
            .unwrap()
            .clone();
        value.places = places;
        value
    })
    .collect::<Vec<_>>();
    demesne.methods.truncate(1);
    demesne.methods[0].jobs.extend(jobs);
    rules
}

/// A date in March 768 at an hour.
fn at(day: u8, hour: u8) -> Date {
    Date {
        year: 768,
        month: 3,
        day,
        hour,
    }
}

fn hours(date: Date) -> u64 {
    GameTime::from_date(date).unwrap().hours()
}

fn state_of(place: PlaceState) -> EconomyState {
    EconomyState {
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        places: vec![place],
        trade: TradeCounters::default(),
    }
}

fn wood(rules: &Rules) -> usize {
    good(rules, "hardwood")
}

/// Every pop but `only` has no workers at home, so no job can hire any of theirs.
fn only_workers(place: &mut PlaceState, only: usize, workers: u64) {
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.workers = if index == only { workers } else { 0 };
    }
}

/// A farm of no levels in which `pop` works with `workers`, whose committed offer is 6,000 (6 value units for each head
/// for a month), so one head for one day is worth 201.
fn farm_workers(rules: &Rules, place: &mut PlaceState, pop: usize, workers: u64) -> usize {
    let farm = add_building(rules, place, "farm", 0);
    let employment = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: if workers == 0 {
            BTreeMap::new()
        } else {
            BTreeMap::from([("peasant_labour".into(), workers)])
        },
        workers,
    };
    place.buildings[farm].employment[pop] = employment.clone();
    place.pops[pop].employment[farm] = employment;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 6000);
    farm
}

fn kind(rules: &Rules, id: &str) -> u32 {
    u32::try_from(rules.vehicles.iter().position(|v| v.id == id).unwrap()).unwrap()
}

#[test]
fn the_shipped_vehicles_are_one_entry_for_each_kind_with_every_field_of_the_table() {
    let rules = herd_rules();
    let ids: Vec<&str> = rules.vehicles.iter().map(|v| v.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "hand_cart",
            "ox_cart",
            "covered_wagon",
            "simple_barge",
            "currach"
        ]
    );
    let row = |id: &str| rules.vehicles.iter().find(|v| v.id == id).unwrap();
    let cart = row("hand_cart");
    assert_eq!(
        (
            cart.build_hours,
            cart.hands,
            cart.carries_g,
            cart.carries_ml
        ),
        (4, 1, 150_000, 500_000)
    );
    assert_eq!(
        (cart.carried_g, cart.carried_ml),
        (Some(50_000), Some(600_000))
    );
    assert_eq!(
        (cart.crew_full, cart.crew_fewest, cart.land_pace_pm),
        (1, 1, Some(1000))
    );
    let ox = row("ox_cart");
    assert_eq!(
        (ox.build_hours, ox.hands, ox.land_pace_pm),
        (8, 2, Some(800))
    );
    assert_eq!(ox.animals[0].species, "cattle");
    assert_eq!(
        (ox.carried_g, ox.carried_ml, ox.carries_g),
        (Some(400_000), Some(3_000_000), 500_000)
    );
    let wagon = row("covered_wagon");
    assert_eq!(wagon.land_pace_pm, Some(1300));
    assert_eq!(wagon.animals[0].species, "horses");
    let barge = row("simple_barge");
    assert_eq!(
        (barge.carried_g, barge.land_pace_pm, barge.water.as_deref()),
        (None, None, Some("barge"))
    );
    assert_eq!((barge.hands, barge.crew_full, barge.crew_fewest), (3, 3, 2));
    let currach = row("currach");
    assert_eq!((currach.build_hours, currach.crew_full), (48, 4));
    assert_eq!(
        (currach.carried_g, currach.carried_ml),
        (Some(150_000), Some(2_000_000))
    );
    assert_eq!(currach.water.as_deref(), Some("currach"));
    assert!(
        currach
            .cultures
            .iter()
            .all(|c| rules.peoples.culture(c).is_some())
    );
    // A kind with no way to move or be carried, or whose input names nothing, is refused.
    let mut bad = rules.clone();
    bad.vehicles[0].land_pace_pm = None;
    bad.vehicles[0].carried_g = None;
    bad.vehicles[0].carried_ml = None;
    assert!(bad.validate("fixture").is_err());
    let mut bad = rules.clone();
    bad.vehicles[0].inputs[0].category = Some("nothing_supplies_this".to_owned());
    assert!(bad.validate("fixture").is_err());
    let mut bad = rules.clone();
    bad.vehicles[1].animals[0].species = "dragons".to_owned();
    assert!(bad.validate("fixture").is_err());
}

#[test]
fn a_hand_cart_is_built_from_the_pops_own_wood_and_people_in_four_hours_and_it_owns_it() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    let now = hours(at(10, 5));
    let job = state
        .order_build(&rules, 0, PEASANT, "hand_cart", now)
        .unwrap();
    assert_eq!(job, 1);
    assert_eq!(
        state.places[0].pops[PEASANT].stock[wood(&rules)],
        0,
        "what the trader held is set aside at once"
    );
    assert_eq!(state.places[0].trade.jobs[0].stock[wood(&rules)], 2);
    assert!(state.places[0].trade.jobs[0].hands.is_none());
    // The job is ready and its trader's own people are at home: it starts that hour, unpaid.
    run_trade_hour(&rules, &mut state, at(10, 5)).unwrap();
    let hands = state.places[0].trade.jobs[0].hands.clone().unwrap();
    assert_eq!(
        (hands.pop as usize, hands.count, hands.started, hands.done),
        (PEASANT, 1, now, now + 4)
    );
    assert!(hands.paid.is_empty(), "a pop's own people are not paid");
    assert_eq!(state.places[0].trade.held(PEASANT), 1);
    // Three hours on it is not done; at the fourth hour it is, before anything else that hour.
    run_trade_hour(&rules, &mut state, at(10, 8)).unwrap();
    assert!(state.places[0].trade.vehicles.is_empty());
    run_trade_hour(&rules, &mut state, at(10, 9)).unwrap();
    assert_eq!(
        state.places[0].trade.vehicles,
        [Vehicle {
            number: 1,
            kind: kind(&rules, "hand_cart"),
            pop: u32::try_from(PEASANT).unwrap(),
            free: true,
            materials: Some(VehicleMaterials {
                goods: {
                    let mut goods = vec![0; rules.goods.len()];
                    goods[wood(&rules)] = 2;
                    goods
                },
                animals: vec![0; rules.herd_species.len()]
            }),
        }]
    );
    assert!(state.places[0].trade.jobs.is_empty(), "the job ends");
    let mut encoded = Vec::new();
    state.encode(&mut encoded).unwrap();
    let restored = EconomyState::decode(&mut Reader::new(&encoded)).unwrap();
    assert_eq!(
        restored.places[0].trade.vehicles,
        state.places[0].trade.vehicles
    );
    validate_trade_state(&rules, &restored).unwrap();
    assert_eq!(
        state.places[0].trade.held(PEASANT),
        0,
        "the hands are released"
    );
    assert_eq!(
        state.trade,
        TradeCounters {
            vehicles: 1,
            jobs: 1,
            expeditions: 0
        }
    );
    assert_eq!(
        state.places[0].pops[PEASANT].stock[wood(&rules)],
        0,
        "the inputs are gone"
    );
}

#[test]
fn a_build_names_its_culture_and_its_category_fills_from_the_cheapest_good() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    let mut state = state_of(place.clone());
    // The currach is for Irish pops: the fixture's pop is of culture `gaelic`, which is none of the named cultures.
    assert!(state.order_build(&rules, 0, PEASANT, "currach", 0).is_err());
    assert!(
        state.places[0].trade.jobs.is_empty(),
        "refused, nothing changed"
    );
    place.pops[PEASANT].culture = "ulaid".to_owned();
    let mut state = state_of(place.clone());
    state.order_build(&rules, 0, PEASANT, "currach", 0).unwrap();
    let job = &state.places[0].trade.jobs[0];
    assert_eq!(job.need_goods[wood(&rules)], 4);
    assert_eq!(job.need_goods[good(&rules, "hides")], 4);
    // Eight fabric from the cheapest good at the place: one hide (200) costs less than eight pounds of hemp (240) or of linen.
    place.pops[PEASANT].culture = "gaelic".to_owned();
    let mut state = state_of(place.clone());
    state
        .order_build(&rules, 0, PEASANT, "covered_wagon", 0)
        .unwrap();
    let job = &state.places[0].trade.jobs[0];
    assert_eq!(job.need_goods[good(&rules, "hides")], 1);
    assert_eq!(job.need_goods[good(&rules, "hemp")], 0);
    assert_eq!(job.need_goods[wood(&rules)], 6);
    assert_eq!(
        job.need_animals.iter().sum::<u64>(),
        1,
        "and a horse, whatever the species' place in the rules"
    );
    // Where a hide costs more, hemp fills it: eight pounds.
    place.prices_milli[good(&rules, "hides")] = 1_000_000;
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "covered_wagon", 0)
        .unwrap();
    let job = &state.places[0].trade.jobs[0];
    assert_eq!(job.need_goods[good(&rules, "hemp")], 8);
    assert_eq!(job.need_goods[good(&rules, "hides")], 0);
}

#[test]
fn hired_hands_are_paid_in_goods_when_the_job_starts_and_eat_that_noon() {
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
    run_daily_economy(&rules, &mut state, at(14, 12)).unwrap();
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
    assert_eq!(
        stock(&rules, &state.places[0], CLERGY, "oats"),
        0,
        "and the hired pop ate it that noon: the start came before the day's eating"
    );
    assert_eq!(
        state.places[0]
            .trade
            .days_away
            .get(&(u32::try_from(farm).unwrap(), 1)),
        Some(&1),
        "the noon spent counts as a day away from the hand's other work"
    );
}

#[test]
fn ck517_hired_wage_history_overflow_leaves_build_start_uncommitted() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood"]);
    only_workers(&mut place, CLERGY, 5);
    farm_workers(&rules, &mut place, CLERGY, 5);
    place.pops[CLERGY].stock[good(&rules, "oats")] = 0;
    spare(&rules, &mut place, PEASANT, "oats", 5);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(14, 8)))
        .unwrap();
    assert!(
        state.places[0].pops[PEASANT]
            .consumption
            .food_out_history
            .receive(u64::MAX)
    );
    let before = state.places[0].clone();
    let mut counters = state.trade.clone();
    assert!(
        trade::start_ready(
            &rules,
            &mut state.places[0],
            &mut counters,
            hours(at(14, 8)),
            false
        )
        .is_err()
    );
    assert_eq!(state.places[0], before);
    assert_eq!(counters, state.trade);
}

#[test]
fn a_job_that_cannot_pay_does_not_start() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood"]);
    only_workers(&mut place, CLERGY, 5);
    farm_workers(&rules, &mut place, CLERGY, 5);
    place.pops[CLERGY].stock[good(&rules, "oats")] = 0;
    // The trader holds the wood and no goods at all to pay with.
    place.pops[PEASANT].stock.fill(0);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(1, 0)))
        .unwrap();
    let histories = state.places[0]
        .pops
        .iter()
        .map(|pop| {
            (
                pop.consumption.food_history.clone(),
                pop.consumption.food_out_history.clone(),
            )
        })
        .collect::<Vec<_>>();
    run_trade_hour(&rules, &mut state, at(1, 0)).unwrap();
    assert_eq!(
        histories,
        state.places[0]
            .pops
            .iter()
            .map(|pop| (
                pop.consumption.food_history.clone(),
                pop.consumption.food_out_history.clone()
            ))
            .collect::<Vec<_>>()
    );
    assert!(state.places[0].trade.jobs[0].hands.is_none());
    assert_eq!(state.places[0].trade.held(CLERGY), 0, "nobody is held");
}

#[test]
fn a_funded_herd_receives_cattle_before_the_older_job() {
    let rules = herd_rules();
    let mut rules = rules;
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "cattle", 24);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats"]);
    spare(&rules, &mut place, THIRD, "oats", 1000);
    want(&rules, &mut place, CLERGY, "oats", 100);
    // Herd animals do not fund orders: the seller needs other surplus to fund its payment want.
    spare(&rules, &mut place, CLERGY, "honey", 1000);
    capacity(&mut rules, &mut place, THIRD, 100_000_000);
    let seller = cattle_farm(&rules, &mut place, 8, &[(CLERGY, 1)]);
    // The buyer's two herds are below standard: shortfalls 3 and 2.
    let first = cattle_farm(&rules, &mut place, 4, &[(THIRD, 1)]);
    let second = cattle_farm(&rules, &mut place, 5, &[(THIRD, 1)]);
    place.pops[THIRD].stock[wood(&rules)] = 4;
    let mut state = state_of(place);
    state.order_build(&rules, 0, THIRD, "ox_cart", 0).unwrap();
    let cattle = good(&rules, "cattle");
    let job = &state.places[0].trade.jobs[0];
    assert_eq!(job.stock[wood(&rules)], 4, "the wood was set aside at once");
    assert_eq!(job.animal_lack(0), 1);
    // Its lack and the herds' shortfalls are separate wants of the trader's: 1 + 3 + 2, all in the place's buy orders.
    let orders = daily_market_orders(&rules, &state.places[0]).unwrap();
    assert_eq!(
        (orders.buy_units[cattle], orders.sell_units[cattle]),
        (6, 1)
    );
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    let place = &state.places[0];
    assert_eq!(head(place, seller), 7, "one head left the seller's offer");
    assert_eq!(
        place.trade.jobs[0].animals[0], 0,
        "the job remains unfed until the herds' tier"
    );
    assert_eq!(
        (head(place, first), head(place, second)),
        (5, 5),
        "the first funded herd received the head"
    );
    assert!(!place.trade.jobs[0].ready());
    assert_eq!(place.pops[THIRD].stock[cattle], 0, "never in a store");
}

#[test]
fn job_combines_fleece_from_distinct_arrivals_through_save() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    let mut need = vec![0; rules.herd_species.len()];
    need[0] = 10;
    place.trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(THIRD).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals: need,
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        hands: None,
        given_up: None,
    });
    assert_eq!(
        trade::place_head(&rules, &mut place, THIRD, 0, 5, 60_000).unwrap(),
        (0, 0)
    );
    assert_eq!(
        trade::place_head(&rules, &mut place, THIRD, 0, 5, 0).unwrap(),
        (0, 0)
    );
    let state = state_of(place);
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.places[0].trade.jobs[0].animals[0], 10);
    assert_eq!(loaded.places[0].trade.jobs[0].fleece["cattle"], 60_000);
}

#[test]
fn a_given_up_jobs_animal_goes_back_to_a_herd_below_its_standard_and_its_goods_to_its_trader() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    let farm = cattle_farm(&rules, &mut place, 4, &[(THIRD, 1)]);
    place.pops[THIRD].stock[wood(&rules)] = 3;
    let mut state = state_of(place);
    let made = hours(at(2, 0));
    state
        .order_build(&rules, 0, THIRD, "ox_cart", made)
        .unwrap();
    // The job holds three of its four wood and, as if by a swap, one head.
    state.places[0].trade.jobs[0].animals[0] = 1;
    assert_eq!(state.places[0].pops[THIRD].stock[wood(&rules)], 0);
    let total_wood = |state: &EconomyState| {
        state.places[0].pops[THIRD].stock[wood(&rules)]
            + state.places[0]
                .trade
                .jobs
                .iter()
                .map(|j| j.stock[wood(&rules)])
                .sum::<u64>()
    };
    // Just short of the set time nothing is given up; at it the job is.
    let giveup = made + rules.job_giveup_hours;
    let date = |hour: u64| GameTime::from_hours(hour).date().unwrap();
    run_trade_hour(&rules, &mut state, date(giveup - 1)).unwrap();
    assert!(state.places[0].trade.jobs[0].given_up.is_none());
    run_trade_hour(&rules, &mut state, date(giveup)).unwrap();
    let place = &state.places[0];
    assert_eq!(
        head(place, farm),
        5,
        "the head went back to the herd below its standard"
    );
    assert!(
        place.trade.jobs.is_empty(),
        "and with its goods returned the job ended"
    );
    assert_eq!(
        place.pops[THIRD].stock[wood(&rules)],
        3,
        "the wood went back, none destroyed"
    );
    assert_eq!(total_wood(&state), 3);
}

#[test]
fn a_given_up_jobs_animal_with_no_herd_to_take_it_is_offered_and_then_slaughtered_to_its_trader() {
    let rules = herd_rules();
    let place = place(&rules, 3);
    // The trader owns no herd for the head to go back to.
    let mut state = state_of(place);
    let made = hours(at(2, 0));
    state
        .order_build(&rules, 0, THIRD, "ox_cart", made)
        .unwrap();
    state.places[0].trade.jobs[0].animals[0] = 1;
    let date = |hour: u64| GameTime::from_hours(hour).date().unwrap();
    let given_up = made + rules.job_giveup_hours;
    run_trade_hour(&rules, &mut state, date(given_up)).unwrap();
    let place = &state.places[0];
    assert_eq!(place.trade.jobs.len(), 1, "the animal stays with the job");
    assert_eq!(place.trade.offered(THIRD, 0), 1, "on offer at the place");
    let cattle = good(&rules, "cattle");
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!(orders.sell_units[cattle], 1);
    // Nobody takes it: just short of the set time it is still there; at it, it is slaughtered, its meat and hide to the trader.
    let slaughter = given_up + rules.held_animal_hours;
    run_trade_hour(&rules, &mut state, date(slaughter - 1)).unwrap();
    assert_eq!(state.places[0].trade.offered(THIRD, 0), 1);
    run_trade_hour(&rules, &mut state, date(slaughter)).unwrap();
    let place = &state.places[0];
    assert!(place.trade.jobs.is_empty());
    assert_eq!(place.trade.offered(THIRD, 0), 0);
    assert_eq!(place.pops[THIRD].stock[good(&rules, "beef")], 220);
    assert_eq!(place.pops[THIRD].stock[good(&rules, "hides")], 1);
}

#[test]
fn an_animal_on_offer_is_sold_in_the_exchange_like_a_herds() {
    let mut rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "cattle", 24);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats"]);
    spare(&rules, &mut place, PEASANT, "oats", 1000);
    capacity(&mut rules, &mut place, PEASANT, 100_000_000);
    // THIRD's job was given up holding a head the trader owns no herd for; CLERGY wants a head for its herd and has oats to spare.
    let buyer = cattle_farm(&rules, &mut place, 4, &[(PEASANT, 1)]);
    place.pops[THIRD].stock[good(&rules, "oats")] = 0;
    want(&rules, &mut place, THIRD, "oats", 100);
    // The held animal is an offer, not a source of budget for its seller.
    spare(&rules, &mut place, THIRD, "wool", 1000);
    let mut state = state_of(place);
    state.order_build(&rules, 0, THIRD, "ox_cart", 0).unwrap();
    state.places[0].trade.jobs[0].animals[0] = 1;
    let jobs = &mut state.places[0].trade.jobs;
    jobs[0].given_up = Some(0);
    jobs[0].need_goods.fill(0);
    jobs[0].need_animals.fill(0);
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    let place = &state.places[0];
    assert_eq!(
        head(place, buyer),
        5,
        "the offered head joined the buyer's herd"
    );
    assert_eq!(place.trade.offered(THIRD, 0), 0, "and left the job");
    assert!(
        stock(&rules, place, THIRD, "oats") > 0,
        "paid for into the seller's store"
    );
}

#[test]
fn a_build_hand_carries_and_restores_its_disease_membership() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    let male = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut track = disease::DiseaseTrack {
        introduction_ppm: 900_000,
        cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
    };
    track.cells[male] = disease::DiseaseCell::new(0, 1, 0);
    place.pops[PEASANT]
        .disease_state
        .diseases
        .insert("smallpox".into(), track);
    place.pops[PEASANT].disease_state.plague[male] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut cells =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0]]).unwrap());
    cells[male] = population::Memberships::new(1, vec![vec![0, 1]]).unwrap();
    place.pops[PEASANT].condition_states =
        Some(conditions::ConditionStates::new(vec!["cancer".into()], cells).unwrap());
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(5, 6)))
        .unwrap();
    run_trade_hour(&rules, &mut state, at(5, 6)).unwrap();
    let hands = state.places[0].trade.jobs[0].hands.as_ref().unwrap();
    assert_eq!(hands.rows.len(), 1);
    assert_eq!(hands.rows[0].disease["smallpox"], [0, 1, 0]);
    assert_eq!(hands.rows[0].conditions["cancer"], [0, 1]);
    let place = &state.places[0];
    let home = place
        .trade
        .anonymous_at_home(
            PEASANT,
            &place.pops[PEASANT].cells,
            &population::Population::default(),
        )
        .unwrap();
    assert_eq!(home.men.adults + 1, place.pops[PEASANT].cells.men.adults);
    assert_eq!(
        state.places[0].pops[PEASANT].disease_state.diseases["smallpox"].cells[male].infected,
        0
    );
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    run_trade_hour(&rules, &mut loaded, at(5, 10)).unwrap();
    let place = &loaded.places[0];
    let home = place
        .trade
        .anonymous_at_home(
            PEASANT,
            &place.pops[PEASANT].cells,
            &population::Population::default(),
        )
        .unwrap();
    assert_eq!(home, place.pops[PEASANT].cells);
    assert_eq!(
        loaded.places[0].pops[PEASANT].disease_state.diseases["smallpox"].cells[male].infected,
        1
    );
    assert_eq!(
        loaded.places[0].pops[PEASANT]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(male)
            .unwrap()
            .states()
            .next()
            .unwrap(),
        [0, 1]
    );
}

fn assert_build_noon_feeds_both(
    rules: &Rules,
    state: &EconomyState,
    during_build: &[food_energy::FeedingCell],
) {
    // At noon both the resident and the held build hand eat from the same household.
    let mut noon = state.places[0].clone();
    let oats = good(rules, "oats");
    noon.pops[PEASANT].stock[oats] = 1;
    let owners = (0..noon.buildings.len())
        .map(|index| resolve_owner_shares(&mut noon, index).unwrap())
        .collect::<Vec<_>>();
    let burn = during_build.iter().fold(
        num_rational::BigRational::from_integer(0.into()),
        |sum, cell| sum + &cell.food_burn,
    );
    let held = food_energy::held_kcal(rules, &noon, PEASANT, &owners).unwrap();
    let expected = &burn * num_bigint::BigInt::from(365) - held;
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..DailyConsumptionLedger::default()
    };
    let mut allowances = vec![vec![0; rules.goods.len()]; noon.pops.len()];
    let meal = food_energy::feed_noon(
        rules,
        &mut noon,
        PEASANT,
        &owners,
        &mut allowances,
        &expected,
        530_000,
        1,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(meal.burn, burn);
    assert!(
        meal.realised >= &burn - num_rational::BigRational::from_integer(1.into()),
        "burn {burn}, requested {}, eaten {}",
        meal.requested,
        meal.realised
    );
    assert!(noon.pops[PEASANT].consumption.food_part_pm >= 999);
}

#[test]
fn a_worker_away_keeps_the_job_when_home_workers_quit_for_low_pay() {
    let mut rules = herd_rules();
    rules
        .pop_types
        .iter_mut()
        .find(|pop| pop.id == "peasant")
        .unwrap()
        .min_wage_pm = 1000;
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 2);
    place.pops[PEASANT].dependents = 0;
    place.pops[PEASANT].cells = population::Population::default();
    place.pops[PEASANT].cells.men.adults = 2;
    let farm = farm_workers(&rules, &mut place, PEASANT, 2);
    place.buildings[farm].levels = 1;
    place.buildings[farm].method_levels[0] = 1;
    place.buildings[farm].employment[PEASANT]
        .sex_jobs
        .insert("peasant_labour".into(), SexCounts { men: 2, women: 0 });
    place.pops[PEASANT].employment[farm] = place.buildings[farm].employment[PEASANT].clone();
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    place.pops[PEASANT].consumption.necessities_pm = 1000;
    let male = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut track = disease::DiseaseTrack {
        introduction_ppm: 0,
        cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
    };
    track.cells[male] = disease::DiseaseCell::new(2, 0, 0);
    place.pops[PEASANT]
        .disease_state
        .diseases
        .insert("smallpox".into(), track);
    place.pops[PEASANT].disease_state.plague[male] = disease::PlagueCell::new(2, 0, 0, 0);
    let (before_build, _) = food_energy::household_burn(&rules, &place, PEASANT).unwrap();
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(5, 6)))
        .unwrap();
    run_trade_hour(&rules, &mut state, at(5, 6)).unwrap();
    let (during_build, _) = food_energy::household_burn(&rules, &state.places[0], PEASANT).unwrap();
    assert_eq!(during_build, before_build);
    assert_build_noon_feeds_both(&rules, &state, &during_build);
    state.places[0].buildings[farm].method_levels[0] = 0;
    let (paused, _) = food_energy::household_burn(&rules, &state.places[0], PEASANT).unwrap();
    let male = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    assert!(paused[male].food_burn < during_build[male].food_burn);
    state.places[0].buildings[farm].method_levels[0] = 1;
    assert_eq!(
        food_energy::household_burn(&rules, &state.places[0], PEASANT)
            .unwrap()
            .0,
        during_build
    );
    assert_eq!(
        state.places[0].trade.jobs[0].hands.as_ref().unwrap().rows[0].building,
        Some(u32::try_from(farm).unwrap())
    );
    assert_eq!(
        select_provisional_release(&rules, &state.places[0], PEASANT, population::Sex::Man)
            .unwrap(),
        Some((farm, "peasant_labour".into(), population::Sex::Man))
    );
    state.places[0].buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 0);
    fill_monthly_hiring(&rules, &mut state.places[0]).unwrap();
    let employment = &state.places[0].buildings[farm].employment[PEASANT];
    assert_eq!(employment.workers, 1);
    assert_eq!(
        employment.sex_jobs["peasant_labour"],
        SexCounts { men: 1, women: 0 }
    );
    assert_eq!(state.places[0].pops[PEASANT].employment[farm], *employment);
    assert!(
        select_provisional_release(&rules, &state.places[0], PEASANT, population::Sex::Man)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_hand_is_held_for_a_build_and_another_job_waits_for_it() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    let mut state = state_of(place);
    let now = hours(at(5, 6));
    for _ in 0..2 {
        state
            .order_build(&rules, 0, PEASANT, "hand_cart", now)
            .unwrap();
    }
    run_trade_hour(&rules, &mut state, at(5, 6)).unwrap();
    let jobs = &state.places[0].trade.jobs;
    assert!(jobs[0].hands.is_some(), "the older job starts");
    assert!(jobs[1].hands.is_none(), "the one hand at home is held");
    run_trade_hour(&rules, &mut state, at(5, 9)).unwrap();
    assert!(state.places[0].trade.jobs[1].hands.is_none());
    // The hour the first is done its hand is free and the second starts: completion comes before starts in the hour.
    run_trade_hour(&rules, &mut state, at(5, 10)).unwrap();
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
    let second = state.places[0].trade.jobs[0].hands.clone().unwrap();
    assert_eq!(second.started, hours(at(5, 10)));
}

/// Two traders' jobs and a build that frees the one hand at home at noon of `day` of March: the place of the case.
fn competing_hands(day: u8) -> (Rules, EconomyState) {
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
    tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].levels = 1;
    // The peasants' store is empty, so it has room for the wage whatever the day's eating and payday leave of its people.
    place.pops[PEASANT].stock.fill(0);
    for pop in [PEASANT, CLERGY, THIRD] {
        place.pops[pop].stock[wood(&rules)] = 2;
    }
    for pop in [CLERGY, THIRD] {
        spare(&rules, &mut place, pop, "oats", 5);
    }
    tests::prepare_test_people(&mut place);
    let mut state = state_of(place);
    let start = hours(at(day, 8));
    for pop in [PEASANT, CLERGY, THIRD] {
        state
            .order_build(&rules, 0, pop, "hand_cart", start)
            .unwrap();
    }
    (rules, state)
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Compare both orderings in one complete fixture."
)]
fn noon_contract_payment_precedes_waiting_build_wages() {
    let (mut rules, mut state) = competing_hands(2);
    for building in &mut rules.buildings {
        building.market_capacity_ml_per_unit = 0;
    }
    state.places[0]
        .trade
        .jobs
        .retain(|job| job.pop as usize == CLERGY);
    for (index, pop) in state.places[0].pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    let oats = good(&rules, "oats");
    state.places[0].pops[CLERGY].stock.fill(0);
    state.places[0].pops[CLERGY].stock[oats] = 10;
    let mut creditor = place(&rules, 1);
    creditor.id = "creditor".into();
    creditor.pops[0].id = 99;
    creditor.pops[0].stock.fill(0);
    state.places.push(creditor);
    let farm = state.places[0]
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .unwrap();
    let mut prices = state.clone();
    update_daily_prices_at(&rules, &mut prices, hours(at(2, 12))).unwrap();
    let wage_offer = prices.places[0].prices_milli[oats] * 270;
    state.places[0].buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), wage_offer);
    let receipt_before = state.places[1].pops[0]
        .consumption
        .food_history
        .expected_kcal();
    let mut baseline = state.clone();
    run_daily_economy(&rules, &mut baseline, at(2, 12)).unwrap();
    assert!(
        baseline.places[0].trade.jobs[0].hands.is_some(),
        "without a due payment the wage starts the build: oats {}, price {}, wage {}, job {:?}",
        baseline.places[0].pops[CLERGY].stock[oats],
        baseline.places[0].prices_milli[oats],
        trade::pop_wage(&rules, &baseline.places[0], PEASANT),
        baseline.places[0].trade.jobs[0]
    );
    assert_eq!(
        baseline.places[0].trade.jobs[0]
            .hands
            .as_ref()
            .unwrap()
            .paid,
        vec![(u32::try_from(oats).unwrap(), 10)],
        "hands {:?}, source wage {}, oats price {}",
        baseline.places[0].trade.jobs[0].hands,
        trade::pop_wage(&rules, &state.places[0], PEASANT),
        baseline.places[0].prices_milli[oats]
    );
    let payer = state.places[0].pops[CLERGY].id;
    let receiver = state.places[1].pops[0].id;
    state
        .contracts
        .credit
        .insert(payer, contracts::Credit::new(500).unwrap());
    state
        .contracts
        .credit
        .insert(receiver, contracts::Credit::new(500).unwrap());
    let resource = contracts::Resource::Good(u32::try_from(oats).unwrap());
    state
        .contracts
        .insert(contracts::Contract {
            kind: "loan".into(),
            parties: [payer, receiver],
            start: 0,
            number: 0,
            schedule: contracts::Schedule::new(at(1, 12), contracts::Period::Days(1), Some(2))
                .unwrap(),
            directions: vec![contracts::Direction {
                given_value: 0,
                payer: 0,
                initial: contracts::OrderedBundle::default(),
                final_payment: contracts::OrderedBundle::default(),
                term: BTreeMap::from([(
                    resource,
                    contracts::TermItem {
                        base_millionths: 10_000_000,
                        arrears: 0,
                        carry: contracts::TermCarry::default(),
                    },
                )])
                .into(),
                principal: contracts::OrderedBundle::default(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        })
        .unwrap();
    let mut reversed = state.clone();
    reversed.places[0].prices_milli[oats] = baseline.places[0].prices_milli[oats];
    run_trade_hour(&rules, &mut reversed, at(2, 11)).unwrap();
    run_daily_economy(&rules, &mut reversed, at(2, 12)).unwrap();
    assert_eq!(
        reversed.contracts.records[&1].directions[0].term[&resource].arrears,
        10
    );
    run_daily_economy(&rules, &mut state, at(2, 12)).unwrap();
    assert!(
        state.places[0].trade.jobs[0].hands.is_none(),
        "the contract takes the wage goods first: hands={:?}, payer={:?}, receiver={:?}, contract={:?}",
        state.places[0].trade.jobs[0].hands,
        state.places[0].pops[CLERGY].stock,
        state.places[0].pops[THIRD].stock,
        state.contracts.records[&1].directions[0]
    );
    assert_eq!(
        state.contracts.records[&1].directions[0].term[&resource].arrears,
        0
    );
    assert_eq!(
        state.places[1].pops[0]
            .consumption
            .food_history
            .expected_kcal(),
        receipt_before + 10 * u128::from(rules.goods[oats].kcal)
    );
}

#[test]
fn two_jobs_compete_for_the_hand_a_build_frees_at_noon_and_the_lower_number_starts() {
    let (rules, mut state) = competing_hands(1);
    // 08:00: the peasants' own build starts with the one hand at home; the other two jobs are ready and have none to hire.
    run_trade_hour(&rules, &mut state, at(1, 8)).unwrap();
    let place = &state.places[0];
    assert!(place.trade.jobs[0].hands.is_some());
    assert!(place.trade.jobs[1].hands.is_none() && place.trade.jobs[2].hands.is_none());
    // 12:00, the daily step first: the build is not done in the daily phase, so the hand is still held and nobody starts; the noon
    // counts a day away for it.
    run_daily_economy(&rules, &mut state, at(1, 12)).unwrap();
    let place = &state.places[0];
    assert_eq!(place.trade.jobs.len(), 3);
    assert!(place.trade.jobs[1].hands.is_none() && place.trade.jobs[2].hands.is_none());
    assert_eq!(place.trade.days_away.values().sum::<u64>(), 1);
    // Then the hourly phase: the build completes, and of the two ready jobs the lower number starts, paying its wage; the other keeps
    // gathering. A hand the build released was counted at this noon already; the start counts only hands beyond those (11c.1).
    // What the hired pop lacks most of, reckoned as the hourly phase begins: the biggest deficit against its target, the goods' order
    // between equals; the wage is paid in it.
    let lacks_most = {
        let place = &state.places[0];
        let people = place.pops[PEASANT].workers + place.pops[PEASANT].dependents;
        (0..rules.goods.len())
            .filter(|good| rules.goods[*good].tags.iter().all(|tag| tag != "herd"))
            .map(|good| {
                let target = pop_target_units(&rules, "peasant", people, good).unwrap();
                let held = pop_market_holding(place, PEASANT, good).unwrap();
                (target.saturating_sub(held), good)
            })
            .max_by(|(a, left), (b, right)| a.cmp(b).then(right.cmp(left)))
            .unwrap()
            .1
    };
    run_trade_hour(&rules, &mut state, at(1, 12)).unwrap();
    let place = &state.places[0];
    assert_eq!(place.trade.vehicles.len(), 1);
    assert_eq!(place.trade.jobs.len(), 2);
    let (winner, loser) = (&place.trade.jobs[0], &place.trade.jobs[1]);
    assert_eq!((winner.number, loser.number), (2, 3));
    let hands = winner.hands.clone().unwrap();
    assert_eq!(
        hands.pop as usize, PEASANT,
        "the peasants' hand is the one hired"
    );
    assert_eq!(hands.paid.len(), 1, "its wage, paid in goods");
    assert_eq!(hands.paid[0].1, 1, "the fewest whole units worth it");
    assert_eq!(
        hands.paid[0].0 as usize, lacks_most,
        "of the good the hired pop lacked most of when the job started"
    );
    assert!(loser.hands.is_none(), "the other is still gathering");
    assert_eq!(
        place.trade.days_away.values().sum::<u64>(),
        1,
        "the one hand freed and hired again that noon is away one day, not two"
    );
}

#[test]
fn a_game_saved_in_the_middle_of_a_build_loads_and_goes_on_as_the_unbroken_game_would() {
    let (rules, mut state) = competing_hands(14);
    run_trade_hour(&rules, &mut state, at(14, 8)).unwrap();
    fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let mut loaded = EconomyState::decode(&mut reader).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, state, "what a save holds is the state");
    // Both games go through the noon of the 14th (its daily step, then its hourly phase), every later noon of the month and the payday
    // of the 1st of April.
    let april = Date {
        month: 4,
        day: 1,
        ..at(14, 12)
    };
    let noons = (14..=31).map(|day| at(day, 12)).chain([april]);
    for date in noons {
        for game in [&mut state, &mut loaded] {
            run_daily_economy(&rules, game, date).unwrap();
            run_trade_hour(&rules, game, date).unwrap();
        }
    }
    assert_eq!(loaded, state);
    assert_eq!(
        state.places[0].trade.vehicles.len(),
        3,
        "each of the three builds went through, one after another, on the one hand"
    );
    assert!(
        state.places[0].trade.days_away.is_empty(),
        "the payday counted the days away and cleared them"
    );
}

#[test]
fn days_away_count_a_worker_as_that_much_less_of_a_worker_at_the_payday() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    tests::flatten_pasture(&mut rules);
    let mut base = tests::shipped_production_fixture(&rules);
    base.places[0].price_drift_carries = vec![0; rules.goods.len()];
    base.places[0].prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    for pop in &mut base.places[0].pops {
        pop.workers = 100;
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    // The first building has ten positions, filled by two pops' five workers each: a worker away is a worker less of its output.
    let positions = {
        let farm = &base.places[0].buildings[0];
        let definition = rules.buildings.iter().find(|b| b.id == farm.kind).unwrap();
        u64::from(farm.levels) * ordinary_places_per_level(definition)
    };
    assert_eq!(positions, 10);
    for pop in 0..2 {
        let employment = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 5)]),
            workers: 5,
        };
        base.places[0].buildings[0].employment[pop] = employment.clone();
        base.places[0].pops[pop].employment[0] = employment;
    }
    tests::prepare_test_people(&mut base.places[0]);
    // The first of October pays the 30 days of September, a harvest month.
    let date = Date {
        year: 768,
        month: 10,
        day: 1,
        hour: 12,
    };
    let run = |days_away: Option<u64>| {
        let mut state = base.clone();
        if let Some(days) = days_away {
            state.places[0].trade.days_away.insert((0, 0), days);
        }
        let ledger = run_daily_economy(&rules, &mut state, date).unwrap();
        (state, ledger)
    };
    let (whole, whole_ledger) = run(None);
    // The first pop's five workers were away fifteen of the thirty days: two and a half workers' worth, of ten.
    let (half, half_ledger) = run(Some(5 * 15));
    // All of them were away all of the thirty days: five of the ten workers are left.
    let (full, full_ledger) = run(Some(5 * 30));
    for state in [&half, &full] {
        assert!(
            state.places[0].trade.days_away.is_empty(),
            "the payday cleared them"
        );
    }
    let farm_output = |ledger: &ProductionLedger| -> Vec<u64> { ledger.produced.clone() };
    let (w, h, f) = (
        farm_output(&whole_ledger),
        farm_output(&half_ledger),
        farm_output(&full_ledger),
    );
    for good in 0..rules.goods.len() {
        // What the farm makes follows its staffing (ten workers, seven and a half, five), and the rest of what the place makes does
        // not: every good falls with the workers away, and by as much for the second step as the first, each a unit short at most.
        assert!(w[good] >= h[good] && h[good] >= f[good], "good {good}");
        let (lost_half, lost_full) = (w[good] - h[good], w[good] - f[good]);
        assert!(
            (lost_half * 2).abs_diff(lost_full) <= 1,
            "good {good}: lost {lost_half} of {} at seven and a half workers and {lost_full} at five",
            w[good]
        );
    }
    assert!(w[good(&rules, "vegetables")] > f[good(&rules, "vegetables")]);
    assert!(
        w.iter().any(|units| *units > 20),
        "the case produces something"
    );
    // This fixture has a committed offer; its funded paydays leave no arrears.
    for state in [&whole, &half, &full] {
        assert!(state.places[0].buildings[0].wage_arrears.is_empty());
    }
}

#[test]
fn an_economy_saved_before_the_vehicles_and_jobs_slice_does_not_decode() {
    let rules = herd_rules();
    let state = state_of(place(&rules, 3));
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    // The counters of vehicles and jobs end the encoding, and the place's trade state ends each place: an older encoding has neither.
    let older = &bytes[..bytes.len() - 16];
    assert!(EconomyState::decode(&mut Reader::new(older)).is_err());
    assert_eq!(
        EconomyState::decode(&mut Reader::new(&bytes))
            .unwrap()
            .to_bytes()
            .unwrap(),
        bytes
    );
}

#[test]
fn a_game_saved_before_the_noon_of_the_first_follows_the_unbroken_game_with_one_day_away() {
    let (rules, mut state) = competing_hands(1);
    run_trade_hour(&rules, &mut state, at(1, 8)).unwrap();
    fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, state);
    for game in [&mut state, &mut loaded] {
        run_daily_economy(&rules, game, at(1, 12)).unwrap();
        run_trade_hour(&rules, game, at(1, 12)).unwrap();
    }
    assert_eq!(loaded, state);
    let place = &state.places[0];
    assert_eq!(
        place
            .trade
            .jobs
            .iter()
            .map(|job| (job.number, job.hands.is_some()))
            .collect::<Vec<_>>(),
        [(2, true), (3, false)],
        "the lower number starts, the other is still gathering"
    );
    assert_eq!(place.trade.jobs[0].hands.as_ref().unwrap().paid.len(), 1);
    assert_eq!(place.trade.days_away.values().sum::<u64>(), 1);
}

#[test]
fn two_builds_held_at_once_charge_their_hands_to_different_positions_of_the_pop() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    // The peasants have two workers, one in each of two farms; the other pops have none at home.
    only_workers(&mut place, PEASANT, 2);
    let first = farm_workers(&rules, &mut place, PEASANT, 1);
    let second = farm_workers(&rules, &mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 4;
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

/// A buyer whose job lacks four hides, with a store that takes three of them, and a seller of four hides for oats at equal prices:
/// `starter` is the pop that has the day's capacity and so starts the swap.
fn hides_for_a_job(starter: usize) -> (Rules, EconomyState) {
    let mut rules = herd_rules();
    let hides = good(&rules, "hides");
    rules.goods[hides].pop_limit_milli = 1000;
    rules.validate("fixture").unwrap();
    let mut place = place(&rules, 3);
    // Three people each: a store of three hides at most, and room for little else.
    for pop in &mut place.pops {
        pop.workers = 3;
        pop.dependents = 0;
        pop.cells = population::Population::opening(3, 0, false);
    }
    set_price(&rules, &mut place, "hides", 1);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hides", "hardwood"]);
    for pop in &mut place.pops {
        pop.stock[hides] = 0;
    }
    place.pops[THIRD].culture = "ulaid".to_owned();
    // The buyer (THIRD) has wood for the job and oats to spare; the seller (CLERGY) has four hides and wants oats.
    place.pops[THIRD].stock[wood(&rules)] = 4;
    spare(&rules, &mut place, THIRD, "oats", 100);
    want(&rules, &mut place, CLERGY, "oats", 4);
    place.pops[CLERGY].stock[hides] = 4;
    capacity(&mut rules, &mut place, starter, 100_000_000);
    let mut state = state_of(place);
    state.order_build(&rules, 0, THIRD, "currach", 0).unwrap();
    (rules, state)
}

#[test]
fn funded_household_oats_are_received_before_a_waiting_jobs_oats() {
    let mut rules = herd_rules();
    let honey = good(&rules, "honey");
    let oats = good(&rules, "oats");
    rules.goods[honey].base_price = rules.goods[oats].base_price;
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    // Four oats of household need are funded, but the job's four oats are not.
    let payment = (4 * rules.goods[oats].base_price).div_ceil(rules.goods[honey].base_price);
    assert!(payment * rules.goods[honey].base_price < 8 * rules.goods[oats].base_price);
    want(&rules, &mut place, PEASANT, "oats", 4);
    spare(&rules, &mut place, PEASANT, "honey", payment);
    spare(&rules, &mut place, CLERGY, "oats", 4);
    want(&rules, &mut place, CLERGY, "honey", payment);
    capacity(&mut rules, &mut place, PEASANT, 100_000_000);
    let mut needs = vec![0; rules.goods.len()];
    needs[oats] = 4;
    place.trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(PEASANT).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        hands: None,
        given_up: None,
    });
    let target = swap_tests::target(&rules, &place, PEASANT, "oats");
    let mut state = state_of(place);
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].pops[PEASANT].stock[oats], target);
    assert_eq!(state.places[0].trade.jobs[0].stock[oats], 0);
}

#[test]
fn a_full_household_is_skipped_for_the_funded_part_of_a_job() {
    let mut rules = herd_rules();
    let oats = good(&rules, "oats");
    let honey = good(&rules, "honey");
    rules.goods[honey].base_price = rules.goods[oats].base_price;
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    want(&rules, &mut place, PEASANT, "oats", 4);
    spare(&rules, &mut place, PEASANT, "honey", 6);
    spare(&rules, &mut place, CLERGY, "oats", 4);
    want(&rules, &mut place, CLERGY, "honey", 4);
    let held = place.pops[PEASANT].stock[oats];
    rules.goods[oats].pop_limit_milli = held;
    capacity(&mut rules, &mut place, PEASANT, 100_000_000);
    let mut needs = vec![0; rules.goods.len()];
    needs[oats] = 4;
    place.trade.jobs.push(Job {
        number: 1,
        pop: u32::try_from(PEASANT).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        hands: None,
        given_up: None,
    });
    let mut state = state_of(place);
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].pops[PEASANT].stock[oats], held);
    assert_eq!(state.places[0].trade.jobs[0].stock[oats], 2);
}

#[test]
fn a_jobs_swap_receipt_is_not_capped_by_its_traders_store_whichever_pop_starts_the_swap() {
    for starter in [THIRD, CLERGY] {
        let (rules, mut state) = hides_for_a_job(starter);
        let hides = good(&rules, "hides");
        assert_eq!(state.places[0].trade.jobs[0].lack(hides), 4);
        swap::run_daily_swaps(&rules, &mut state).unwrap();
        let place = &state.places[0];
        assert_eq!(
            place.trade.jobs[0].stock[hides], 4,
            "all four hides reached the job when pop {starter} started"
        );
        assert_eq!(
            place.pops[THIRD].stock[hides], 0,
            "none went through the store"
        );
        assert_eq!(place.pops[CLERGY].stock[hides], 0);
    }
}

#[test]
fn a_saved_trade_state_that_names_what_does_not_exist_is_refused() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", 0)
        .unwrap();
    validate_trade_state(&rules, &state).unwrap();
    let broken = |change: &dyn Fn(&mut EconomyState)| {
        let mut bad = state.clone();
        change(&mut bad);
        // The save decodes whatever it holds: only the validator refuses it.
        let mut bytes = Vec::new();
        bad.encode(&mut bytes).unwrap();
        let loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        validate_trade_state(&rules, &loaded).is_err()
    };
    let kinds = u32::try_from(rules.vehicles.len()).unwrap();
    assert!(broken(&|s| s.places[0].trade.jobs[0].kind =
        JobKind::Build {
            vehicle: kinds,
            trip: None
        }));
    assert!(broken(&|s| s.places[0].trade.jobs[0].pop = 99));
    assert!(broken(&|s| s.places[0].trade.jobs[0]
        .stock
        .pop()
        .map(drop)
        .unwrap_or_default()));
    assert!(broken(&|s| s.places[0].trade.jobs[0].number = 0));
    assert!(broken(&|s| s.trade.jobs = 0));
    assert!(broken(&|s| {
        s.places[0].trade.jobs[0].hands = Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![(99, 1)],
            rows: Vec::new(),
            started: 0,
            done: 4,
            paid: Vec::new(),
        });
    }));
    assert!(broken(&|s| {
        s.places[0].trade.vehicles.push(Vehicle {
            number: 1,
            kind: kinds,
            pop: 0,
            free: true,
            materials: None,
        });
    }));
    assert!(broken(&|s| {
        s.places[0].trade.days_away.insert((9, 0), 1);
    }));
}

#[test]
fn a_crew_of_a_rehired_hand_and_a_new_one_is_counted_against_each_ones_own_farm() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    // The peasants have two workers, one in each of two farms; nobody else has any.
    only_workers(&mut place, PEASANT, 2);
    let a = farm_workers(&rules, &mut place, PEASANT, 1);
    let b = farm_workers(&rules, &mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 8;
    let mut state = state_of(place);
    let order = |state: &mut EconomyState, vehicle: &str, hour: u8| {
        state
            .order_build(&rules, 0, PEASANT, vehicle, hours(at(14, hour)))
            .unwrap()
    };
    // 07:00 a hand cart holds the first farm's worker until 11:00; 08:00 another holds the second farm's until noon.
    order(&mut state, "hand_cart", 7);
    run_trade_hour(&rules, &mut state, at(14, 7)).unwrap();
    order(&mut state, "hand_cart", 8);
    run_trade_hour(&rules, &mut state, at(14, 8)).unwrap();
    // An ox-cart of two hands, its cattle already got, waits for both.
    let ox = order(&mut state, "ox_cart", 8);
    state.places[0].trade.jobs[2].animals[0] = 1;
    assert_eq!(ox, 3);
    for hour in 9..=11 {
        run_trade_hour(&rules, &mut state, at(14, hour)).unwrap();
    }
    assert!(
        state.places[0]
            .trade
            .jobs
            .iter()
            .any(|job| job.number == 3 && job.hands.is_none())
    );
    // At noon the daily phase counts the second cart's hand at its farm; then the cart is done and the ox-cart starts with the rehired
    // hand and the one the first cart released at 11:00.
    run_daily_economy(&rules, &mut state, at(14, 12)).unwrap();
    run_trade_hour(&rules, &mut state, at(14, 12)).unwrap();
    let place = &state.places[0];
    let started = place.trade.jobs.iter().find(|job| job.number == 3).unwrap();
    assert_eq!(
        started.hands.as_ref().unwrap().by_building,
        [
            (u32::try_from(a).unwrap(), 1),
            (u32::try_from(b).unwrap(), 1)
        ]
    );
    let away = &place.trade.days_away;
    assert_eq!(away.get(&(u32::try_from(a).unwrap(), 0)), Some(&1));
    assert_eq!(away.get(&(u32::try_from(b).unwrap(), 0)), Some(&1));
    assert_eq!(away.len(), 2, "one person-day against each farm");
}

#[test]
fn saved_counts_and_times_that_overflow_are_refused_and_never_panic_the_tick() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    add_building(&rules, &mut state.places[0], "farm", 0);
    add_building(&rules, &mut state.places[0], "farm", 0);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", 0)
        .unwrap();
    let round_trip = |state: &EconomyState| {
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        EconomyState::decode(&mut Reader::new(&bytes)).unwrap()
    };
    // A started job whose hands at two buildings add past the largest count.
    let mut sum = state.clone();
    sum.places[0].trade.jobs[0].hands = Some(Hands {
        pop: 0,
        count: u64::MAX,
        by_building: vec![(0, u64::MAX), (1, 1)],
        rows: Vec::new(),
        started: 0,
        done: 4,
        paid: Vec::new(),
    });
    let sum = round_trip(&sum);
    assert!(validate_trade_state(&rules, &sum).is_err());
    let mut tick = sum.clone();
    let _ = run_trade_hour(&rules, &mut tick, at(14, 12));
    // A waiting job made at an hour whose give-up deadline the clock cannot reach.
    let mut late = state.clone();
    late.places[0].trade.jobs[0].made = u64::MAX;
    let late = round_trip(&late);
    assert!(validate_trade_state(&rules, &late).is_err());
    let mut tick = late.clone();
    run_trade_hour(&rules, &mut tick, at(14, 12)).unwrap();
    let mut gone = state.clone();
    gone.places[0].trade.jobs[0].given_up = Some(u64::MAX);
    assert!(validate_trade_state(&rules, &round_trip(&gone)).is_err());
}

/// A valid saved trade state of every kind: two farms, a started build holding a hand at the first, a waiting job, a vehicle and the
/// days the started build's hand was away.
fn jobs_of(state: &mut EconomyState) -> &mut Vec<Job> {
    &mut state.places[0].trade.jobs
}

fn saved_trade_state() -> (Rules, EconomyState) {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    farm_workers(&rules, &mut place, PEASANT, 1);
    farm_workers(&rules, &mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    let mut state = state_of(place);
    for _ in 0..2 {
        state
            .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(14, 8)))
            .unwrap();
    }
    run_trade_hour(&rules, &mut state, at(14, 8)).unwrap();
    state.places[0].trade.vehicles.push(Vehicle {
        number: 1,
        kind: 0,
        pop: 0,
        free: true,
        materials: None,
    });
    state.trade.vehicles = 1;
    trade::count_days_away(&mut state.places[0]);
    validate_trade_state(&rules, &state).unwrap();
    (rules, state)
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One out-of-domain case for each saved trade field, beside the others, so a missing one is seen."
)]
fn every_saved_trade_field_is_checked_against_its_whole_domain() {
    let (rules, state) = saved_trade_state();
    let last = trade::last_hour();
    let refused = |change: &dyn Fn(&mut EconomyState)| {
        let mut bad = state.clone();
        change(&mut bad);
        let mut bytes = Vec::new();
        bad.encode(&mut bytes).unwrap();
        let loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        validate_trade_state(&rules, &loaded).is_err()
    };
    // Counters: the next number must be issuable and above every number in use.
    assert!(refused(&|s| s.trade.vehicles = u64::MAX));
    assert!(refused(&|s| s.trade.jobs = u64::MAX));
    assert!(refused(&|s| s.trade.vehicles = 0));
    assert!(refused(&|s| s.trade.jobs = 1));
    // Numbers: unique across the economy, in range, increasing.
    assert!(refused(&|s| s.places[0].trade.vehicles.push(Vehicle {
        number: 1,
        kind: 0,
        pop: 0,
        free: true,
        materials: None
    })));
    assert!(refused(&|s| jobs_of(s)[1].number = jobs_of(s)[0].number));
    assert!(refused(&|s| jobs_of(s)[0].number = 0));
    // Indices and dimensions.
    let kinds = u32::try_from(rules.vehicles.len()).unwrap();
    assert!(refused(&|s| jobs_of(s)[0].kind = JobKind::Build {
        vehicle: kinds,
        trip: None
    }));
    assert!(refused(&|s| jobs_of(s)[0].pop = 99));
    assert!(refused(&|s| s.places[0].trade.vehicles[0].kind = kinds));
    assert!(refused(&|s| s.places[0].trade.vehicles[0].pop = 99));
    assert!(refused(&|s| s.places[0].trade.vehicles[0].materials =
        Some(VehicleMaterials {
            goods: vec![],
            animals: vec![]
        })));
    assert!(refused(&|s| {
        jobs_of(s)[0].need_goods.pop();
    }));
    // What a build needs is what its kind is built with; a job holds no more than it needs.
    assert!(refused(&|s| jobs_of(s)[1].need_animals[0] = 1));
    assert!(refused(&|s| jobs_of(s)[1].stock[0] = 1));
    // Hands: the build's own count, in buildings that exist, ordered, each within what the pop works there, paid in real goods.
    let with_hands = |change: &dyn Fn(&mut Hands)| {
        refused(&|s| {
            let mut h = s.places[0].trade.jobs[0].hands.clone().unwrap();
            change(&mut h);
            s.places[0].trade.jobs[0].hands = Some(h);
        })
    };
    assert!(with_hands(&|h| h.count = 2));
    assert!(with_hands(&|h| h.pop = 99));
    assert!(with_hands(&|h| h.by_building = vec![(0, u64::MAX), (1, 1)]));
    assert!(with_hands(&|h| h.by_building = vec![(99, 1)]));
    assert!(with_hands(&|h| h.by_building = vec![(1, 1), (0, 1)]));
    assert!(with_hands(&|h| h.by_building = vec![(0, 2)]));
    assert!(with_hands(&|h| h.paid = vec![(99, 1)]));
    assert!(with_hands(&|h| h.paid = vec![(0, 0)]));
    assert!(with_hands(&|h| h.done += 1));
    assert!(with_hands(&|h| h.started = 0));
    assert!(with_hands(&|h| {
        h.started = last + 1;
        h.done = last + 5;
    }));
    assert!(refused(&|s| jobs_of(s)[0].given_up = Some(0)));
    // Hours: every saved hour is in the calendar. The first hour past it is refused apart from integer overflow; a deadline made from an
    // hour inside it may fall beyond the end, where it is never reached.
    let waiting = |s: &mut EconomyState| {
        s.places[0]
            .trade
            .jobs
            .iter()
            .position(|j| j.hands.is_none())
            .unwrap()
    };
    assert!(refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].made = last + 1;
    }));
    assert!(!refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].made = last;
    }));
    assert!(refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].made = u64::MAX;
    }));
    assert!(refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].made = 0;
        jobs_of(s)[i].given_up = Some(last + 1);
    }));
    assert!(!refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].made = 0;
        jobs_of(s)[i].given_up = Some(last);
    }));
    // Days away: a building and a pop that exist, and no more than a month of the people the pop has at work.
    assert!(refused(&|s| {
        s.places[0].trade.days_away.insert((99, 0), 1);
    }));
    assert!(refused(&|s| {
        s.places[0].trade.days_away.insert((0, 99), 1);
    }));
    assert!(refused(&|s| {
        s.places[0].trade.days_away.insert((0, 0), u64::MAX);
    }));
    assert!(refused(&|s| {
        s.places[0].trade.days_away.insert((0, 0), 0);
    }));
    assert!(refused(&|s| {
        s.places[0].trade.days_away.insert((0, 0), (31 << 32) + 1);
    }));
    // A started job holds everything it needs, and what it needs meets what its vehicle is built from.
    let started = |s: &mut EconomyState| {
        s.places[0]
            .trade
            .jobs
            .iter()
            .position(|j| j.hands.is_some())
            .unwrap()
    };
    let wood_index = wood(&rules);
    assert!(refused(&|s| {
        let i = started(s);
        jobs_of(s)[i].stock[wood_index] = 0;
    }));
    assert!(refused(&|s| {
        let i = started(s);
        jobs_of(s)[i].need_goods[wood_index] = 0;
        jobs_of(s)[i].stock[wood_index] = 0;
    }));
    assert!(refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].need_goods[wood_index] = 1;
    }));
}

#[test]
fn a_worker_who_dies_after_building_leaves_a_save_that_loads_and_pays() {
    let (rules, mut state) = saved_trade_state();
    // Both builds are done by 16:00; the peasants' one worker dies, leaving no workers and no held hands.
    run_trade_hour(&rules, &mut state, at(14, 12)).unwrap();
    run_trade_hour(&rules, &mut state, at(14, 16)).unwrap();
    assert_eq!(state.places[0].trade.vehicles.len(), 3);
    assert!(state.places[0].trade.jobs.is_empty());
    state.places[0].pops[PEASANT].workers = 0;
    for job in &mut state.places[0].pops[PEASANT].employment {
        job.workers = 0;
    }
    for building in &mut state.places[0].buildings {
        building.employment[PEASANT].workers = 0;
    }
    tests::prepare_test_people(&mut state.places[0]);
    assert!(!state.places[0].trade.days_away.is_empty());
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    validate_trade_state(&rules, &loaded).unwrap();
    // The payday after counts the days (a worker who is gone has none to lose) and clears them.
    let april = Date {
        month: 4,
        day: 1,
        ..at(14, 12)
    };
    run_daily_economy(&rules, &mut loaded, april).unwrap();
    assert!(loaded.places[0].trade.days_away.is_empty());
}

#[test]
fn a_build_ordered_in_the_last_days_of_the_calendar_can_be_saved_and_loaded() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    farm_workers(&rules, &mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    let now = trade::last_hour() - 14;
    let date = GameTime::from_hours(now).date().unwrap();
    // The give-up deadline of a waiting job would be past the calendar; the job starts at once, so it never needs it.
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", now)
        .unwrap();
    run_trade_hour(&rules, &mut state, date).unwrap();
    assert!(state.places[0].trade.jobs[0].hands.is_some());
    fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    validate_trade_state(&rules, &loaded).unwrap();
    let done = GameTime::from_hours(now + 4).date().unwrap();
    for game in [&mut state, &mut loaded] {
        run_trade_hour(&rules, game, done).unwrap();
    }
    assert_eq!(state, loaded);
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
    // An order for an hour outside the calendar is refused.
    assert!(
        state
            .order_build(&rules, 0, PEASANT, "hand_cart", trade::last_hour() + 1)
            .is_err()
    );
}

#[test]
fn saved_absences_that_overflow_do_not_panic_the_payday_and_a_vehicle_number_is_never_issued_twice()
{
    // Two absence records of one farm whose sum overflows: refused on load, and the payday that reads them cannot panic.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    tests::flatten_pasture(&mut rules);
    let mut state = tests::shipped_production_fixture(&rules);
    state.places[0].price_drift_carries = vec![0; rules.goods.len()];
    state.places[0].prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    for pop in &mut state.places[0].pops {
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    state.places[0].trade.days_away.insert((0, 0), u64::MAX);
    state.places[0].trade.days_away.insert((0, 1), 1);
    assert!(validate_trade_state(&rules, &state).is_err());
    let first_of_october = Date {
        year: 768,
        month: 10,
        day: 1,
        hour: 12,
    };
    let _ = run_daily_economy(&rules, &mut state, first_of_october);
    // Two builds due together with one number left: the tick fails and changes nothing, rather than issuing a number twice.
    let (rules, mut full) = saved_trade_state();
    full.places[0].trade.jobs.retain(|j| j.hands.is_some());
    let mut second = full.places[0].trade.jobs[0].clone();
    second.number = 3;
    full.trade.jobs = 3;
    second.hands.as_mut().unwrap().by_building = vec![(1, 1)];
    full.places[0].trade.jobs.push(second);
    full.trade.vehicles = u64::MAX - 1;
    full.places[0].trade.vehicles.clear();
    let before = full.clone();
    let due = GameTime::from_hours(full.places[0].trade.jobs[0].hands.as_ref().unwrap().done)
        .date()
        .unwrap();
    assert!(run_trade_hour(&rules, &mut full, due).is_err());
    assert_eq!(full, before, "nothing was committed");
}

#[test]
fn a_build_whose_completion_falls_past_the_calendars_end_saves_and_loads_through_the_hours_left() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    farm_workers(&rules, &mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    // 21:00 on the last day: a four-hour cart is due two hours after the calendar's last hour.
    let now = trade::last_hour() - 2;
    let date = |hour: u64| GameTime::from_hours(hour).date().unwrap();
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", now)
        .unwrap();
    run_trade_hour(&rules, &mut state, date(now)).unwrap();
    fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    validate_trade_state(&rules, &loaded).unwrap();
    for game in [&mut state, &mut loaded] {
        for hour in [now + 1, now + 2] {
            run_trade_hour(&rules, game, date(hour)).unwrap();
        }
    }
    assert_eq!(state, loaded);
    assert!(
        state.places[0].trade.jobs[0].hands.is_some(),
        "still under way at the last hour"
    );
}

#[test]
fn recorded_needs_beyond_what_any_recipe_could_ask_are_refused_and_never_overflow() {
    // Three goods that supply the wood category in the largest multipliers the rules allow: the rules are valid, an ordinary cart is
    // ordered and validates, and a save with impossible needs across them is refused, not panicked on.
    let mut rules = herd_rules();
    for id in ["oats", "barley", "peas_beans"] {
        let good = good(&rules, id);
        rules.goods[good].tags.push("wood".to_owned());
        rules.goods[good]
            .supplies
            .insert("wood".to_owned(), 9_000_000_000_000_000_000);
    }
    rules.validate("fixture").unwrap();
    let mut place = place(&rules, 3);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", 0)
        .unwrap();
    validate_trade_state(&rules, &state).unwrap();
    let mut bad = state.clone();
    for id in ["oats", "barley", "peas_beans"] {
        bad.places[0].trade.jobs[0].need_goods[good(&rules, id)] = u64::MAX;
    }
    assert!(validate_trade_state(&rules, &bad).is_err());
}

#[test]
fn home_census_excludes_named_people_and_each_away_sex_including_flagged() {
    use crate::population::{Population, Sex};
    let mut cells = Population::default();
    cells.men.adults = 10;
    cells.women.adults = 8;
    cells.women.children = 3;
    let mut named = Population::default();
    named.men.adults = 2;
    named.women.children = 1;
    let row = |sex, count, flagged| away::AwayRow {
        building: None,
        job: None,
        sex,
        count,
        flagged,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [count, 0, 0, 0],
    };
    let mut trade = PlaceTrade::default();
    trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        hands: Some(Hands {
            pop: 0,
            count: 5,
            by_building: vec![],
            rows: vec![row(Sex::Man, 3, 1), row(Sex::Woman, 2, 0)],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    let home = trade.anonymous_at_home(0, &cells, &named).unwrap();
    assert_eq!(
        (home.men.adults, home.women.adults, home.women.children),
        (5, 6, 2)
    );
    assert_eq!(
        trade
            .anonymous_at_home(1, &cells, &named)
            .unwrap()
            .men
            .adults,
        8
    );
    trade.jobs[0].hands.as_mut().unwrap().count = 6;
    assert!(trade.anonymous_at_home(0, &cells, &named).is_none());
}

#[test]
fn sick_person_days_survive_save_and_floor_once_at_payday() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    let building = add_building(&rules, &mut place, "farm", 1);
    for _ in 0..6 {
        assert!(place.trade.accrue_sick_days(building, 0, 250_000));
    }
    place
        .trade
        .days_away
        .insert((u32::try_from(building).unwrap(), 0), 2);
    let mut bytes = Vec::new();
    place.trade.encode(&mut bytes).unwrap();
    place.trade = PlaceTrade::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(trade::take_days_away(&mut place, building), vec![3]);
    assert_eq!(trade::take_days_away(&mut place, building), vec![0]);
}

#[test]
fn daily_sick_work_combines_conditions_and_reduces_payday_days() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    only_workers(&mut place, PEASANT, 10);
    place.pops[PEASANT].cells = population::Population::default();
    place.pops[PEASANT].cells.men.adults = 10;
    let building = farm_workers(&rules, &mut place, PEASANT, 10);
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut tb = disease::DiseaseTrack {
        introduction_ppm: 1_000_000,
        cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
    };
    tb.cells[adult] = disease::DiseaseCell::new(8, 2, 0);
    place.pops[PEASANT]
        .disease_state
        .diseases
        .insert("tuberculosis".into(), tb);
    place.pops[PEASANT].disease_state.plague[adult] = disease::PlagueCell::new(10, 0, 0, 0);
    let mut cells = std::array::from_fn(|_| {
        population::Memberships::new(0, vec![vec![0, 0], vec![0, 0, 0]]).unwrap()
    });
    cells[adult] = population::Memberships::new(10, vec![vec![9, 1], vec![9, 0, 1]]).unwrap();
    place.pops[PEASANT].condition_states = Some(
        conditions::ConditionStates::new(vec!["cancer".into(), "haemochromatosis".into()], cells)
            .unwrap(),
    );
    let mut live = state_of(place.clone());
    run_daily_economy(&rules, &mut live, at(2, 12)).unwrap();
    assert_eq!(
        live.places[0].trade.sick_days_millionths[&(u32::try_from(building).unwrap(), 0)],
        1_706_500
    );
    for _ in 0..2 {
        trade::accumulate_sick_days(&rules, &mut place).unwrap();
    }
    assert_eq!(
        place.trade.sick_days_millionths[&(u32::try_from(building).unwrap(), 0)],
        3_413_000
    );
    assert_eq!(trade::take_days_away(&mut place, building), vec![3]);
    let id = u32::try_from(building).unwrap();
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![(id, 1)],
            rows: vec![away::AwayRow {
                building: Some(id),
                job: Some("field_hands".into()),
                sex: population::Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    trade::count_days_away(&mut place);
    trade::accumulate_sick_days(&rules, &mut place).unwrap();
    assert_eq!(place.trade.sick_days_millionths[&(id, 0)], 1_535_850);
    assert_eq!(trade::take_days_away(&mut place, building), vec![2]);
}

#[test]
fn heavy_work_uses_pooled_sex_rates_and_excludes_held_hands() {
    let mut rules = demography_fixture_rules();
    let fowling = fixtures::shipped()
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter()
        .find(|m| m.id == "seabird_fowling")
        .unwrap()
        .clone();
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[1] = fowling;
    let mut place = place(&rules, 1);
    let building = add_building(&rules, &mut place, "farm", 4);
    place.buildings[building].method_levels = vec![1, 3, 0, 0];
    place.buildings[building].employment[0].workers = 20;
    place.buildings[building].employment[0]
        .sex_jobs
        .insert("peasant_labour".into(), SexCounts { men: 10, women: 10 });
    let id = u32::try_from(building).unwrap();
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        hands: Some(Hands {
            pop: 0,
            count: 2,
            by_building: vec![(id, 2)],
            rows: vec![away::AwayRow {
                building: Some(id),
                job: Some("peasant_labour".into()),
                sex: population::Sex::Man,
                count: 2,
                flagged: 1,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [2, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    let heavy = condition_start::heavy_work_at_home(&rules, &place, 0).unwrap();
    assert_eq!((heavy.men, heavy.women), (9, 10));
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let heavy = condition_start::heavy_work_at_home(&rules, &place, 0).unwrap();
    assert_eq!((heavy.men, heavy.women), (9, 0));
}

#[test]
fn daily_environmental_onsets_use_home_cells_and_saved_carries() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    let male = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let elder = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Elder);
    let mut cells =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0]; 3]).unwrap());
    for index in [male, elder] {
        cells[index] = population::Memberships::new(365_000, vec![vec![365_000, 0]; 3]).unwrap();
    }
    place.pops[0].condition_states = Some(
        conditions::ConditionStates::new(
            vec!["cancer".into(), "smoke_lung".into(), "worn_joints".into()],
            cells,
        )
        .unwrap(),
    );
    let mut daily = state_of(place.clone());
    run_daily_economy(&rules, &mut daily, at(2, 12)).unwrap();
    assert_eq!(
        daily.places[0].pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(male)
            .unwrap()
            .states()
            .next()
            .unwrap()[1],
        1
    );
    condition_start::apply_environmental_onsets(&rules, &mut place).unwrap();
    let states = place.pops[0].condition_states.as_ref().unwrap();
    assert_eq!(
        states
            .cell(male)
            .unwrap()
            .states()
            .map(|s| s[1])
            .collect::<Vec<_>>(),
        [1, 0, 2]
    );
    assert_eq!(
        states
            .cell(elder)
            .unwrap()
            .states()
            .map(|s| s[1])
            .collect::<Vec<_>>(),
        [9, 6, 15]
    );
    let mut bytes = Vec::new();
    states.encode(&mut bytes).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::decode(&mut Reader::new(&bytes)).unwrap());
    condition_start::apply_environmental_onsets(&rules, &mut place).unwrap();
    let states = place.pops[0].condition_states.as_ref().unwrap();
    assert_eq!(states.cell(male).unwrap().states().nth(1).unwrap()[1], 1);
    assert_eq!(states.cell(elder).unwrap().states().next().unwrap()[1], 19);
}

#[test]
fn clinical_haemochromatosis_onset_includes_disabled_and_elder_cells() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    let mut cells =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0]]).unwrap());
    for stage in [
        population::Stage::Adult,
        population::Stage::Disabled,
        population::Stage::Elder,
    ] {
        for sex in [population::Sex::Man, population::Sex::Woman] {
            let index = deaths::DeathPlans::index(sex, stage);
            cells[index] =
                population::Memberships::new(365_000, vec![vec![0, 365_000, 0]]).unwrap();
        }
    }
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["haemochromatosis".into()], cells).unwrap());
    let mut daily = state_of(place.clone());
    run_daily_economy(&rules, &mut daily, at(2, 12)).unwrap();
    condition_start::apply_genetic_onsets(&rules, &mut place).unwrap();
    assert_eq!(
        daily.places[0].pops[0].condition_states,
        place.pops[0].condition_states
    );
    condition_start::apply_genetic_onsets(&rules, &mut place).unwrap();
    let state = place.pops[0].condition_states.as_ref().unwrap();
    for stage in [
        population::Stage::Adult,
        population::Stage::Disabled,
        population::Stage::Elder,
    ] {
        let men = deaths::DeathPlans::index(population::Sex::Man, stage);
        let women = deaths::DeathPlans::index(population::Sex::Woman, stage);
        assert_eq!(state.cell(men).unwrap().states().next().unwrap()[2], 11);
        assert_eq!(state.cell(women).unwrap().states().next().unwrap()[2], 1);
    }
}

#[test]
fn daily_ageing_uses_home_anonymous_cells_and_releases_its_selected_job() {
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    let pop = &mut place.pops[0];
    pop.cells = population::Population::default();
    pop.cells.men.adults = 16_428;
    pop.workers = 16_428;
    pop.dependents = 0;
    let male = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut track = disease::DiseaseTrack {
        introduction_ppm: 0,
        cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
    };
    track.cells[male] = disease::DiseaseCell::new(16_425, 0, 0);
    pop.disease_state
        .diseases
        .insert("tuberculosis".into(), track);
    pop.disease_state.plague[male] = disease::PlagueCell::new(16_425, 0, 0, 0);
    let building = add_building(&rules, &mut place, "farm", 1643);
    place.buildings[building].method_levels = vec![1643, 0, 0, 0];
    let employment = Employment {
        workers: 16_427,
        jobs: BTreeMap::from([("peasant_labour".into(), 16_427)]),
        sex_jobs: BTreeMap::from([(
            "peasant_labour".into(),
            SexCounts {
                men: 16_427,
                women: 0,
            },
        )]),
    };
    place.buildings[building].employment[0] = employment.clone();
    place.pops[0].employment[building] = employment;
    let id = u32::try_from(building).unwrap();
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        hands: Some(Hands {
            pop: 0,
            count: 2,
            by_building: vec![(id, 2)],
            rows: vec![away::AwayRow {
                building: Some(id),
                job: Some("peasant_labour".into()),
                sex: population::Sex::Man,
                count: 2,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [2, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    let mut named = population::Population::default();
    named.men.adults = 1;
    let before = place.clone();
    let mut invalid = named.clone();
    invalid.men.adults = u64::MAX;
    assert!(place_ageing::advance(&rules, &mut place, &[invalid]).is_err());
    assert_eq!(place, before);
    place_ageing::advance(&rules, &mut place, &[named]).unwrap();
    assert_eq!(
        (
            place.pops[0].cells.men.adults,
            place.pops[0].cells.men.elders
        ),
        (16_427, 1)
    );
    assert_eq!(
        (place.pops[0].workers, place.pops[0].dependents),
        (16_427, 1)
    );
    assert_eq!(
        place.buildings[building].employment[0].sex_jobs["peasant_labour"].men,
        16_426
    );
    assert_eq!(
        place.pops[0].employment[building],
        place.buildings[building].employment[0]
    );
    assert_eq!(place.trade.jobs[0].hands.as_ref().unwrap().count, 2);
    assert_eq!(
        place.pops[0].disease_state.diseases["tuberculosis"].cells[male].susceptible,
        16_424
    );
}

#[test]
fn delivery_plans_use_home_women_named_partners_and_food_held() {
    let mut rules = herd_rules();
    for id in [
        "births_food",
        "births_crowding",
        "births_satisfaction",
        "births_literacy",
    ] {
        rules
            .curves
            .insert(id.into(), vec![[0, 1000], [2000, 1000]]);
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 10;
    place.pops[0].cells.women.adults = 10;
    place.pops[0].cells.women.disabled = 2;
    place.pops[0].workers = 20;
    place.pops[0].dependents = 2;
    place.pops[0].stock.fill(0);
    let oats = good(&rules, "oats");
    place.pops[0].consumption.sustainability =
        Some(num_rational::BigRational::from_integer(2.into()));
    let mut named = population::Population::default();
    named.men.adults = 1;
    named.women.adults = 1;
    place_births::plan(&rules, &mut place, &[named], 0, false).unwrap();
    assert_eq!(place.pops[0].delivery_plan.daily_millionths, 4008);
    place.pops[0].stock[oats] = 0;
    place.pops[0].consumption.sustainability =
        Some(num_rational::BigRational::from_integer(0.into()));
    place_births::plan(
        &rules,
        &mut place,
        &[population::Population::default()],
        0,
        false,
    )
    .unwrap();
    assert_eq!(place.pops[0].delivery_plan.daily_millionths, 3607);
}
#[test]
fn delivery_uses_sustainability_and_rejects_invalid_census() {
    let mut rules = herd_rules();
    for id in [
        "births_food",
        "births_crowding",
        "births_satisfaction",
        "births_literacy",
    ] {
        rules
            .curves
            .insert(id.into(), vec![[0, 1000], [2000, 1000]]);
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 10;
    place.pops[0].cells.women.adults = 10;
    place.pops[0].workers = 20;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    let oats = good(&rules, "oats");
    let house = add_building(&rules, &mut place, "farm", 1);
    let mut accounts = empty_storehouse_accounts(&rules, 1);
    accounts.pops[0][oats] = 1;
    place.buildings[house].storehouse_accounts = Some(accounts);
    place.pops[0].consumption.sustainability =
        Some(num_rational::BigRational::from_integer(1.into()));
    place_births::plan(
        &rules,
        &mut place,
        &[population::Population::default()],
        0,
        false,
    )
    .unwrap();
    let with_account = place.pops[0].delivery_plan.daily_millionths;
    let account = place.buildings[house].storehouse_accounts.take().unwrap();
    place.pops[0].stock[oats] = account.pops[0][oats];
    place_births::plan(
        &rules,
        &mut place,
        &[population::Population::default()],
        0,
        false,
    )
    .unwrap();
    assert_eq!(place.pops[0].delivery_plan.daily_millionths, with_account);
    place.pops[0].consumption.sustainability =
        Some(num_rational::BigRational::from_integer(0.into()));
    place_births::plan(
        &rules,
        &mut place,
        &[population::Population::default()],
        0,
        false,
    )
    .unwrap();
    assert!(place.pops[0].delivery_plan.daily_millionths < with_account);
    let before = place.clone();
    assert!(place_births::plan(&rules, &mut place, &[], 0, false).is_err());
    assert_eq!(place, before);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The complete event verifies both cause pools and rollback."
)]
fn death_removes_the_fixed_infected_person_and_all_other_memberships() {
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(1, 1, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let employment = Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 2)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 2, women: 0 })]),
    };
    place.buildings[building].employment[0] = employment.clone();
    place.pops[0].employment[building] = employment;
    let named = population::Population::default();
    let before = place.clone();
    assert!(
        place_deaths::remove(
            &rules,
            &mut place,
            0,
            &named,
            population::Sex::Man,
            population::Stage::Adult,
            Some(place_deaths::CausePool::Disease("smallpox", 1))
        )
        .is_ok()
    );
    assert_eq!(place.pops[0].workers, 1);
    assert_eq!(place.pops[0].cells.men.adults, 1);
    let mut last = place.clone();
    let mut book = contracts::ContractBook::default();
    let pop_id = last.pops[0].id;
    place_deaths::remove_with_estates(
        &rules,
        &mut last,
        0,
        &named,
        population::Sex::Man,
        population::Stage::Adult,
        None,
        &mut book,
    )
    .unwrap();
    assert_eq!(last.pops[0].workers, 0);
    assert!(book.estates.contains_key(&pop_id));
    assert_eq!(
        place.buildings[building].employment[0].sex_jobs["peasant_labour"].men,
        1
    );
    assert_eq!(
        place.pops[0].employment[building],
        place.buildings[building].employment[0]
    );
    assert_eq!(
        place.pops[0].disease_state.diseases["smallpox"].cells[cell].infected,
        0
    );
    assert_eq!(place.pops[0].disease_state.plague[cell].susceptible, 1);
    let after = place.clone();
    assert!(
        place_deaths::remove(
            &rules,
            &mut place,
            0,
            &named,
            population::Sex::Man,
            population::Stage::Adult,
            Some(place_deaths::CausePool::Disease("smallpox", 1))
        )
        .is_err()
    );
    assert_eq!(place, after);
    assert_ne!(place, before);
    let mut genetic = before;
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(2, vec![vec![1, 0, 0, 1]]).unwrap();
    genetic.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    place_deaths::remove(
        &rules,
        &mut genetic,
        0,
        &named,
        population::Sex::Man,
        population::Stage::Adult,
        Some(place_deaths::CausePool::Condition("pku_mark", 3)),
    )
    .unwrap();
    assert_eq!(
        genetic.pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .states()
            .next()
            .unwrap(),
        &[1, 0, 0, 0]
    );
    let mut accident = genetic.clone();
    let jobs = place_ageing::rosters(&rules, &accident, 0).unwrap();
    assert!(accident.pops[0].employment_allocations[0].reconcile(&jobs[0]));
    let allocation = accident.pops[0].employment_allocations[0].clone();
    let job = population::EmploymentChoice::Job {
        building: u32::try_from(building).unwrap(),
        job: "peasant_labour".into(),
    };
    place_deaths::remove_from_job(&rules, &mut accident, 0, &named, population::Sex::Man, &job)
        .unwrap();
    assert_eq!(accident.pops[0].employment_allocations[0], allocation);
    assert_eq!(accident.buildings[building].employment[0].workers, 0);
    let after = accident.clone();
    assert!(
        place_deaths::remove_from_job(&rules, &mut accident, 0, &named, population::Sex::Man, &job)
            .is_err()
    );
    assert_eq!(accident, after);
}

#[test]
// Replaces the removed monthly pending-death/floor witness: the named cell is
// excluded from each real removal and a second removal rolls back.
fn death_leaves_the_named_cell_and_removes_the_selected_childhood_mark() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.infants = 2;
    place.pops[0].cells.men.marked_infants = 1;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 2;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Infant);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(1, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(1, vec![vec![0, 1, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let mut named = population::Population::default();
    named.men.infants = 1;
    place_deaths::remove(
        &rules,
        &mut place,
        0,
        &named,
        population::Sex::Man,
        population::Stage::Infant,
        None,
    )
    .unwrap();
    assert_eq!(place.pops[0].cells, named);
    assert_eq!(place.pops[0].dependents, 1);
    let before = place.clone();
    assert!(
        place_deaths::remove(
            &rules,
            &mut place,
            0,
            &named,
            population::Sex::Man,
            population::Stage::Infant,
            None
        )
        .is_err()
    );
    assert_eq!(place, before);
}

#[test]
fn steady_death_expectations_use_anonymous_cells_and_cause_order() {
    let mut rules = herd_rules();
    rules.causes = deaths::Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.elders = 11;
    place.pops[0].cells.women.children = 4;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 15;
    place.pops[0].consumption.necessities_pm = 1000;
    place.pops[0].consumption.satisfaction = 0;
    let mut named = population::Population::default();
    named.men.elders = 1;
    named.women.children = 1;
    let plan = place_steady::expectations(&rules, &place, &[named.clone()]).unwrap();
    let age = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "age")
        .unwrap();
    let accident = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "accident")
        .unwrap();
    let cold = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "cold")
        .unwrap();
    let elder = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Elder);
    let child = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Child);
    assert_eq!(
        plan[0][elder][age],
        num_rational::BigRational::new(30_000.into(), 73.into())
    );
    assert_eq!(
        plan[0][child][accident],
        num_rational::BigRational::new(360.into(), 73.into())
    );
    assert_eq!(
        plan[0][elder][cold],
        num_rational::BigRational::from_integer(0.into())
    );
    assert!(place_steady::expectations(&rules, &place, &[]).is_err());
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![],
            rows: vec![away::AwayRow {
                building: None,
                job: None,
                sex: population::Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    let plan = place_steady::expectations(&rules, &place, &[named]).unwrap();
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    assert_eq!(
        plan[0][adult][accident],
        num_rational::BigRational::new(60.into(), 73.into())
    );
}

#[test]
fn condition_death_expectations_use_affected_cells_and_elder_rates() {
    let mut rules = herd_rules();
    rules.causes = deaths::Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.elders = 10;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 10;
    let elder = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Elder);
    let mut memberships = std::array::from_fn(|_| {
        population::Memberships::new(0, vec![vec![0, 0], vec![0, 0], vec![0, 0], vec![0, 0, 0]])
            .unwrap()
    });
    memberships[elder] =
        population::Memberships::new(10, vec![vec![8, 2], vec![7, 3], vec![9, 1], vec![9, 0, 1]])
            .unwrap();
    place.pops[0].condition_states = Some(
        conditions::ConditionStates::new(
            vec![
                "bleeder".into(),
                "cancer".into(),
                "cystic_fibrosis".into(),
                "haemochromatosis".into(),
            ],
            memberships,
        )
        .unwrap(),
    );
    let result =
        place_steady::expectations(&rules, &place, &[population::Population::default()]).unwrap();
    for (id, expected) in [
        ("haemophilia", 16_000),
        ("cancer", 300_000),
        ("cystic_fibrosis", 60_000),
        ("haemochromatosis", 20_000),
    ] {
        let cause = rules.causes.cause.iter().position(|c| c.id == id).unwrap();
        assert_eq!(
            result[0][elder][cause],
            num_rational::BigRational::new(expected.into(), 73.into())
        );
    }
    place.pops[0].cells.men.elders = 9;
    assert!(
        place_steady::expectations(&rules, &place, &[population::Population::default()]).is_err()
    );
}

#[test]
fn infection_snapshot_uses_anonymous_home_pressure_and_does_not_mutate() {
    use num_rational::BigRational;
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules.diseases.disease.retain(|row| row.id == "pneumonia");
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 110;
    place.pops[0].workers = 110;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(90, 10, 0);
    place.pops[0].disease_state.diseases.insert(
        "pneumonia".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    let mut named = population::Population::default();
    named.men.adults = 10;
    let before = place.clone();
    let plan = place_disease::snapshot(
        &rules,
        &place,
        &[named.clone()],
        1,
        &[1000],
        &BTreeMap::new(),
    )
    .unwrap();
    let entry = plan
        .iter()
        .find(|entry| entry.cell == cell && entry.disease == "pneumonia")
        .unwrap();
    assert_eq!(
        entry.flows.infections,
        BigRational::new(27.into(), 25.into())
    );
    assert_eq!(
        entry.flows.recoveries,
        BigRational::new(566_667.into(), 1_000_000.into())
    );
    assert_eq!(entry.deaths, BigRational::new(1.into(), 10.into()));
    assert_eq!(place, before);
    let imports = BTreeMap::from([("pneumonia".into(), BigRational::from_integer(10.into()))]);
    let imported =
        place_disease::snapshot(&rules, &place, &[named.clone()], 1, &[1000], &imports).unwrap();
    assert_eq!(
        imported
            .iter()
            .find(|entry| entry.cell == cell)
            .unwrap()
            .flows
            .infections,
        BigRational::new(54.into(), 25.into())
    );
    place.pops[0].cells.men.adults = 10;
    place.pops[0].workers = 10;
    place.pops[0]
        .disease_state
        .diseases
        .get_mut("pneumonia")
        .unwrap()
        .cells[cell] = disease::DiseaseCell::default();
    let empty = place_disease::snapshot(&rules, &place, &[named], 1, &[1000], &imports).unwrap();
    assert_eq!(
        empty
            .iter()
            .find(|entry| entry.cell == cell)
            .unwrap()
            .flows
            .infections,
        BigRational::from_integer(0.into())
    );
}

#[test]
fn infection_snapshot_plague_forms_share_susceptible_people() {
    use num_rational::BigRational;
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules
        .diseases
        .disease
        .retain(|row| row.id.starts_with("plague_"));
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 10;
    place.pops[0].workers = 10;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(7, 1, 2, 0);
    let plan = place_disease::snapshot(
        &rules,
        &place,
        &[population::Population::default()],
        1,
        &[1000],
        &BTreeMap::new(),
    )
    .unwrap();
    let entries: Vec<_> = plan.iter().filter(|entry| entry.cell == cell).collect();
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.disease.as_str())
            .collect::<Vec<_>>(),
        ["plague_bubonic", "plague_pneumonic"]
    );
    assert_eq!(
        entries[0].flows.infections,
        BigRational::new(63.into(), 1250.into())
    );
    assert_eq!(
        entries[1].flows.infections,
        BigRational::new(1183.into(), 1500.into())
    );
}

#[test]
fn disability_moves_fixed_disease_membership_and_releases_a_job() {
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let disabled = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Disabled);
    place.pops[0].cell_weights.cells[adult] = weight::Weight::new(800_000);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(1, 1, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[adult] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let employment = Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 2)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 2, women: 0 })]),
    };
    place.buildings[building].employment[0] = employment.clone();
    place.pops[0].employment[building] = employment;
    let named = population::Population::default();
    place_disability::move_adult(
        &rules,
        &mut place,
        0,
        &named,
        population::Sex::Man,
        Some(place_deaths::CausePool::Disease("smallpox", 1)),
    )
    .unwrap();
    assert_eq!((place.pops[0].workers, place.pops[0].dependents), (1, 1));
    assert_eq!(
        place.pops[0].disease_state.diseases["smallpox"].cells[disabled].infected,
        1
    );
    assert_eq!(place.pops[0].disease_state.plague[disabled].susceptible, 1);
    assert_eq!(place.pops[0].cell_weights.cells[disabled].value(), 800_000);
    assert_eq!(place.buildings[building].employment[0].workers, 1);
    assert_eq!(
        place.pops[0].employment[building],
        place.buildings[building].employment[0]
    );
    let before = place.clone();
    assert!(
        place_disability::move_adult(
            &rules,
            &mut place,
            0,
            &named,
            population::Sex::Man,
            Some(place_deaths::CausePool::Disease("smallpox", 1))
        )
        .is_err()
    );
    assert_eq!(place, before);
    let jobs = place_ageing::rosters(&rules, &place, 0).unwrap();
    assert!(place.pops[0].employment_allocations[0].reconcile(&jobs[0]));
    let carry = place.pops[0].employment_allocations[0].clone();
    let job = population::EmploymentChoice::Job {
        building: u32::try_from(building).unwrap(),
        job: "peasant_labour".into(),
    };
    place_disability::move_adult_from_job(
        &rules,
        &mut place,
        0,
        &named,
        population::Sex::Man,
        &job,
    )
    .unwrap();
    assert_eq!(place.pops[0].employment_allocations[0], carry);
    assert_eq!((place.pops[0].workers, place.pops[0].dependents), (0, 2));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The case checks named, repeated, PKU, and rejected selections."
)]
fn child_disability_marks_only_anonymous_people_and_preserves_memberships() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.women.children = 2;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 2;
    let cell = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Child);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(0, 0, 1);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let mut named = population::Population::default();
    named.women.children = 1;
    place_disability::mark_child(
        &mut place,
        0,
        &named,
        population::Sex::Woman,
        population::Stage::Child,
        Some(place_deaths::CausePool::Disease("smallpox", 2)),
    )
    .unwrap();
    assert_eq!(
        (
            place.pops[0].cells.women.children,
            place.pops[0].cells.women.marked_children
        ),
        (2, 1)
    );
    assert_eq!(
        place.pops[0].disease_state.diseases["smallpox"].cells[cell].immune,
        1
    );
    assert_eq!(
        place.pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .states()
            .next()
            .unwrap(),
        &[0, 1, 0, 0]
    );
    place_disability::mark_child(
        &mut place,
        0,
        &named,
        population::Sex::Woman,
        population::Stage::Child,
        Some(place_deaths::CausePool::Disease("smallpox", 2)),
    )
    .unwrap();
    assert_eq!(place.pops[0].cells.women.marked_children, 1);
    let mut pku_place = place.clone();
    let mut pku_states =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    pku_states[cell] = population::Memberships::new(1, vec![vec![0, 0, 1, 0]]).unwrap();
    pku_place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], pku_states).unwrap());
    place_disability::mark_child(
        &mut pku_place,
        0,
        &named,
        population::Sex::Woman,
        population::Stage::Child,
        Some(place_deaths::CausePool::Disease("smallpox", 2)),
    )
    .unwrap();
    assert_eq!(pku_place.pops[0].cells.women.marked_children, 1);
    assert_eq!(
        pku_place.pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .states()
            .next()
            .unwrap(),
        &[0, 0, 1, 0]
    );
    let before = place.clone();
    assert!(
        place_disability::mark_child(
            &mut place,
            0,
            &named,
            population::Sex::Woman,
            population::Stage::Child,
            Some(place_deaths::CausePool::Disease("smallpox", 1))
        )
        .is_err()
    );
    assert_eq!(place, before);
}

#[test]
fn daily_disease_commit_splits_disabled_survivors_before_recovery() {
    let mut rules = demography_fixture_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules.diseases.disease.retain(|row| row.id == "leprosy");
    let row = &mut rules.diseases.disease[0];
    row.duration_days_milli = 1000;
    row.fatal_pm = [0; 4];
    row.disability_pm = 500;
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 10;
    place.pops[0].workers = 10;
    place.pops[0].dependents = 0;
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let disabled = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Disabled);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(0, 10, 0);
    place.pops[0].disease_state.diseases.insert(
        "leprosy".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(10, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[adult] = population::Memberships::new(10, vec![vec![10, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let employment = Employment {
        workers: 10,
        jobs: BTreeMap::from([("peasant_labour".into(), 10)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 10, women: 0 })]),
    };
    place.buildings[building].employment[0] = employment.clone();
    place.pops[0].employment[building] = employment;
    let named = population::Population::default();
    let plans =
        place_disease::apply(&rules, &mut place, &[named], 1, &[1000], &BTreeMap::new()).unwrap();
    assert_eq!(
        plans.iter().find(|plan| plan.cell == adult).unwrap().deaths,
        num_rational::BigRational::from_integer(0.into())
    );
    assert_eq!((place.pops[0].workers, place.pops[0].dependents), (5, 5));
    assert_eq!(
        place.pops[0].disease_state.diseases["leprosy"].cells[adult].susceptible,
        5
    );
    assert_eq!(
        place.pops[0].disease_state.diseases["leprosy"].cells[disabled].susceptible,
        5
    );
    assert_eq!(
        place.pops[0].disease_state.diseases["leprosy"].cells[disabled].infected,
        0
    );
    assert_eq!(place.buildings[building].employment[0].workers, 5);
}

#[test]
fn daily_disease_commit_updates_introduction_from_whole_infections_and_rolls_back() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules.diseases.disease.retain(|row| row.id == "pneumonia");
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 100;
    place.pops[0].workers = 100;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(90, 10, 0);
    place.pops[0].disease_state.diseases.insert(
        "pneumonia".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].cold_state.cold_day = num_rational::BigRational::new(1.into(), 2.into());
    let named = population::Population::default();
    let before = place.clone();
    assert!(
        place_disease::apply(
            &rules,
            &mut place,
            std::slice::from_ref(&named),
            1,
            &[],
            &BTreeMap::new()
        )
        .is_err()
    );
    assert_eq!(place, before);
    place_disease::apply(&rules, &mut place, &[named], 1, &[1000], &BTreeMap::new()).unwrap();
    let track = &place.pops[0].disease_state.diseases["pneumonia"];
    assert_eq!(
        (track.cells[cell].susceptible, track.cells[cell].infected),
        (89, 11)
    );
    assert_eq!(track.introduction_ppm, 20_000);
    assert_eq!(
        place.pops[0].cold_state.cold_day,
        num_rational::BigRational::from_integer(0.into())
    );
}

#[test]
fn daily_plague_commit_splits_whole_bubonic_survivors() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules
        .diseases
        .disease
        .retain(|row| row.id.starts_with("plague_"));
    rules.diseases.disease[0].duration_days_milli = 1000;
    rules.diseases.disease[0].fatal_pm = [0; 4];
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 10;
    place.pops[0].workers = 10;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(0, 10, 0, 0);
    place_disease::apply(
        &rules,
        &mut place,
        &[population::Population::default()],
        1,
        &[1000],
        &BTreeMap::new(),
    )
    .unwrap();
    let plague = &place.pops[0].disease_state.plague[cell];
    assert_eq!((plague.bubonic, plague.pneumonic, plague.immune), (0, 1, 9));
}

#[test]
fn daily_disease_commit_marks_distinct_child_survivors_and_keeps_named_child() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules.diseases.disease.retain(|row| row.id == "smallpox");
    let row = &mut rules.diseases.disease[0];
    row.duration_days_milli = 1000;
    row.fatal_pm = [0; 4];
    row.disability_pm = 1000;
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.women.children = 3;
    place.pops[0].cells.women.marked_children = 1;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 3;
    let cell = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Child);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(0, 2, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(2, vec![vec![1, 1, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let mut named = population::Population::default();
    named.women.children = 1;
    place_disease::apply(&rules, &mut place, &[named], 1, &[1000], &BTreeMap::new()).unwrap();
    assert_eq!(
        (
            place.pops[0].cells.women.children,
            place.pops[0].cells.women.marked_children
        ),
        (3, 2)
    );
    let disease = &place.pops[0].disease_state.diseases["smallpox"].cells[cell];
    assert_eq!((disease.infected, disease.immune), (0, 2));
}
#[test]
fn two_diseases_cannot_disable_the_same_person_twice() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules
        .diseases
        .disease
        .retain(|row| row.id == "smallpox" || row.id == "measles");
    for row in &mut rules.diseases.disease {
        row.duration_days_milli = 1000;
        row.fatal_pm = [0; 4];
        row.disability_pm = 1000;
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let disabled = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Disabled);
    for id in ["smallpox", "measles"] {
        let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
        cells[adult] = disease::DiseaseCell::new(0, 1, 0);
        place.pops[0].disease_state.diseases.insert(
            id.into(),
            disease::DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
    }
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[adult] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    place_disease::apply(
        &rules,
        &mut place,
        &[population::Population::default()],
        1,
        &[1000],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!((place.pops[0].workers, place.pops[0].dependents), (0, 1));
    let first = &place.pops[0].disease_state.diseases["smallpox"].cells[disabled];
    let second = &place.pops[0].disease_state.diseases["measles"].cells[disabled];
    assert_eq!((first.infected, first.immune), (0, 1));
    assert_eq!((second.infected, second.immune), (1, 0));
}

#[test]
fn disease_imports_use_distance_sea_access_and_one_link_per_pair() {
    use num_rational::BigRational;
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules
        .diseases
        .disease
        .retain(|row| matches!(row.id.as_str(), "smallpox" | "influenza" | "pneumonia"));
    let mut first = place(&rules, 1);
    first.id = "a".into();
    let mut state = state_of(first.clone());
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    for (id, infected) in [("b", 100), ("c", 200), ("d", 300)] {
        let mut other = first.clone();
        other.id = id.into();
        for disease in ["smallpox", "influenza", "pneumonia"] {
            let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
            cells[cell] = disease::DiseaseCell::new(0, infected, 0);
            other.pops[0].disease_state.diseases.insert(
                disease.into(),
                disease::DiseaseTrack {
                    introduction_ppm: 0,
                    cells,
                },
            );
        }
        state.places.push(other);
    }
    let neighbours = vec![
        NearbyPlace {
            id: "b".into(),
            distance_m: 30_001,
        },
        NearbyPlace {
            id: "b".into(),
            distance_m: 30_000,
        },
        NearbyPlace {
            id: "c".into(),
            distance_m: 250_000,
        },
        NearbyPlace {
            id: "d".into(),
            distance_m: 200_001,
        },
    ];
    let seas = vec![
        NearbyPlace {
            id: "b".into(),
            distance_m: 20_000,
        },
        NearbyPlace {
            id: "c".into(),
            distance_m: 200_000,
        },
        NearbyPlace {
            id: "d".into(),
            distance_m: 200_001,
        },
    ];
    let mut land: BTreeMap<_, _> = ["a", "b", "c", "d"]
        .into_iter()
        .map(|id| {
            (
                id.to_owned(),
                LandCounts {
                    sea: 1,
                    ..LandCounts::default()
                },
            )
        })
        .collect();
    let imports = place_disease::imports(&rules, &state, "a", &neighbours, &seas, &land).unwrap();
    assert_eq!(imports["smallpox"], BigRational::new(3.into(), 2.into()));
    assert_eq!(imports["influenza"], BigRational::from_integer(2.into()));
    assert_eq!(imports["pneumonia"], BigRational::from_integer(0.into()));
    land.get_mut("a").unwrap().sea = 0;
    let inland = place_disease::imports(&rules, &state, "a", &neighbours, &seas, &land).unwrap();
    assert_eq!(inland["smallpox"], BigRational::new(1.into(), 2.into()));
}

#[test]
fn seeded_reintroduction_uses_live_susceptibles_and_counts_for_introduction() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules.diseases.disease.retain(|row| row.id == "influenza");
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 3;
    place.pops[0].cells.women.adults = 7;
    place.pops[0].workers = 10;
    place.pops[0].dependents = 0;
    let man = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let woman = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[man] = disease::DiseaseCell::new(3, 0, 0);
    cells[woman] = disease::DiseaseCell::new(7, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "influenza".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    let when = GameTime::from_date(at(2, 12)).unwrap();
    let name = format!("disease.reintroduction:{}:influenza", place.id);
    let seed = (0..10_000)
        .find(|seed| ck_sim::Stream::new(*seed, &name, when).below(730).unwrap() == 0)
        .unwrap();
    let mut stream = ck_sim::Stream::new(seed, &name, when);
    assert_eq!(stream.below(730).unwrap(), 0);
    let chosen = if stream.below(10).unwrap() < 3 {
        man
    } else {
        woman
    };
    let original = place.clone();
    let options = place_disease::Reintroduction {
        seed,
        when,
        sea_access: false,
    };
    let plans = place_disease::apply_with_reintroduction(
        &rules,
        &mut place,
        &[population::Population::default()],
        1,
        &[1000],
        &BTreeMap::new(),
        &options,
    )
    .unwrap();
    let track = &place.pops[0].disease_state.diseases["influenza"];
    assert_eq!(track.cells[chosen].infected, 1);
    assert_eq!(track.introduction_ppm, 200_000);
    assert!(
        plans
            .iter()
            .all(|plan| plan.deaths == num_rational::BigRational::from_integer(0.into()))
    );
    let mut replay = original;
    place_disease::apply_with_reintroduction(
        &rules,
        &mut replay,
        &[population::Population::default()],
        1,
        &[1000],
        &BTreeMap::new(),
        &options,
    )
    .unwrap();
    assert_eq!(replay, place);
}

#[test]
fn plague_reintroduction_requires_sea_and_selects_the_largest_susceptible_pop() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules
        .diseases
        .disease
        .retain(|row| row.id.starts_with("plague_"));
    rules.diseases.disease[0].reintroduction_years = 1;
    let mut place = place(&rules, 2);
    let man = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let woman = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Adult);
    for pop in &mut place.pops {
        pop.cells = population::Population::default();
        pop.workers = 0;
        pop.dependents = 0;
    }
    place.pops[0].cells.men.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].disease_state.plague[man] = disease::PlagueCell::new(1, 0, 0, 0);
    place.pops[1].cells.women.adults = 3;
    place.pops[1].workers = 3;
    place.pops[1].disease_state.plague[woman] = disease::PlagueCell::new(3, 0, 0, 0);
    let when = GameTime::from_date(at(2, 12)).unwrap();
    let name = format!("disease.reintroduction:{}:plague_bubonic", place.id);
    let seed = (0..10_000)
        .find(|seed| ck_sim::Stream::new(*seed, &name, when).below(365).unwrap() == 0)
        .unwrap();
    let named = [
        population::Population::default(),
        population::Population::default(),
    ];
    let mut inland = place.clone();
    let options = place_disease::Reintroduction {
        seed,
        when,
        sea_access: false,
    };
    place_disease::apply_with_reintroduction(
        &rules,
        &mut inland,
        &named,
        1,
        &[1000, 1000],
        &BTreeMap::new(),
        &options,
    )
    .unwrap();
    assert_eq!(inland.pops[1].disease_state.plague[woman].bubonic, 0);
    let options = place_disease::Reintroduction {
        sea_access: true,
        ..options
    };
    place_disease::apply_with_reintroduction(
        &rules,
        &mut place,
        &named,
        1,
        &[1000, 1000],
        &BTreeMap::new(),
        &options,
    )
    .unwrap();
    assert_eq!(place.pops[0].disease_state.plague[man].bubonic, 0);
    assert_eq!(place.pops[1].disease_state.plague[woman].bubonic, 1);
    assert_eq!(place.pops[1].disease_state.plague[woman].pneumonic, 0);
    assert_eq!(
        place.pops[1].disease_state.plague_introduction_ppm[0],
        666_667
    );
    inland.pops[0].cells.men.adults = 3;
    inland.pops[0].workers = 3;
    inland.pops[0].disease_state.plague[man] = disease::PlagueCell::new(3, 0, 0, 0);
    place_disease::apply_with_reintroduction(
        &rules,
        &mut inland,
        &named,
        1,
        &[1000, 1000],
        &BTreeMap::new(),
        &options,
    )
    .unwrap();
    assert_eq!(inland.pops[0].disease_state.plague[man].bubonic, 1);
    assert_eq!(inland.pops[1].disease_state.plague[woman].bubonic, 0);
}
#[test]
fn daily_disease_world_freezes_import_pressure_before_any_place_changes() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
    rules.diseases.disease.retain(|row| row.id == "influenza");
    let row = &mut rules.diseases.disease[0];
    row.reintroduction_years = 0;
    row.duration_days_milli = 1000;
    row.r0_milli = 100_000;
    row.fatal_pm = [0; 4];
    let mut a = place(&rules, 1);
    a.id = "a".into();
    let mut b = place(&rules, 1);
    b.id = "b".into();
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    for (place, people, susceptible, infected) in [(&mut a, 1, 0, 1), (&mut b, 100, 100, 0)] {
        place.pops[0].cells = population::Population::default();
        place.pops[0].cells.men.adults = people;
        place.pops[0].workers = people;
        place.pops[0].dependents = 0;
        let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
        cells[cell] = disease::DiseaseCell::new(susceptible, infected, 0);
        place.pops[0].disease_state.diseases.insert(
            "influenza".into(),
            disease::DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
    }
    let mut state = state_of(a);
    state.places.push(b);
    let named = ["a", "b"]
        .into_iter()
        .map(|id| (id.to_owned(), vec![population::Population::default()]))
        .collect();
    let crowding = ["a", "b"]
        .into_iter()
        .map(|id| (id.to_owned(), vec![1000]))
        .collect();
    let neighbours = BTreeMap::from([
        (
            "a".into(),
            vec![NearbyPlace {
                id: "b".into(),
                distance_m: 1000,
            }],
        ),
        (
            "b".into(),
            vec![NearbyPlace {
                id: "a".into(),
                distance_m: 1000,
            }],
        ),
    ]);
    let land = BTreeMap::new();
    let options = place_disease::WorldInputs {
        named: &named,
        crowding_pm: &crowding,
        neighbours: &neighbours,
        sea_neighbours: &neighbours,
        land: &land,
        seed: 42,
        when: GameTime::from_date(at(2, 12)).unwrap(),
        month: 1,
    };
    let incomplete = BTreeMap::from([("a".to_owned(), vec![1000])]);
    let invalid = place_disease::WorldInputs {
        crowding_pm: &incomplete,
        ..options
    };
    let before = state.clone();
    assert!(place_disease::apply_world(&rules, &mut state, &invalid).is_err());
    assert_eq!(state, before);
    let options = place_disease::WorldInputs {
        crowding_pm: &crowding,
        ..invalid
    };
    place_disease::apply_world(&rules, &mut state, &options).unwrap();
    assert_eq!(
        state.places[0].pops[0].disease_state.diseases["influenza"].cells[cell].infected,
        0
    );
    assert_eq!(
        state.places[1].pops[0].disease_state.diseases["influenza"].cells[cell].infected,
        3
    );
}

#[test]
fn noon_death_plans_use_live_home_pools_and_snapshot_disease_deaths() {
    use num_rational::BigRational;
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.causes = deaths::Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.elders = 10;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 10;
    let cell = deaths::DeathPlans::index(Sex::Man, Stage::Elder);
    let mut named = Population::default();
    named.men.elders = 1;
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(6, 3, 0);
    place.pops[0].disease_state.diseases.insert(
        "pneumonia".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(8, 1, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(9, vec![vec![7, 0, 0, 2]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let index = |id: &str| rules.causes.cause.iter().position(|c| c.id == id).unwrap();
    let eligible =
        place_death_plan::eligible_counts(&rules, &place, 0, &named, Sex::Man, Stage::Elder)
            .unwrap();
    assert_eq!(eligible[index("age")], 9);
    assert_eq!(eligible[index("pneumonia")], 3);
    assert_eq!(eligible[index("plague_bubonic")], 1);
    assert_eq!(eligible[index("phenylketonuria")], 2);
    let zero = BigRational::from_integer(0.into());
    let disease = place_disease::CellPlan {
        pop: 0,
        cell,
        disease: "pneumonia".into(),
        flows: disease::DailyFlows {
            infections: zero.clone(),
            recoveries: zero.clone(),
            waning: zero.clone(),
            immunity: false,
        },
        deaths: BigRational::from_integer(2.into()),
    };
    place_death_plan::plan(&rules, &mut place, &[named.clone()], &[disease]).unwrap();
    let before = place.clone();
    assert!(place_death_plan::plan(&rules, &mut place, &[named.clone()], &[]).is_err());
    assert_eq!(place, before);
    for plan in place.pops[0].death_plans.cells.iter_mut().flatten() {
        for _ in 0..24 {
            assert!(plan.hour(&rules.causes, index("cold"), &zero));
        }
    }
    let plan = place.pops[0].death_plans.cells[cell].as_mut().unwrap();
    let allowed: Vec<_> = eligible.iter().map(|n| *n > 0).collect();
    assert_eq!(plan.take(&rules.causes, &allowed), Some(index("pneumonia")));
    place_death_plan::plan(&rules, &mut place, &[named], &[]).unwrap();
}

#[test]
fn hourly_deaths_take_the_live_infected_pool_and_count_once() {
    use num_rational::BigRational;
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.causes = deaths::Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(1, 1, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut members =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    members[cell] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], members).unwrap());
    let named = Population::default();
    let zero = BigRational::from_integer(0.into());
    let disease = place_disease::CellPlan {
        pop: 0,
        cell,
        disease: "smallpox".into(),
        flows: disease::DailyFlows {
            infections: zero.clone(),
            recoveries: zero.clone(),
            waning: zero.clone(),
            immunity: true,
        },
        deaths: BigRational::from_integer(1.into()),
    };
    place_death_plan::plan(&rules, &mut place, std::slice::from_ref(&named), &[disease]).unwrap();
    let cold = [std::array::from_fn(|_| zero.clone())];
    for _ in 0..24 {
        place_death_plan::hour(&rules, &mut place, std::slice::from_ref(&named), &cold).unwrap();
    }
    assert_eq!(place.pops[0].cells.men.adults, 1);
    assert_eq!(
        place.pops[0].disease_state.diseases["smallpox"].cells[cell].infected,
        0
    );
    assert_eq!(place.pops[0].demography.current.deaths["smallpox"].men, 1);
    assert_eq!(place.pops[0].counters.current.deaths, 1);
    assert_eq!(place.counters.current.deaths, 1);
    let before = place.clone();
    assert!(place_death_plan::hour(&rules, &mut place, &[named], &cold).is_err());
    assert_eq!(place, before);
}
#[test]
fn opening_cold_hour_preserves_first_morning_and_cover() {
    use population::Population;
    let mut rules = herd_rules();
    rules.causes = deaths::Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
    let mut cold = place(&rules, 1);
    cold.pops[0].cells = Population::default();
    cold.pops[0].cells.men.elders = 1;
    cold.pops[0].workers = 0;
    cold.pops[0].dependents = 1;
    cold.pops[0].disease_state.plague[8] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut warm = cold.clone();
    warm.pops[0].cold_state.cover_pm = 1000;
    place_death_plan::opening(&rules, &mut cold, 0).unwrap();
    place_death_plan::opening(&rules, &mut warm, 0).unwrap();
    let named = [Population::default()];
    for _ in 0..12 {
        place_death_plan::hour_at_temperature(&rules, &mut cold, &named, -100).unwrap();
        place_death_plan::hour_at_temperature(&rules, &mut warm, &named, -100).unwrap();
    }
    assert!(cold.pops[0].cold_state.cold_day > warm.pops[0].cold_state.cold_day);
    assert!(warm.pops[0].cold_state.cold_day > num_rational::BigRational::from_integer(0.into()));
    place_death_plan::plan(&rules, &mut cold, &named, &[]).unwrap();
    place_death_plan::plan(&rules, &mut warm, &named, &[]).unwrap();
}

fn due_delivery_fixture() -> (Rules, PlaceState, population::Population, usize) {
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.genetics = Genetics::default();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.women.adults = 2;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
    let mut tracks = std::array::from_fn(|_| disease::DiseaseCell::default());
    tracks[cell] = disease::DiseaseCell::new(1, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: tracks,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut members =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    members[cell] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], members).unwrap());
    let mut named = Population::default();
    named.women.adults = 1;
    place.pops[0].delivery_plan.plan_day(24_000_000);
    (rules, place, named, cell)
}

#[test]
fn a_delivery_at_negative_population_weight_uses_the_lowest_hunger_band() {
    let (rules, mut at_zero, named, cell) = due_delivery_fixture();
    let mut below_zero = at_zero.clone();
    at_zero.pops[0].cell_weights.cells[cell] = weight::Weight::new(0);
    below_zero.pops[0].cell_weights.cells[cell] = weight::Weight::new(-1);

    place_deliveries::hour(&rules, &mut at_zero, std::slice::from_ref(&named)).unwrap();
    place_deliveries::hour(&rules, &mut below_zero, &[named]).unwrap();
    assert_eq!(at_zero.pops[0].demography.current.births.women, 1);
    assert_eq!(below_zero.pops[0].demography, at_zero.pops[0].demography);
    assert_eq!(
        below_zero.pops[0].delivery_plan,
        at_zero.pops[0].delivery_plan
    );
    assert_eq!(below_zero.pops[0].cell_weights.cells[cell].value(), -1);
}

#[test]
fn hourly_deliveries_exclude_named_mothers_and_commit_live_babies() {
    use population::{Sex, Stage};
    let (rules, mut place, mut named, cell) = due_delivery_fixture();
    assert!(rules.genetics.is_empty());
    assert!(births::commit_newborn(
        &mut place.clone(),
        0,
        Sex::Woman,
        false,
        &std::collections::BTreeSet::new()
    ));
    place_deliveries::hour(&rules, &mut place, std::slice::from_ref(&named)).unwrap();
    assert_eq!(place.pops[0].cells.women.infants, 1);
    assert_eq!(place.pops[0].dependents, 1);
    assert_eq!(place.pops[0].demography.current.births.women, 1);
    assert_eq!(place.pops[0].counters.current.births, 1);
    assert_eq!(place.counters.current.births, 1);
    let infant = deaths::DeathPlans::index(Sex::Woman, Stage::Infant);
    assert_eq!(
        place.pops[0].disease_state.diseases["smallpox"].cells[infant].susceptible,
        1
    );
    let mut genetic = place.clone();
    let real_rules = herd_rules();
    genetic.pops[0].genetics = real_rules.genetics.seed_pop("ulaid").unwrap();
    let conditions = genetic.pops[0].condition_states.as_mut().unwrap();
    for id in [
        "bleeder",
        "cystic_fibrosis",
        "g6pd_deficiency",
        "haemochromatosis",
        "sickle_cell",
        "thalassaemia",
    ] {
        let counts = std::array::from_fn(|i| {
            let people = u64::from(i == cell || i == infant);
            if id == "haemochromatosis" {
                vec![people, 0, 0]
            } else {
                vec![people, 0]
            }
        });
        assert!(conditions.insert_condition(id.into(), counts));
    }
    place_deliveries::hour(&real_rules, &mut genetic, std::slice::from_ref(&named)).unwrap();
    assert_eq!(genetic.pops[0].cells.men.infants, 1);
    let before = place.clone();
    assert!(place_deliveries::hour(&rules, &mut place, &[]).is_err());
    assert_eq!(place, before);
    let mut none = before;
    named.women.adults = 2;
    none.pops[0]
        .disease_state
        .diseases
        .get_mut("smallpox")
        .unwrap()
        .cells[cell] = disease::DiseaseCell::default();
    none.pops[0].disease_state.plague[cell] = disease::PlagueCell::default();
    let mut members =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    members[infant] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    none.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], members).unwrap());
    place_deliveries::hour(&rules, &mut none, &[named]).unwrap();
    assert_eq!(none.pops[0].dependents, 1);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The roster fixture checks both outcomes and away workers."
)]
fn hourly_work_accidents_select_distinct_rostered_workers() {
    use population::{Population, Sex, Stage};
    let mut rules = demography_fixture_rules();
    rules.causes = deaths::Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
    for row in &mut rules.causes.work_risk {
        if row.job == "peasant_labour" {
            row.death_ppm_year = [u32::MAX; 2];
            row.injury_ppm_year = [0; 2];
        }
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(2, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut members =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    members[cell] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], members).unwrap());
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let employment = Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 2)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 2, women: 0 })]),
    };
    place.buildings[building].employment[0] = employment.clone();
    place.pops[0].employment[building] = employment;
    let named = [Population::default()];
    let at = |hour| {
        GameTime::from_date(Date {
            year: 768,
            month: 1,
            day: 1,
            hour,
        })
        .unwrap()
    };
    let mut night = place.clone();
    place_accidents::hour(&rules, &mut night, &named, 42, at(5)).unwrap();
    assert_eq!(night, place);
    let mut away = place.clone();
    away.pops[0]
        .disease_state
        .diseases
        .get_mut("smallpox")
        .unwrap()
        .cells[cell] = disease::DiseaseCell::new(1, 0, 0);
    away.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut home =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    home[cell] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    away.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], home).unwrap());
    away.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![],
            rows: vec![away::AwayRow {
                building: Some(u32::try_from(building).unwrap()),
                job: Some("peasant_labour".into()),
                sex: Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    place_accidents::hour(&rules, &mut away, &named, 42, at(6)).unwrap();
    assert_eq!(away.pops[0].cells.men.adults, 1);
    assert_eq!(away.trade.jobs[0].hands.as_ref().unwrap().count, 1);
    assert_eq!(away.buildings[building].employment[0].workers, 1);
    let mut repeat = place.clone();
    place_accidents::hour(&rules, &mut repeat, &named, 42, at(6)).unwrap();
    let mut killed = place.clone();
    place_accidents::hour(&rules, &mut killed, &named, 42, at(6)).unwrap();
    assert_eq!(killed, repeat);
    let deaths = 2 - killed.pops[0].cells.men.adults;
    assert!((1..=2).contains(&deaths));
    assert_eq!(killed.pops[0].demography.current.deaths["work"].men, deaths);
    assert_eq!(killed.pops[0].counters.current.deaths, deaths);
    assert_eq!(killed.buildings[building].employment[0].workers, 2 - deaths);
    let mut keeper = place.clone();
    keeper.buildings[building].employment[0] = Employment::default();
    keeper.pops[0].employment[building] = Employment::default();
    let storehouse = add_building(&rules, &mut keeper, "storehouse", 1);
    let keepers = Employment {
        workers: 2,
        jobs: BTreeMap::from([("keepers".into(), 2)]),
        sex_jobs: BTreeMap::from([("keepers".into(), SexCounts { men: 2, women: 0 })]),
    };
    keeper.buildings[storehouse].employment[0] = keepers.clone();
    keeper.pops[0].employment[storehouse] = keepers;
    for row in &mut rules.causes.work_risk {
        if row.job == "keepers" {
            row.death_ppm_year = [u32::MAX; 2];
            row.injury_ppm_year = [0; 2];
        }
    }
    place_accidents::hour(&rules, &mut keeper, &named, 42, at(6)).unwrap();
    assert!(keeper.pops[0].cells.men.adults < 2);
    assert_eq!(
        keeper.buildings[storehouse].employment[0].workers,
        keeper.pops[0].cells.men.adults
    );
    for row in &mut rules.causes.work_risk {
        if row.job == "peasant_labour" {
            row.injury_ppm_year = [u32::MAX; 2];
            row.death_ppm_year = [0; 2];
        }
    }
    place_accidents::hour(&rules, &mut place, &named, 42, at(6)).unwrap();
    assert_eq!(place.pops[0].cells.men.disabled, deaths);
    assert_eq!(place.pops[0].cells.men.adults, 2 - deaths);
    assert_eq!(place.buildings[building].employment[0].workers, 2 - deaths);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The shared fixture exercises target, caps and untargeted turns."
)]
fn monthly_target_hiring_keeps_blocked_carry_and_excludes_named_people() {
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 3;
    place.pops[0].cells.women.adults = 4;
    place.pops[0].workers = 7;
    place.pops[0].dependents = 0;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut job = building_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap()
        .job;
    job.sex_target = Some(SexShares {
        women: 600,
        men: 400,
    });
    let mut named = population::Population::default();
    named.men.adults = 1;
    let mut capped = place.clone();
    let mut restricted = job.clone();
    restricted.sex_max = Some(SexShares {
        women: 200,
        men: 1000,
    });
    let count = place_hiring::unemployed_turn(
        &rules,
        &mut capped,
        std::slice::from_ref(&named),
        building,
        &restricted,
        10,
        10,
        1,
        &[true],
    )
    .unwrap();
    assert_eq!(count, 4);
    let count = place_hiring::unemployed_turn(
        &rules,
        &mut capped,
        std::slice::from_ref(&named),
        building,
        &restricted,
        10,
        6,
        2,
        &[true],
    )
    .unwrap();
    assert_eq!(count, 0);
    let mut only_men = place.clone();
    let mut capped_untargeted = job.clone();
    capped_untargeted.sex_target = None;
    capped_untargeted.sex_max = Some(SexShares {
        women: 0,
        men: 1000,
    });
    assert_eq!(
        place_hiring::unemployed_turn(
            &rules,
            &mut only_men,
            std::slice::from_ref(&named),
            building,
            &capped_untargeted,
            10,
            2,
            2,
            &[true]
        )
        .unwrap(),
        2
    );
    assert_eq!(
        only_men.buildings[building].hire_carries["peasant_labour"],
        population::HireCarry::default()
    );
    let mut proportional = place.clone();
    let mut untargeted = job.clone();
    untargeted.sex_target = None;
    let count = place_hiring::unemployed_turn(
        &rules,
        &mut proportional,
        std::slice::from_ref(&named),
        building,
        &untargeted,
        10,
        3,
        2,
        &[true],
    )
    .unwrap();
    assert_eq!(count, 3);
    let split = &proportional.buildings[building].employment[0].sex_jobs["peasant_labour"];
    assert_eq!((split.men, split.women), (1, 2));
    let count = place_hiring::unemployed_turn(
        &rules,
        &mut place,
        std::slice::from_ref(&named),
        building,
        &job,
        10,
        10,
        1,
        &[true],
    )
    .unwrap();
    assert_eq!(count, 5);
    let staff = &place.buildings[building].employment[0].sex_jobs["peasant_labour"];
    assert_eq!((staff.men, staff.women), (2, 3));
    let carry = place.buildings[building].hire_carries["peasant_labour"].clone();
    let count = place_hiring::unemployed_turn(
        &rules,
        &mut place,
        std::slice::from_ref(&named),
        building,
        &job,
        10,
        5,
        2,
        &[true],
    )
    .unwrap();
    assert_eq!(count, 1);
    let staff = &place.buildings[building].employment[0].sex_jobs["peasant_labour"];
    assert_eq!((staff.men, staff.women), (2, 4));
    assert_eq!(
        place.buildings[building].hire_carries["peasant_labour"],
        carry
    );
    let before = place.clone();
    assert!(
        place_hiring::unemployed_turn(&rules, &mut place, &[], building, &job, 10, 1, 2, &[true])
            .is_err()
    );
    assert_eq!(place, before);
}

#[test]
fn unemployed_hiring_respects_job_pop_type_order() {
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.cells = population::Population::default();
        pop.cells.men.adults = 1;
        pop.workers = 1;
        pop.dependents = 0;
    }
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut job = building_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap()
        .job;
    job.pop_types = vec![place.pops[1].kind.clone(), place.pops[0].kind.clone()];
    job.sex_target = Some(SexShares {
        women: 0,
        men: 1000,
    });
    let named = [
        population::Population::default(),
        population::Population::default(),
    ];
    assert_eq!(
        place_hiring::unemployed_turn(
            &rules,
            &mut place,
            &named,
            building,
            &job,
            10,
            1,
            1,
            &[true, true]
        )
        .unwrap(),
        1
    );
    assert_eq!(place.buildings[building].employment[0].workers, 0);
    assert_eq!(place.buildings[building].employment[1].workers, 1);
}

#[test]
fn monthly_hiring_calls_a_sex_across_all_sources_then_uses_source_order() {
    let mut carry = population::HireCarry::default();
    let mut sources = [
        SexCounts { men: 1, women: 0 },
        SexCounts { men: 0, women: 1 },
        SexCounts { men: 0, women: 3 },
    ];
    let room = SexCounts { men: 10, women: 10 };
    let first = place_hiring::choose(&carry, None, 2, &sources, &room).unwrap();
    assert_eq!(
        (first.sex, first.source, first.women_share),
        (population::Sex::Man, 0, 800)
    );
    assert!(carry.hired(first.women_share, first.sex));
    sources[0].men -= 1;
    let second = place_hiring::choose(&carry, None, 2, &sources, &room).unwrap();
    assert_eq!(
        (second.sex, second.source, second.women_share),
        (population::Sex::Woman, 1, 1000)
    );
    assert!(carry.hired(second.women_share, second.sex));
}

#[test]
fn a_remaining_sex_capacity_slot_allows_the_entire_eligible_pool_into_the_share() {
    let carry = population::HireCarry::default();
    let sources = [
        SexCounts { men: 1, women: 100 },
        SexCounts::default(),
        SexCounts::default(),
    ];
    let room = SexCounts { men: 1, women: 1 };
    let choice = place_hiring::choose(&carry, None, 2, &sources, &room).unwrap();
    assert_eq!(choice.women_share, 990);
    let no_women_room = SexCounts { men: 1, women: 0 };
    let choice = place_hiring::choose(&carry, None, 2, &sources, &no_women_room).unwrap();
    assert_eq!((choice.sex, choice.women_share), (population::Sex::Man, 0));
}

#[test]
fn pass_two_protects_each_target_share_and_allows_fallback_surplus() {
    let target = SexShares {
        women: 600,
        men: 400,
    };
    assert_eq!(
        place_hiring::quitter_surplus(Some(&target), population::Sex::Woman, 10, 6, 2),
        Some(0)
    );
    assert_eq!(
        place_hiring::quitter_surplus(Some(&target), population::Sex::Woman, 10, 8, 2),
        Some(2)
    );
    assert_eq!(
        place_hiring::quitter_surplus(Some(&target), population::Sex::Man, 10, 5, 2),
        Some(1)
    );
    assert_eq!(
        place_hiring::quitter_surplus(Some(&target), population::Sex::Man, 10, 5, 1),
        Some(5)
    );
    let fishermen = SexShares {
        women: 100,
        men: 900,
    };
    assert_eq!(
        place_hiring::quitter_surplus(Some(&fishermen), population::Sex::Woman, 5, 1, 2),
        Some(0)
    );
    assert_eq!(
        place_hiring::quitter_surplus(Some(&fishermen), population::Sex::Man, 5, 5, 2),
        Some(0)
    );
    let dairy = SexShares {
        women: 1000,
        men: 0,
    };
    assert_eq!(
        place_hiring::quitter_surplus(Some(&dairy), population::Sex::Man, 5, 1, 2),
        Some(1)
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness checks every transferred membership in the same move."
)]
fn moving_one_person_transfers_mark_and_all_memberships() {
    use population::{Population, Sex, Stage};
    let rules = herd_rules();
    let place = place(&rules, 2);
    let mut source = place.pops[0].clone();
    let mut destination = place.pops[1].clone();
    source.cells = Population::default();
    source.cells.women.children = 2;
    source.cells.women.marked_children = 1;
    source.workers = 0;
    source.dependents = 2;
    destination.cells = Population::default();
    destination.workers = 0;
    destination.dependents = 0;
    let cell = deaths::DeathPlans::index(Sex::Woman, Stage::Child);
    source.consumption.nutrients[cell].values[0] =
        num_rational::BigRational::from_integer(320.into());
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[cell] = disease::DiseaseCell::new(0, 1, 0);
    source.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 200_000,
            cells: disease_cells,
        },
    );
    source.disease_state.plague[cell] = disease::PlagueCell::new(0, 1, 0, 0);
    destination.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 800_000,
            cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
        },
    );
    let mut cells = std::array::from_fn(|_| {
        population::Memberships::new(0, vec![vec![0; 4], vec![0; 2]]).unwrap()
    });
    cells[cell] = population::Memberships::new(1, vec![vec![0, 0, 1, 0], vec![0, 1]]).unwrap();
    let ids = vec!["pku_mark".into(), "smoke_lung".into()];
    source.condition_states = Some(conditions::ConditionStates::new(ids.clone(), cells).unwrap());
    let cells = std::array::from_fn(|_| {
        population::Memberships::new(0, vec![vec![0; 4], vec![0; 2]]).unwrap()
    });
    destination.condition_states = Some(conditions::ConditionStates::new(ids, cells).unwrap());
    let mut new_source = source.clone();
    let mut new_destination = destination.clone();
    new_destination.condition_states = None;
    new_destination.disease_state = disease::DiseaseStates::default();
    assert!(population_transfer::move_one(
        &mut new_source,
        &mut new_destination,
        Sex::Woman,
        Stage::Child
    ));
    assert_eq!(
        new_destination.disease_state.diseases["smallpox"].cells[cell].infected,
        1
    );
    assert_eq!(
        new_destination
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .people(),
        1
    );
    assert!(population_transfer::move_one(
        &mut source,
        &mut destination,
        Sex::Woman,
        Stage::Child
    ));
    assert_eq!(source.cells.women.children, 1);
    assert_eq!(source.cells.women.marked_children, 0);
    assert_eq!(destination.cells.women.children, 1);
    assert_eq!(destination.cells.women.marked_children, 1);
    assert_eq!(
        destination.consumption.nutrients[cell].values[0],
        num_rational::BigRational::from_integer(320.into())
    );
    assert_eq!(
        destination.disease_state.diseases["smallpox"].cells[cell].infected,
        1
    );
    assert_eq!(destination.disease_state.plague[cell].bubonic, 1);
    assert_eq!(
        destination
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .states()
            .collect::<Vec<_>>(),
        vec![&[0, 0, 1, 0][..], &[0, 1][..]]
    );
    let before = (source.clone(), destination.clone());
    assert!(!population_transfer::move_one(
        &mut source,
        &mut destination,
        Sex::Woman,
        Stage::Child
    ));
    assert_eq!((source, destination), before);
}

#[test]
fn arriving_group_blends_introduction_clothing_and_population_traits_once() {
    let rules = herd_rules();
    let place = place(&rules, 2);
    let mut source = place.pops[0].clone();
    let mut destination = place.pops[1].clone();
    source.genetics = rules.genetics.seed_pop("ulaid").unwrap();
    destination.genetics = source.genetics.clone();
    source.genetics.mean[0] = 200;
    destination.genetics.mean[0] = 100;
    source.literacy_pm = 200;
    destination.literacy_pm = 1000;
    source.consumption.necessities_pm = 200;
    destination.consumption.necessities_pm = 1000;
    source.consumption.satisfaction = -40;
    destination.consumption.satisfaction = 40;
    source.clothing_state.condition_pm = 200;
    destination.clothing_state.condition_pm = 1000;
    let tracks = || std::array::from_fn(|_| disease::DiseaseCell::default());
    source.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 200_000,
            cells: tracks(),
        },
    );
    destination.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 800_000,
            cells: tracks(),
        },
    );
    source.disease_state.plague_introduction_ppm = [100_000, 200_000];
    destination.disease_state.plague_introduction_ppm = [900_000, 800_000];
    source.cold_state.cover_pm = 0;
    destination.cold_state.cover_pm = 1000;
    let old_source = source.clone();
    assert!(population_transfer::blend_arrival(
        &source,
        &mut destination,
        3,
        1
    ));
    assert_eq!(source, old_source);
    assert_eq!(destination.genetics.mean[0], 125);
    assert_eq!(destination.literacy_pm, 800);
    assert_eq!(destination.consumption.necessities_pm, 800);
    assert_eq!(destination.consumption.satisfaction, 20);
    assert_eq!(destination.clothing_state.condition_pm, 800);
    assert_eq!(
        destination.disease_state.diseases["smallpox"].introduction_ppm,
        650_000
    );
    assert_eq!(
        destination.disease_state.plague_introduction_ppm,
        [700_000, 650_000]
    );
    assert_eq!(destination.cold_state.cover_pm, 1000);
    let before = destination.clone();
    let mut invalid = source;
    invalid.disease_state.diseases.clear();
    assert!(!population_transfer::blend_arrival(
        &invalid,
        &mut destination,
        3,
        1
    ));
    assert_eq!(destination, before);
}
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture compares staged and immediate group transfers and rollback."
)]
fn moving_group_blends_once_and_rolls_back_when_a_person_is_unavailable() {
    use population::{Population, Sex, Stage};
    let rules = herd_rules();
    let place = place(&rules, 2);
    let mut source = place.pops[0].clone();
    let mut destination = place.pops[1].clone();
    source.cells = Population::default();
    source.cells.men.adults = 2;
    source.workers = 2;
    source.dependents = 0;
    destination.cells = Population::default();
    destination.cells.men.adults = 1;
    destination.workers = 1;
    destination.dependents = 0;
    let cell = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut from_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    from_cells[cell] = disease::DiseaseCell::new(0, 2, 0);
    source.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: from_cells,
        },
    );
    source.disease_state.plague[cell] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut to_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    to_cells[cell] = disease::DiseaseCell::new(1, 0, 0);
    destination.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 1,
            cells: to_cells,
        },
    );
    destination.disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut from =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    from[cell] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    source.condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], from).unwrap());
    let mut to =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    to[cell] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    destination.condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], to).unwrap());
    source.cell_weights.cells[cell] = weight::Weight::new(0);
    destination.cell_weights.cells[cell] = weight::Weight::new(1);
    let (mut original, mut receiving) = (source.clone(), destination.clone());
    let mut incoming = population_transfer::MembershipStage::new(&receiving);
    assert!(incoming.move_person(&mut original, &mut receiving, Sex::Man, Stage::Adult));
    assert_eq!(receiving.cells.men.adults, 2);
    assert_eq!(
        receiving.disease_state.diseases["smallpox"].cells[cell].infected,
        0
    );
    let mut elsewhere = destination.clone();
    elsewhere.cells = Population::default();
    elsewhere.workers = 0;
    elsewhere.disease_state = disease::DiseaseStates::default();
    elsewhere.condition_states = None;
    let mut outgoing = population_transfer::MembershipStage::new(&elsewhere);
    assert!(outgoing.move_person(&mut receiving, &mut elsewhere, Sex::Man, Stage::Adult));
    assert!(incoming.merge(&mut receiving));
    assert!(outgoing.merge(&mut elsewhere));
    assert_eq!(
        receiving.disease_state.diseases["smallpox"].cells[cell].infected,
        1
    );
    assert_eq!(
        elsewhere.disease_state.diseases["smallpox"].cells[cell].infected,
        0
    );
    assert_eq!(
        elsewhere.disease_state.diseases["smallpox"].cells[cell].susceptible,
        1
    );
    let (mut staged_source, mut staged_destination) = (source.clone(), destination.clone());
    assert!(population_transfer::move_one_unblended(
        &mut staged_source,
        &mut staged_destination,
        Sex::Man,
        Stage::Adult,
    ));
    assert_eq!(staged_destination.cells.men.adults, 2);
    assert_eq!(staged_destination.cell_weights.cells[cell].value(), 1);
    assert_eq!(
        staged_destination.disease_state.diseases["smallpox"].cells[cell].infected,
        1
    );
    assert_eq!(
        staged_destination.disease_state.diseases["smallpox"].introduction_ppm,
        1
    );
    assert!(population_transfer::move_one_unblended(
        &mut staged_source,
        &mut staged_destination,
        Sex::Man,
        Stage::Adult,
    ));
    let mut residents = [0; 10];
    let mut arrivals = [0; 10];
    residents[cell] = 1;
    arrivals[cell] = 2;
    assert!(population_transfer::blend_pair(
        &source,
        &mut staged_destination,
        residents,
        arrivals
    ));
    assert_eq!(staged_destination.cell_weights.cells[cell].value(), 0);
    assert_eq!(
        staged_destination.disease_state.diseases["smallpox"].introduction_ppm,
        0
    );
    let mut counts = [0; 10];
    counts[cell] = 3;
    let before = (source.clone(), destination.clone());
    assert!(!population_transfer::move_group(
        &mut source,
        &mut destination,
        counts
    ));
    assert_eq!((source.clone(), destination.clone()), before);
    counts[cell] = 2;
    assert!(population_transfer::move_group(
        &mut source,
        &mut destination,
        counts
    ));
    assert_eq!(source.cells.men.adults, 0);
    assert_eq!(destination.cells.men.adults, 3);
    assert_eq!(destination.cell_weights.cells[cell].value(), 0);
    assert_eq!(
        destination.disease_state.diseases["smallpox"].cells[cell].infected,
        2
    );
    assert_eq!(
        destination.disease_state.diseases["smallpox"].introduction_ppm,
        0
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The shared fixture checks source protection and a committed move."
)]
fn quitter_pools_keep_targeted_workers_and_count_both_sexes_with_one_leave_slot() {
    use population::{Population, Sex};
    let mut rules = demography_fixture_rules();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    for method in &mut farm.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(SexShares {
                    women: 600,
                    men: 400,
                });
            }
        }
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 5;
    place.pops[0].cells.women.adults = 5;
    place.pops[0].workers = 10;
    place.pops[0].dependents = 0;
    let source = add_building(&rules, &mut place, "farm", 1);
    let destination = add_building(&rules, &mut place, "farm", 1);
    place.buildings[source].method_levels = vec![1, 0, 0, 0];
    place.buildings[destination].method_levels = vec![1, 0, 0, 0];
    place.buildings[source]
        .wage_offers
        .insert("peasant_labour".into(), 1);
    let staff = Employment {
        workers: 10,
        jobs: BTreeMap::from([("peasant_labour".into(), 10)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 5, women: 5 })]),
    };
    place.buildings[source].employment[0] = staff.clone();
    place.pops[0].employment[source] = staff;
    let named = [Population::default()];
    let leave = [1];
    let eligible = [true];
    let input = place_hiring::QuitterInputs {
        named: &named,
        destination_building: destination,
        offer: 100,
        leave: &leave,
        eligible: &eligible,
        pass: 1,
    };
    let first = place_hiring::quitters(&rules, &place, &input).unwrap();
    assert_eq!(first.iter().find(|c| c.sex == Sex::Man).unwrap().count, 5);
    assert_eq!(first.iter().find(|c| c.sex == Sex::Woman).unwrap().count, 5);
    let second = place_hiring::QuitterInputs { pass: 2, ..input };
    let fallback = place_hiring::quitters(&rules, &place, &second).unwrap();
    assert_eq!(fallback.len(), 1);
    assert_eq!((fallback[0].sex, fallback[0].count), (Sex::Man, 5));
    let mut moved = place.clone();
    let mut remaining = 1;
    assert!(
        place_hiring::move_quitter(
            &rules,
            &mut moved,
            &named[0],
            &fallback[0],
            destination,
            "peasant_labour",
            &mut remaining
        )
        .is_ok()
    );
    assert_eq!(remaining, 0);
    assert_eq!(
        moved.buildings[source].employment[0].sex_jobs["peasant_labour"].men,
        4
    );
    assert_eq!(
        moved.buildings[destination].employment[0].sex_jobs["peasant_labour"].men,
        1
    );
    assert_eq!(
        moved.pops[0].employment[source],
        moved.buildings[source].employment[0]
    );
    assert_eq!(
        moved.pops[0].employment[destination],
        moved.buildings[destination].employment[0]
    );
    let before = moved.clone();
    assert!(
        place_hiring::move_quitter(
            &rules,
            &mut moved,
            &named[0],
            &fallback[0],
            destination,
            "peasant_labour",
            &mut remaining
        )
        .is_err()
    );
    assert_eq!(moved, before);
    let zero = [0];
    let blocked = place_hiring::QuitterInputs {
        leave: &zero,
        ..second
    };
    assert!(
        place_hiring::quitters(&rules, &place, &blocked)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn one_target_surplus_counts_eligible_workers_from_each_pop_until_taken() {
    use population::{Population, Sex};
    let mut rules = demography_fixture_rules();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    for method in &mut farm.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(SexShares {
                    women: 600,
                    men: 400,
                });
            }
        }
    }
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.kind = "peasant".into();
    }
    place.pops[0].cells.men.adults = 4;
    place.pops[0].cells.women.adults = 5;
    place.pops[0].workers = 9;
    place.pops[0].dependents = 0;
    place.pops[1].cells.men.adults = 1;
    place.pops[1].workers = 1;
    place.pops[1].dependents = 0;
    let source = add_building(&rules, &mut place, "farm", 1);
    let destination = add_building(&rules, &mut place, "farm", 1);
    place.buildings[source].method_levels = vec![1, 0, 0, 0];
    place.buildings[destination].method_levels = vec![1, 0, 0, 0];
    place.buildings[source]
        .wage_offers
        .insert("peasant_labour".into(), 1);
    for (pop, men, women) in [(0, 4, 5), (1, 1, 0)] {
        let staff = Employment {
            workers: men + women,
            jobs: BTreeMap::from([("peasant_labour".into(), men + women)]),
            sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { women, men })]),
        };
        place.buildings[source].employment[pop] = staff.clone();
        place.pops[pop].employment[source] = staff;
    }
    let named = [Population::default(), Population::default()];
    let leave = [1, 1];
    let eligible = [true, true];
    let input = place_hiring::QuitterInputs {
        named: &named,
        destination_building: destination,
        offer: 100,
        leave: &leave,
        eligible: &eligible,
        pass: 2,
    };
    let available = place_hiring::quitters(&rules, &place, &input).unwrap();
    assert_eq!(
        available
            .iter()
            .map(|entry| (entry.pop, entry.sex, entry.count))
            .collect::<Vec<_>>(),
        vec![(0, Sex::Man, 4), (1, Sex::Man, 1)]
    );
    let mut remaining = 1;
    place_hiring::move_quitter(
        &rules,
        &mut place,
        &named[0],
        &available[0],
        destination,
        "peasant_labour",
        &mut remaining,
    )
    .unwrap();
    assert!(
        place_hiring::quitters(&rules, &place, &input)
            .unwrap()
            .is_empty()
    );
}
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture checks group movement, an unaccompanied mover and rollback."
)]
fn selected_worker_and_household_move_with_memberships_and_job() {
    use population::{EmploymentChoice, Population, Sex, Stage};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.workers = 0;
        pop.dependents = 0;
    }
    place.pops[0].cells.men.adults = 2;
    place.pops[0].cells.men.children = 2;
    place.pops[0].cells.men.marked_children = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 2;
    let oats = good(&rules, "oats");
    place.pops[0].stock[oats] = 8;
    place.pops[1].clothing_state.balance_tenths = 0;
    place.pops[1].consumption.necessities_centi = 0;
    place.pops[0].clothing_state.balance_tenths = 12;
    place.pops[0].consumption.necessities_centi = 20;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(1, 1, 0);
    cells[child] = disease::DiseaseCell::new(2, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 400_000,
            cells,
        },
    );
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(2, 0, 0, 0);
    place.pops[0].disease_state.plague[child] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut conditions =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    conditions[adult] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    conditions[child] = population::Memberships::new(2, vec![vec![1, 0, 1, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], conditions).unwrap());
    let source = add_building(&rules, &mut place, "farm", 1);
    let target = add_building(&rules, &mut place, "farm", 1);
    place.buildings[source].method_levels = vec![1, 0, 0, 0];
    place.buildings[target].method_levels = vec![1, 0, 0, 0];
    let staff = Employment {
        workers: 1,
        jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { women: 0, men: 1 })]),
    };
    place.buildings[source].employment[0] = staff.clone();
    place.pops[0].employment[source] = staff;
    let mut alone = place.clone();
    let unemployed = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Unemployed,
    }];
    let named = Population::default();
    let single = place_movement::LocalMove {
        source_pop: 0,
        destination_pop: 1,
        destination_building: target,
        destination_job: "peasant_labour",
        named: &named,
        primaries: &unemployed,
        alone: true,
    };
    let mut staged = place.clone();
    let mut staged_ledger =
        place_movement::StagedLedger::snapshot_world(&rules, &state_of(place.clone())).unwrap();
    assert_eq!(
        place_movement::move_local_primary_deferred(
            &rules,
            &mut staged,
            0,
            &single,
            &mut staged_ledger
        )
        .unwrap(),
        1
    );
    assert_eq!(staged.pops[0].cells.men.adults, 1);
    assert_eq!(staged.pops[1].cells.men.adults, 1);
    assert_eq!(staged.pops[0].stock[oats], 8);
    assert_eq!(staged.pops[1].stock[oats], 0);
    assert_eq!(staged.pops[0].clothing_state.balance_tenths, 12);
    assert_eq!(staged.pops[1].clothing_state.balance_tenths, 0);
    let mut ledger = place_movement::StagedLedger::default();
    let mut staged_economy = state_of(place.clone());
    ledger
        .begin_source(&rules, &staged_economy, (0, 0))
        .unwrap();
    place_movement::move_local_primary_deferred(
        &rules,
        &mut staged_economy.places[0],
        0,
        &single,
        &mut ledger,
    )
    .unwrap();
    ledger
        .settle(
            &rules,
            &mut staged_economy,
            &[vec![Population::default(); 2]],
        )
        .unwrap();
    assert_eq!(staged_economy.places[0].pops[0].stock[oats], 6);
    assert_eq!(staged_economy.places[0].pops[1].stock[oats], 2);
    assert_eq!(
        staged_economy.places[0].pops[0]
            .clothing_state
            .balance_tenths,
        9
    );
    assert_eq!(
        staged_economy.places[0].pops[1]
            .clothing_state
            .balance_tenths,
        3
    );
    let mut grouped = state_of(place.clone());
    let mut group_ledger = place_movement::StagedLedger::default();
    group_ledger.begin_source(&rules, &grouped, (0, 0)).unwrap();
    let group_single = place_movement::LocalMove {
        alone: false,
        ..single
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut grouped.places[0],
        0,
        &group_single,
        &mut group_ledger,
    )
    .unwrap();
    let employed = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Job {
            building: u32::try_from(source).unwrap(),
            job: "peasant_labour".into(),
        },
    }];
    let employed_request = place_movement::LocalMove {
        primaries: &employed,
        ..group_single
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut grouped.places[0],
        0,
        &employed_request,
        &mut group_ledger,
    )
    .unwrap();
    assert_eq!(
        group_ledger
            .settle(&rules, &mut grouped, &[vec![Population::default(); 2]])
            .unwrap(),
        2
    );
    assert_eq!(grouped.places[0].pops[1].cells.men.adults, 2);
    assert_eq!(grouped.places[0].pops[1].cells.men.children, 2);
    assert_eq!(grouped.places[0].pops[1].stock[oats], 8);
    let mut split = state_of(place.clone());
    let third = ensure_pop(
        &mut split.places[0],
        "labourer",
        "gaelic",
        "christianity",
        &mut split.next_pop_serial,
    )
    .unwrap();
    let mut split_ledger = place_movement::StagedLedger::default();
    split_ledger.begin_source(&rules, &split, (0, 0)).unwrap();
    place_movement::move_local_primary_deferred(
        &rules,
        &mut split.places[0],
        0,
        &group_single,
        &mut split_ledger,
    )
    .unwrap();
    let second_target = place_movement::LocalMove {
        destination_pop: third,
        ..employed_request
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut split.places[0],
        0,
        &second_target,
        &mut split_ledger,
    )
    .unwrap();
    assert_eq!(
        split_ledger
            .settle(&rules, &mut split, &[vec![Population::default(); 3]])
            .unwrap(),
        2
    );
    assert_eq!(split.places[0].pops[1].cells.men.children, 1);
    assert_eq!(split.places[0].pops[third].cells.men.children, 1);
    assert_eq!(split.places[0].pops[1].stock[oats], 4);
    assert_eq!(split.places[0].pops[third].stock[oats], 4);
    assert_eq!(
        place_movement::move_local(&rules, &mut alone, &single).unwrap(),
        1
    );
    assert_eq!(alone.pops[0].cells.men.adults, 1);
    assert_eq!(alone.pops[0].cells.men.children, 2);
    assert_eq!(alone.pops[1].cells.men.adults, 1);
    assert_eq!(alone.pops[1].cells.men.children, 0);
    assert_eq!(alone.buildings[source].employment[0].workers, 1);
    let selected = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Job {
            building: u32::try_from(source).unwrap(),
            job: "peasant_labour".into(),
        },
    }];
    let request = place_movement::LocalMove {
        source_pop: 0,
        destination_pop: 1,
        destination_building: target,
        destination_job: "peasant_labour",
        named: &Population::default(),
        primaries: &selected,
        alone: false,
    };
    let mut restricted_rules = rules.clone();
    let farm = restricted_rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap();
    for method in &mut farm.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_max = Some(SexShares {
                    women: 1000,
                    men: 0,
                });
            }
        }
    }
    let unchanged = place.clone();
    assert!(place_movement::move_local(&restricted_rules, &mut place, &request).is_err());
    assert_eq!(place, unchanged);
    assert_eq!(
        place_movement::move_local(&rules, &mut place, &request).unwrap(),
        3
    );
    assert_eq!(place.pops[0].cells.men.adults, 0);
    assert_eq!(place.pops[1].cells.men.adults, 2);
    assert_eq!(place.pops[1].cells.men.children, 1);
    assert_eq!(place.pops[1].cells.men.marked_children, 0);
    assert_eq!(place.pops[0].cells.men.marked_children, 1);
    assert_eq!(place.pops[0].stock[oats], 2);
    assert_eq!(place.pops[1].stock[oats], 6);
    assert_eq!(place.pops[0].clothing_state.balance_tenths, 3);
    assert_eq!(place.pops[1].clothing_state.balance_tenths, 9);
    assert_eq!(place.pops[0].consumption.necessities_centi, 5);
    assert_eq!(place.pops[1].consumption.necessities_centi, 15);
    assert_eq!(
        place.pops[1].disease_state.diseases["smallpox"].cells[adult].infected,
        1
    );
    assert_eq!(
        place.pops[1].disease_state.diseases["smallpox"].introduction_ppm,
        400_000
    );
    assert_eq!(place.buildings[source].employment[0].workers, 0);
    assert_eq!(
        place.buildings[target].employment[1].sex_jobs["peasant_labour"].men,
        1
    );
    let before = place.clone();
    assert!(place_movement::move_local(&rules, &mut place, &request).is_err());
    assert_eq!(place, before);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture checks pop creation, household state and rollback."
)]
fn remote_household_creates_destination_pop_and_preserves_memberships() {
    use population::{EmploymentChoice, Population, Sex, Stage};
    let rules = demography_fixture_rules();
    let mut source = place(&rules, 1);
    source.id = "source".into();
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 2;
    source.pops[0].cells.men.children = 2;
    source.pops[0].cells.men.marked_children = 1;
    source.pops[0].workers = 2;
    source.pops[0].dependents = 2;
    source.pops[0].clothing_state.balance_tenths = 12;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(1, 1, 0);
    cells[child] = disease::DiseaseCell::new(2, 0, 0);
    source.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 400_000,
            cells,
        },
    );
    source.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(2, 0, 0, 0);
    source.pops[0].disease_state.plague[child] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut states =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    states[adult] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    states[child] = population::Memberships::new(2, vec![vec![1, 0, 1, 0]]).unwrap();
    source.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], states).unwrap());
    let old_building = add_building(&rules, &mut source, "farm", 1);
    source.buildings[old_building].method_levels = vec![1, 0, 0, 0];
    let staff = Employment {
        workers: 1,
        jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { women: 0, men: 1 })]),
    };
    source.buildings[old_building].employment[0] = staff.clone();
    source.pops[0].employment[old_building] = staff;
    let mut destination = place(&rules, 0);
    destination.id = "destination".into();
    let target = add_building(&rules, &mut destination, "farm", 1);
    destination.buildings[target].method_levels = vec![1, 0, 0, 0];
    let mut economy = EconomyState {
        places: vec![source, destination],
        ..EconomyState::default()
    };
    let selected = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Job {
            building: u32::try_from(old_building).unwrap(),
            job: "peasant_labour".into(),
        },
    }];
    let named = Population::default();
    let request = place_movement::RemoteMove {
        source_place: 0,
        source_pop: 0,
        destination_place: 1,
        destination_kind: "peasant",
        destination_building: target,
        destination_job: "peasant_labour",
        named: &named,
        primaries: &selected,
        alone: false,
        degree_hours: 0,
    };
    let mut deferred = economy.clone();
    let mut deferred_ledger =
        place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    assert_eq!(
        place_movement::move_remote_primary_deferred(
            &rules,
            &mut deferred,
            &request,
            &mut deferred_ledger
        )
        .unwrap(),
        (1, 0, true)
    );
    assert_eq!(deferred.places[0].pops[0].cells.men.adults, 1);
    assert_eq!(deferred.places[1].pops[0].cells.men.adults, 1);
    assert_eq!(deferred.places[0].pops[0].clothing_state.balance_tenths, 12);
    assert_eq!(deferred.places[1].pops[0].clothing_state.balance_tenths, 0);
    let mut staged = economy.clone();
    staged.next_pop_serial = 100;
    let source_id = staged.places[0].pops[0].id;
    staged
        .contracts
        .credit
        .insert(source_id, contracts::Credit::new(730).unwrap());
    let mut ledger = place_movement::StagedLedger::default();
    ledger.begin_source(&rules, &staged, (0, 0)).unwrap();
    let alone_request = place_movement::RemoteMove {
        alone: true,
        ..request
    };
    place_movement::move_remote_primary_deferred(&rules, &mut staged, &alone_request, &mut ledger)
        .unwrap();
    ledger
        .settle(
            &rules,
            &mut staged,
            &[vec![Population::default()], vec![Population::default()]],
        )
        .unwrap();
    let destination_id = staged.places[1].pops[0].id;
    assert_eq!(staged.contracts.credit[&source_id].value(), 730);
    assert_eq!(staged.contracts.credit[&destination_id].value(), 730);
    let mut extinct = economy.clone();
    extinct.next_pop_serial = 100;
    let mut creditor = place(&rules, 1);
    creditor.id = "creditor".into();
    creditor.pops[0].id = 999;
    extinct.places.push(creditor);
    let extinct_id = extinct.places[0].pops[0].id;
    extinct
        .contracts
        .credit
        .insert(extinct_id, contracts::Credit::new(730).unwrap());
    extinct
        .contracts
        .credit
        .insert(999, contracts::Credit::new(500).unwrap());
    extinct
        .contracts
        .insert(contracts::Contract {
            kind: "fixture".into(),
            parties: [extinct_id, 999],
            start: 0,
            number: 0,
            schedule: contracts::Schedule::new(at(1, 12), contracts::Period::Monthly, Some(2))
                .unwrap(),
            directions: Vec::new(),
        })
        .unwrap();
    let mut extinct_ledger =
        place_movement::StagedLedger::snapshot_world(&rules, &extinct).unwrap();
    let all_primaries = [
        selected[0].clone(),
        place_movement::Primary {
            sex: Sex::Man,
            employment: EmploymentChoice::Unemployed,
        },
    ];
    let extinct_request = place_movement::RemoteMove {
        primaries: &all_primaries,
        ..request
    };
    place_movement::move_remote_primary_deferred(
        &rules,
        &mut extinct,
        &extinct_request,
        &mut extinct_ledger,
    )
    .unwrap();
    extinct_ledger
        .settle(
            &rules,
            &mut extinct,
            &[
                vec![Population::default()],
                vec![Population::default()],
                vec![Population::default()],
            ],
        )
        .unwrap();
    let successor_id = extinct.places[1].pops[0].id;
    assert!(!extinct.contracts.credit.contains_key(&extinct_id));
    assert_eq!(extinct.contracts.credit[&successor_id].value(), 730);
    assert_eq!(extinct.contracts.records[&1].parties, [successor_id, 999]);
    assert!(extinct.contracts.estates.is_empty());
    assert_eq!(staged.places[1].pops[0].clothing_state.balance_tenths, 3);
    assert_eq!(staged.places[0].pops[0].clothing_state.balance_tenths, 9);
    assert_eq!(
        staged.places[1].pops[0].cold_state.cover_pm,
        fuel::initial_cold_coverage(&rules, &staged.places[1].pops[0], 0).unwrap()
    );
    let mut multi = economy.clone();
    let other = ensure_pop(
        &mut multi.places[0],
        "labourer",
        "gaelic",
        "christianity",
        &mut multi.next_pop_serial,
    )
    .unwrap();
    let other_id = multi.places[0].pops[other].id;
    let mut copied = multi.places[0].pops[0].clone();
    copied.id = other_id;
    copied.kind = "labourer".into();
    let hardwood = good(&rules, "hardwood");
    copied.stock[hardwood] = 4;
    multi.places[0].pops[other] = copied;
    let other_staff = multi.places[0].buildings[old_building].employment[0].clone();
    multi.places[0].buildings[old_building].employment[other] = other_staff;
    let mut multi_ledger = place_movement::StagedLedger::snapshot_world(&rules, &multi).unwrap();
    place_movement::move_remote_primary_deferred(
        &rules,
        &mut multi,
        &alone_request,
        &mut multi_ledger,
    )
    .unwrap();
    let other_request = place_movement::RemoteMove {
        source_pop: other,
        ..alone_request
    };
    place_movement::move_remote_primary_deferred(
        &rules,
        &mut multi,
        &other_request,
        &mut multi_ledger,
    )
    .unwrap();
    multi_ledger
        .settle(
            &rules,
            &mut multi,
            &[vec![Population::default(); 2], vec![Population::default()]],
        )
        .unwrap();
    let target_pop_state = &multi.places[1].pops[0];
    assert!(target_pop_state.stock[hardwood] > 0);
    assert!(target_pop_state.cold_state.cover_pm > 0);
    assert_eq!(
        target_pop_state.cold_state.cover_pm,
        fuel::initial_cold_coverage(&rules, target_pop_state, 0).unwrap()
    );
    let mut existing = economy.clone();
    let culture = existing.places[0].pops[0].culture.clone();
    let religion = existing.places[0].pops[0].religion.clone();
    let slot = ensure_pop(
        &mut existing.places[1],
        "peasant",
        &culture,
        &religion,
        &mut existing.next_pop_serial,
    )
    .unwrap();
    existing.places[1].pops[slot].cold_state.cover_pm = 500;
    existing.places[1].pops[slot].cold_state.cold_day =
        num_rational::BigRational::new(1.into(), 2.into());
    place_death_plan::opening_pop(&rules, &mut existing.places[1].pops[slot], 12).unwrap();
    place_movement::move_remote(&rules, &mut existing, &request).unwrap();
    assert_eq!(existing.places[1].pops[slot].cold_state.cover_pm, 500);
    assert_eq!(
        existing.places[1].pops[slot].cold_state.cold_day,
        num_rational::BigRational::new(1.into(), 2.into())
    );
    let (moved, target_pop) = place_movement::move_remote(&rules, &mut economy, &request).unwrap();
    assert_eq!((moved, target_pop), (3, 0));
    assert_eq!(economy.places[0].pops[0].cells.men.adults, 0);
    assert_eq!(economy.places[0].pops[0].cells.men.marked_children, 1);
    let arrived = &economy.places[1].pops[target_pop];
    assert_eq!(
        (
            arrived.cells.men.adults,
            arrived.cells.men.children,
            arrived.cells.men.marked_children
        ),
        (2, 1, 0)
    );
    assert_eq!(
        arrived.disease_state.diseases["smallpox"].cells[adult].infected,
        1
    );
    assert_eq!(
        arrived.disease_state.diseases["smallpox"].introduction_ppm,
        400_000
    );
    assert_eq!(arrived.clothing_state.balance_tenths, 9);
    assert_eq!(arrived.cold_state.cover_pm, 0);
    assert_eq!(
        arrived.cold_state.cold_day,
        num_rational::BigRational::from_integer(0.into())
    );
    assert!(arrived.death_plans.cells.iter().all(Option::is_none));
    assert_eq!(
        economy.places[1].buildings[target].employment[target_pop].sex_jobs["peasant_labour"].men,
        1
    );
    place_death_plan::plan(
        &rules,
        &mut economy.places[1],
        &[Population::default()],
        &[],
    )
    .unwrap();
    assert!(
        economy.places[1].pops[target_pop]
            .death_plans
            .cells
            .iter()
            .all(Option::is_some)
    );
    let before = economy.clone();
    assert!(place_movement::move_remote(&rules, &mut economy, &request).is_err());
    assert_eq!(economy, before);
}

#[test]
fn movement_primary_selection_respects_unemployment_job_order_and_managers() {
    use population::{EmploymentChoice, Population, Sex};
    let mut rules = demography_fixture_rules();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let method = &mut farm.methods[0];
    let mut manager = method.jobs[0].clone();
    manager.id = "manager_test".into();
    manager.manager = true;
    let mut other = method.jobs[0].clone();
    other.id = "other_test".into();
    method.jobs.extend([manager, other]);
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 4;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 5;
    let first = add_building(&rules, &mut place, "farm", 1);
    let second = add_building(&rules, &mut place, "farm", 1);
    for i in [first, second] {
        place.buildings[i].method_levels = vec![1, 0, 0, 0];
    }
    let first_staff = Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 1), ("manager_test".into(), 1)]),
        sex_jobs: BTreeMap::from([
            ("peasant_labour".into(), SexCounts { men: 1, women: 0 }),
            ("manager_test".into(), SexCounts { men: 0, women: 1 }),
        ]),
    };
    let second_staff = Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 1), ("other_test".into(), 1)]),
        sex_jobs: BTreeMap::from([
            ("peasant_labour".into(), SexCounts { men: 1, women: 0 }),
            ("other_test".into(), SexCounts { men: 1, women: 0 }),
        ]),
    };
    for (i, staff) in [(first, first_staff), (second, second_staff)] {
        place.buildings[i].employment[0] = staff.clone();
        place.pops[0].employment[i] = staff;
    }
    place.buildings[second]
        .wage_offers
        .insert("peasant_labour".into(), 20);
    place.buildings[second]
        .wage_offers
        .insert("other_test".into(), 10);
    let named = Population::default();
    assert_eq!(
        place_movement::select_primary(&rules, &place, 0, &named, Sex::Man).unwrap(),
        Some(EmploymentChoice::Unemployed)
    );
    place.pops[0].cells.men.adults -= 1;
    place.pops[0].workers -= 1;
    assert_eq!(
        place_movement::select_primary(&rules, &place, 0, &named, Sex::Man).unwrap(),
        Some(EmploymentChoice::Job {
            building: u32::try_from(second).unwrap(),
            job: "other_test".into()
        })
    );
    assert_eq!(
        place_movement::select_primary(&rules, &place, 0, &named, Sex::Woman).unwrap(),
        None
    );
    for i in [first, second] {
        let e = &mut place.buildings[i].employment[0];
        e.jobs.retain(|job, _| job == "manager_test");
        e.sex_jobs.retain(|job, _| job == "manager_test");
        e.workers = u64::from(i == first);
        place.pops[0].employment[i] = e.clone();
    }
    place.pops[0].cells.men.adults = 0;
    place.pops[0].workers = 1;
    assert_eq!(
        place_movement::select_primary(&rules, &place, 0, &named, Sex::Woman).unwrap(),
        Some(EmploymentChoice::Job {
            building: u32::try_from(first).unwrap(),
            job: "manager_test".into()
        })
    );
}

#[test]
fn deferred_household_uses_the_monthly_earner_snapshot_and_excludes_named_people() {
    use population::{Population, Sex, Stage};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.workers = 0;
        pop.dependents = 0;
    }
    place.pops[0].cells.men.adults = 5;
    place.pops[0].cells.men.children = 4;
    place.pops[0].workers = 5;
    place.pops[0].dependents = 4;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[adult] = disease::DiseaseCell::new(5, 0, 0);
    disease_cells[child] = disease::DiseaseCell::new(3, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(5, 0, 0, 0);
    place.pops[0].disease_state.plague[child] = disease::PlagueCell::new(3, 0, 0, 0);
    let mut cells =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    cells[adult] = population::Memberships::new(5, vec![vec![5, 0, 0, 0]]).unwrap();
    cells[child] = population::Memberships::new(3, vec![vec![3, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], cells).unwrap());
    let farm = add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels = vec![1, 0, 0, 0];
    let staff = Employment {
        workers: 5,
        jobs: BTreeMap::from([("peasant_labour".into(), 5)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 5, women: 0 })]),
    };
    place.buildings[farm].employment[0] = staff.clone();
    place.pops[0].employment[farm] = staff;
    let mut named = Population::default();
    named.men.children = 1;
    let mut economy = state_of(place);
    let request = place_movement::HouseholdMove {
        source_place: 0,
        source_pop: 0,
        destination_place: 0,
        destination_pop: 1,
        named: &named,
        primaries: 5,
        earners: 10,
    };
    assert_eq!(
        place_movement::move_household(&rules, &mut economy, &request).unwrap(),
        2
    );
    assert_eq!(economy.places[0].pops[0].cells.men.children, 2);
    assert_eq!(economy.places[0].pops[1].cells.men.children, 2);
    assert_eq!(economy.places[0].buildings[farm].employment[0].workers, 5);
}

#[test]
fn staged_assets_floor_each_share_and_last_originals_take_only_the_remainder() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    let oats = good(&rules, "oats");
    place.pops[0].workers = 4;
    place.pops[0].dependents = 0;
    place.pops[0].stock[oats] = 5;
    place.pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    place.pops[0].consumption.pantry_kcal[oats] = 7;
    place.pops[0].consumption.salt_pantry_milli = 975;
    place.pops[0].consumption.food_niceties_centi = 5;
    place.pops[0].clothing_state.balance_tenths = 5;
    place.pops[1].clothing_state.balance_tenths = 0;
    place.pops[2].clothing_state.balance_tenths = 0;
    let fish = good(&rules, "white_fish");
    let house = add_building(&rules, &mut place, "storehouse", 1);
    let mut accounts = empty_storehouse_accounts(&rules, 3);
    accounts.pops[0][fish] = 5;
    place.buildings[house].stock[fish] = 5;
    place.buildings[house].storehouse_accounts = Some(accounts);
    place.buildings[house].wage_arrears.insert(0, 5);
    let mut snapshot = staged_assets::Snapshot::capture(&place, 0).unwrap();
    let mut economy = state_of(place);
    let before = economy.clone();
    assert!(
        staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 1), &mut snapshot, 5).is_err()
    );
    assert_eq!(economy, before);
    staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 1), &mut snapshot, 2).unwrap();
    assert_eq!(economy.places[0].pops[0].stock[oats], 3);
    assert_eq!(economy.places[0].pops[1].stock[oats], 2);
    assert_eq!(economy.places[0].pops[1].consumption.pantry_kcal[oats], 3);
    assert_eq!(economy.places[0].pops[1].consumption.salt_pantry_milli, 487);
    assert_eq!(economy.places[0].pops[1].consumption.food_niceties_centi, 2);
    assert_eq!(economy.places[0].pops[1].clothing_state.balance_tenths, 2);
    assert_eq!(economy.places[0].pops[1].stock[fish], 2);
    assert_eq!(
        economy.places[0].buildings[house].wage_arrears.get(&0),
        Some(&3)
    );
    economy.places[0].pops[0].stock[oats] += 4;
    staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 2), &mut snapshot, 2).unwrap();
    assert_eq!(economy.places[0].pops[0].stock[oats], 4);
    assert_eq!(economy.places[0].pops[2].stock[oats], 3);
    assert_eq!(economy.places[0].pops[2].consumption.pantry_kcal[oats], 4);
    assert_eq!(economy.places[0].pops[2].consumption.salt_pantry_milli, 488);
    assert_eq!(economy.places[0].pops[0].consumption.salt_pantry_milli, 0);
    assert_eq!(economy.places[0].pops[2].consumption.food_niceties_centi, 3);
    assert_eq!(economy.places[0].pops[2].stock[fish], 3);
    assert!(
        !economy.places[0].buildings[house]
            .wage_arrears
            .contains_key(&0)
    );
    assert_eq!(economy.places[0].pops[0].clothing_state.balance_tenths, 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture follows an arrival and an original resident through two moves."
)]
fn monthly_arrival_memberships_cannot_be_selected_as_outgoing_people() {
    use population::{EmploymentChoice, Population, Sex, Stage};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 3);
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.workers = 0;
        pop.dependents = 0;
    }
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    for i in 0..2 {
        place.pops[i].cells.men.adults = 1;
        place.pops[i].cells.men.children = 1;
        place.pops[i].workers = 1;
        place.pops[i].dependents = 1;
        let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
        cells[adult] = if i == 0 {
            disease::DiseaseCell::new(0, 1, 0)
        } else {
            disease::DiseaseCell::new(1, 0, 0)
        };
        cells[child] = cells[adult].clone();
        place.pops[i].disease_state.diseases.insert(
            "smallpox".into(),
            disease::DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
        place.pops[i].disease_state.plague[adult] = disease::PlagueCell::new(1, 0, 0, 0);
        place.pops[i].disease_state.plague[child] = disease::PlagueCell::new(1, 0, 0, 0);
        let mut memberships =
            std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
        memberships[adult] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
        memberships[child] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
        place.pops[i].condition_states =
            Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    }
    let first = add_building(&rules, &mut place, "farm", 1);
    let second = add_building(&rules, &mut place, "farm", 1);
    for i in [first, second] {
        place.buildings[i].method_levels = vec![1, 0, 0, 0];
    }
    let mut economy = state_of(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let primary = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Unemployed,
    }];
    let named = Population::default();
    let first_move = place_movement::LocalMove {
        source_pop: 0,
        destination_pop: 1,
        destination_building: first,
        destination_job: "peasant_labour",
        named: &named,
        primaries: &primary,
        alone: false,
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut economy.places[0],
        0,
        &first_move,
        &mut ledger,
    )
    .unwrap();
    let mut local = economy.clone();
    let mut local_ledger = ledger.clone();
    let staff = &mut local.places[0].buildings[first].employment[1];
    assert!(staff.add_sex_job("peasant_labour", Sex::Man, 1));
    let staff = staff.clone();
    local.places[0].pops[1].employment[first] = staff;
    local.places[0].buildings[first]
        .wage_offers
        .insert("peasant_labour".into(), 1);
    let named_all = vec![Population::default(); 3];
    let leave_all = [0, 2, 0];
    let eligibility = [false, true, false];
    let input = place_hiring::QuitterInputs {
        named: &named_all,
        destination_building: second,
        offer: 100,
        leave: &leave_all,
        eligible: &eligibility,
        pass: 1,
    };
    let quitter = place_hiring::quitters(&rules, &local.places[0], &input)
        .unwrap()
        .into_iter()
        .find(|q| q.pop == 1 && q.building == first && q.sex == Sex::Man)
        .unwrap();
    let mut leave = 2;
    local_ledger
        .move_local_quitter(
            &rules,
            &mut local.places[0],
            0,
            &named,
            &quitter,
            second,
            "peasant_labour",
            &mut leave,
        )
        .unwrap();
    assert_eq!(
        place_movement::select_primary_for_month(
            &rules,
            &local.places[0],
            0,
            1,
            &named,
            Sex::Man,
            &local_ledger
        )
        .unwrap(),
        Some(EmploymentChoice::Job {
            building: u32::try_from(second).unwrap(),
            job: "peasant_labour".into()
        })
    );
    local_ledger
        .move_local_quitter(
            &rules,
            &mut local.places[0],
            0,
            &named,
            &quitter,
            second,
            "peasant_labour",
            &mut leave,
        )
        .unwrap();
    let both = vec![
        place_movement::Primary {
            sex: Sex::Man,
            employment: EmploymentChoice::Job {
                building: u32::try_from(second).unwrap(),
                job: "peasant_labour".into()
            }
        };
        2
    ];
    let too_many = place_movement::LocalMove {
        source_pop: 1,
        destination_pop: 2,
        destination_building: first,
        primaries: &both,
        ..first_move
    };
    assert!(
        place_movement::move_local_primary_deferred(
            &rules,
            &mut local.places[0],
            0,
            &too_many,
            &mut local_ledger
        )
        .is_err()
    );
    let forbidden = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Job {
            building: u32::try_from(first).unwrap(),
            job: "peasant_labour".into(),
        },
    }];
    let forbidden_move = place_movement::LocalMove {
        source_pop: 1,
        destination_pop: 2,
        destination_building: second,
        primaries: &forbidden,
        ..first_move
    };
    let before = economy.clone();
    assert!(
        place_movement::move_local_primary_deferred(
            &rules,
            &mut economy.places[0],
            0,
            &forbidden_move,
            &mut ledger
        )
        .is_err()
    );
    assert_eq!(economy, before);
    assert_eq!(
        place_movement::select_primary_for_month(
            &rules,
            &economy.places[0],
            0,
            1,
            &named,
            Sex::Man,
            &ledger
        )
        .unwrap(),
        Some(EmploymentChoice::Unemployed)
    );
    assert_eq!(
        place_movement::movement_pool(&rules, &economy.places[0], 0, 1, &named, &ledger).unwrap(),
        SexCounts { men: 1, women: 0 }
    );
    let second_move = place_movement::LocalMove {
        source_pop: 1,
        destination_pop: 2,
        destination_building: second,
        ..first_move
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut economy.places[0],
        0,
        &second_move,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(
        place_movement::select_primary_for_month(
            &rules,
            &economy.places[0],
            0,
            1,
            &named,
            Sex::Man,
            &ledger
        )
        .unwrap(),
        None
    );
    assert_eq!(
        place_movement::movement_pool(&rules, &economy.places[0], 0, 1, &named, &ledger).unwrap(),
        SexCounts::default()
    );
    ledger
        .settle(&rules, &mut economy, &[vec![Population::default(); 3]])
        .unwrap();
    assert_eq!(economy.places[0].pops[1].cells.men.children, 1);
    assert_eq!(economy.places[0].pops[2].cells.men.children, 1);
    assert_eq!(
        economy.places[0].pops[1].disease_state.diseases["smallpox"].cells[child].infected,
        1
    );
    assert_eq!(
        economy.places[0].pops[2].disease_state.diseases["smallpox"].cells[child].susceptible,
        1
    );
    assert_eq!(
        economy.places[0].pops[1].disease_state.diseases["smallpox"].cells[adult].infected,
        1
    );
    assert_eq!(
        economy.places[0].pops[2].disease_state.diseases["smallpox"].cells[adult].susceptible,
        1
    );
    assert_eq!(
        economy.places[0].pops[2].disease_state.diseases["smallpox"].cells[adult].infected,
        0
    );
}

#[test]
fn selected_unemployed_hire_uses_the_home_pool_without_changing_the_carry() {
    use population::{Population, Sex};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 2;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 3;
    place.pops[0].dependents = 0;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pool = building_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap();
    let mut named = Population::default();
    named.men.adults = 1;
    let pools = place_hiring::unemployed_pools(
        &rules,
        &place,
        std::slice::from_ref(&named),
        &pool.job,
        &[true],
    )
    .unwrap();
    assert_eq!(pools[0].people, SexCounts { men: 1, women: 1 });
    place_hiring::hire_unemployed(
        &rules,
        &mut place,
        &named,
        0,
        building,
        &pool.job,
        pool.places,
        Sex::Woman,
    )
    .unwrap();
    assert!(place.buildings[building].hire_carries.is_empty());
    let remaining = place_hiring::unemployed_pools(
        &rules,
        &place,
        std::slice::from_ref(&named),
        &pool.job,
        &[true],
    )
    .unwrap();
    assert_eq!(remaining[0].people, SexCounts { men: 1, women: 0 });
    let before = place.clone();
    assert!(
        place_hiring::hire_unemployed(
            &rules,
            &mut place,
            &named,
            0,
            building,
            &pool.job,
            pool.places,
            Sex::Woman
        )
        .is_err()
    );
    assert_eq!(place, before);
}

#[test]
fn next_hire_chooses_once_across_quitters_unemployment_and_movement() {
    use population::{Population, Sex};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let source = add_building(&rules, &mut place, "farm", 1);
    let target = add_building(&rules, &mut place, "farm", 1);
    for i in [source, target] {
        place.buildings[i].method_levels = vec![1, 0, 0, 0];
    }
    place.buildings[source]
        .wage_offers
        .insert("peasant_labour".into(), 1);
    let entry = &mut place.buildings[source].employment[0];
    assert!(entry.add_sex_job("peasant_labour", Sex::Man, 1));
    let copy = entry.clone();
    place.pops[0].employment[source] = copy;
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut pool = building_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap();
    pool.job.sex_target = None;
    pool.job.sex_max = None;
    let named = [Population::default()];
    let eligible = [true];
    let leave = [1];
    let movement = [place_hiring::MovementPool {
        source_place: 1,
        source_pop: 0,
        people: SexCounts { men: 0, women: 3 },
    }];
    let carry = population::HireCarry::default();
    let input = place_hiring::NextInputs {
        named: &named,
        eligible: &eligible,
        leave: &leave,
        movement: &movement,
        building: target,
        job: &pool.job,
        places: pool.places,
        offer: 100,
        pass: 2,
        carry: &carry,
    };
    let selected = place_hiring::next_hire(&rules, &place, &input)
        .unwrap()
        .unwrap();
    assert_eq!(
        (selected.choice.sex, selected.choice.women_share),
        (Sex::Man, 800)
    );
    let place_hiring::HireSource::Quitter(quitter) = selected.source else {
        panic!("quitter goes first");
    };
    let mut remaining = 1;
    place_hiring::move_quitter(
        &rules,
        &mut place,
        &named[0],
        &quitter,
        target,
        &pool.job.id,
        &mut remaining,
    )
    .unwrap();
    let mut next_carry = carry.clone();
    assert!(next_carry.hired(selected.choice.women_share, selected.choice.sex));
    let next_leave = [remaining];
    let next = place_hiring::NextInputs {
        carry: &next_carry,
        leave: &next_leave,
        ..input
    };
    let selected = place_hiring::next_hire(&rules, &place, &next)
        .unwrap()
        .unwrap();
    assert_eq!(
        (selected.choice.sex, selected.choice.women_share),
        (Sex::Woman, 1000)
    );
    assert!(matches!(
        selected.source,
        place_hiring::HireSource::Unemployed(0)
    ));
}

#[test]
fn movement_candidates_follow_local_then_nearby_range_and_leave_limits() {
    use population::Population;
    let rules = demography_fixture_rules();
    let mut source = place(&rules, 1);
    source.id = "near".into();
    let mut distant = place(&rules, 1);
    distant.id = "far".into();
    let mut destination = place(&rules, 1);
    destination.id = "destination".into();
    for state in [&mut source, &mut distant, &mut destination] {
        state.pops[0].cells = Population::default();
        state.pops[0].cells.men.adults = 2;
        state.pops[0].cells.women.adults = 1;
        state.pops[0].workers = 3;
        state.pops[0].dependents = 0;
    }
    let building = add_building(&rules, &mut destination, "demesne", 1);
    destination.buildings[building].method_levels = vec![1];
    let economy = EconomyState {
        places: vec![source, distant, destination],
        ..EconomyState::default()
    };
    let ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let definition = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let job = building_job_pools(definition, &[1])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "milkers")
        .unwrap()
        .job;
    let named = vec![vec![Population::default()]; 3];
    let leave = vec![vec![1], vec![1], vec![1]];
    let nearby = BTreeMap::from([(
        "destination".into(),
        vec![
            NearbyPlace {
                id: "near".into(),
                distance_m: 30_000,
            },
            NearbyPlace {
                id: "far".into(),
                distance_m: 30_001,
            },
        ],
    )]);
    let input = place_hiring::MovementInputs {
        named: &named,
        leave: &leave,
        nearby: &nearby,
        ledger: &ledger,
        destination_place: 2,
        destination_building: building,
        job: &job,
        offer: 100_000,
    };
    let candidates = place_hiring::movement_candidates(&rules, &economy, &input).unwrap();
    assert_eq!(
        candidates
            .iter()
            .map(|p| p.source_place)
            .collect::<Vec<_>>(),
        vec![2, 0]
    );
    assert_eq!(candidates[0].people, SexCounts { men: 2, women: 1 });
    assert_eq!(candidates[1].people, SexCounts { men: 2, women: 1 });
    let no_local_leave = vec![vec![1], vec![1], vec![0]];
    let restricted = place_hiring::MovementInputs {
        leave: &no_local_leave,
        ..input
    };
    let candidates = place_hiring::movement_candidates(&rules, &economy, &restricted).unwrap();
    assert_eq!(
        candidates
            .iter()
            .map(|p| p.source_place)
            .collect::<Vec<_>>(),
        vec![0]
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture checks quitter, unemployed hire, shared carry and rollback."
)]
fn chosen_hires_commit_source_leave_and_carry_only_after_success() {
    use population::{Population, Sex};
    let mut rules = demography_fixture_rules();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    for method in &mut farm.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = None;
                job.sex_max = None;
            }
        }
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let source = add_building(&rules, &mut place, "farm", 1);
    let destination = add_building(&rules, &mut place, "farm", 1);
    for index in [source, destination] {
        place.buildings[index].method_levels = vec![1, 0, 0, 0];
    }
    place.buildings[source]
        .wage_offers
        .insert("peasant_labour".into(), 1);
    let staff = &mut place.buildings[source].employment[0];
    assert!(staff.add_sex_job("peasant_labour", Sex::Man, 1));
    place.pops[0].employment[source] = staff.clone();
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pool = building_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap();
    let mut economy = state_of(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let mut named = vec![vec![Population::default()]];
    let mut leave = vec![vec![1]];
    let eligible = [true];
    let movement = [place_hiring::MovementPool {
        source_place: 1,
        source_pop: 0,
        people: SexCounts { men: 0, women: 3 },
    }];
    let carry = population::HireCarry::default();
    let input = place_hiring::NextInputs {
        named: &named[0],
        eligible: &eligible,
        leave: &leave[0],
        movement: &movement,
        building: destination,
        job: &pool.job,
        places: pool.places,
        offer: 100,
        pass: 2,
        carry: &carry,
    };
    let selected = place_hiring::next_hire(&rules, &economy.places[0], &input)
        .unwrap()
        .unwrap();
    let commit = place_hiring::CommitInputs {
        destination_place: 0,
        destination_building: destination,
        job: &pool.job,
        places: pool.places,
        selected: &selected,
        degree_hours: 0,
    };
    place_hiring::commit_hire(
        &rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &commit,
    )
    .unwrap();
    assert_eq!(leave[0][0], 0);
    assert_eq!(
        economy.places[0].buildings[destination].employment[0].sex_jobs["peasant_labour"].men,
        1
    );
    let carry = economy.places[0].buildings[destination].hire_carries["peasant_labour"].clone();
    assert_eq!(carry, population::HireCarry::from_permille(800).unwrap());
    let input = place_hiring::NextInputs {
        named: &named[0],
        eligible: &eligible,
        leave: &leave[0],
        movement: &movement,
        building: destination,
        job: &pool.job,
        places: pool.places,
        offer: 100,
        pass: 2,
        carry: &carry,
    };
    let selected = place_hiring::next_hire(&rules, &economy.places[0], &input)
        .unwrap()
        .unwrap();
    assert!(matches!(
        selected.source,
        place_hiring::HireSource::Unemployed(0)
    ));
    let commit = place_hiring::CommitInputs {
        selected: &selected,
        ..commit
    };
    place_hiring::commit_hire(
        &rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &commit,
    )
    .unwrap();
    assert_eq!(
        economy.places[0].buildings[destination].employment[0].sex_jobs["peasant_labour"].women,
        1
    );
    assert_eq!(
        economy.places[0].buildings[destination].hire_carries["peasant_labour"],
        carry
    );
    let before = economy.clone();
    assert!(
        place_hiring::commit_hire(
            &rules,
            &mut economy,
            &mut ledger,
            &mut named,
            &mut leave,
            &commit
        )
        .is_err()
    );
    assert_eq!(economy, before);
}

#[test]
fn chosen_movement_creates_a_local_destination_and_settles_it() {
    use population::{Population, Sex, Stage};
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(0, 1, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    memberships[adult] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let destination = add_building(&rules, &mut place, "demesne", 1);
    place.buildings[destination].method_levels = vec![
        0;
        rules
            .buildings
            .iter()
            .find(|item| item.id == "demesne")
            .unwrap()
            .methods
            .len()
    ];
    place.buildings[destination].method_levels[0] = 1;
    let definition = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let pool = building_job_pools(definition, &place.buildings[destination].method_levels)
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "field_hands")
        .unwrap();
    let mut economy = state_of(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let mut named = vec![vec![Population::default()]];
    let mut leave = vec![vec![1]];
    let selected = place_hiring::NextHire {
        choice: place_hiring::Choice {
            sex: Sex::Man,
            source: 2,
            women_share: 0,
        },
        source: place_hiring::HireSource::Movement {
            source_place: 0,
            source_pop: 0,
        },
    };
    let input = place_hiring::CommitInputs {
        destination_place: 0,
        destination_building: destination,
        job: &pool.job,
        places: pool.places,
        selected: &selected,
        degree_hours: 0,
    };
    assert_eq!(
        place_hiring::commit_hire(
            &rules,
            &mut economy,
            &mut ledger,
            &mut named,
            &mut leave,
            &input
        )
        .unwrap(),
        Some(1)
    );
    assert_eq!(named[0].len(), 2);
    assert_eq!(leave[0], vec![0, 0]);
    ledger.settle(&rules, &mut economy, &named).unwrap();
    assert_eq!(economy.places[0].pops[1].kind, "labourer");
    assert_eq!(
        economy.places[0].pops[1].disease_state.diseases["smallpox"].cells[adult].infected,
        1
    );
    assert_eq!(
        economy.places[0].pops[1].cold_state.cover_pm,
        fuel::initial_cold_coverage(&rules, &economy.places[0].pops[1], 0).unwrap()
    );
}

#[test]
fn hiring_turn_spends_one_budget_and_keeps_blocked_target_carry() {
    use population::Population;
    let mut rules = demography_fixture_rules();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    for method in &mut farm.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(SexShares {
                    women: 600,
                    men: 400,
                });
                job.sex_max = None;
            }
        }
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pool = building_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap();
    let mut economy = state_of(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let mut named = vec![vec![Population::default()]];
    let mut leave = vec![vec![1]];
    let nearby = BTreeMap::new();
    let input = place_hiring::TurnInputs {
        destination_place: 0,
        destination_building: building,
        job: &pool.job,
        places: pool.places,
        offer: 100_000,
        pass: 1,
        budget: 1,
        nearby: &nearby,
        degree_hours: 0,
    };
    let first = place_hiring::run_turn(
        &rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &input,
    )
    .unwrap();
    assert_eq!(first.hired, 0);
    let second_input = place_hiring::TurnInputs {
        pass: 2,
        budget: input.budget - first.hired,
        ..input
    };
    let second = place_hiring::run_turn(
        &rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &second_input,
    )
    .unwrap();
    assert_eq!(second.hired, 1);
    assert_eq!(
        economy.places[0].buildings[building].employment[0].sex_jobs["peasant_labour"].women,
        1
    );
    assert_eq!(
        economy.places[0].buildings[building].hire_carries["peasant_labour"],
        population::HireCarry::default()
    );
}

#[test]
fn keeper_turn_hires_only_unemployed_owners_without_quitting() {
    use population::{Population, Sex};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.cells.men.adults = 1;
        pop.workers = 1;
        pop.dependents = 0;
    }
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    let farm = add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels = vec![1, 0, 0, 0];
    let entry = &mut place.buildings[farm].employment[0];
    assert!(entry.add_sex_job("peasant_labour", Sex::Man, 1));
    let entry = entry.clone();
    place.pops[0].employment[farm] = entry;
    let storehouse = add_building(&rules, &mut place, "storehouse", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|b| b.id == "storehouse")
        .unwrap();
    let pool = building_job_pools(definition, &[1])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "keepers")
        .unwrap();
    let mut economy = state_of(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let mut named = vec![vec![Population::default(); 2]];
    let mut leave = vec![vec![2, 1]];
    let nearby = BTreeMap::new();
    let input = place_hiring::TurnInputs {
        destination_place: 0,
        destination_building: storehouse,
        job: &pool.job,
        places: pool.places,
        offer: 0,
        pass: 2,
        budget: 2,
        nearby: &nearby,
        degree_hours: 0,
    };
    let result = place_hiring::run_turn(
        &rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &input,
    )
    .unwrap();
    assert_eq!(result.hired, 1);
    assert_eq!(
        economy.places[0].buildings[storehouse].employment[0].workers,
        1
    );
    assert_eq!(
        economy.places[0].buildings[storehouse].employment[1].workers,
        0
    );
    assert_eq!(economy.places[0].buildings[farm].employment[0].workers, 1);
    assert_eq!(leave[0], vec![2, 1]);
}

#[test]
fn monthly_fill_runs_targeted_pass_before_better_paid_untargeted_job() {
    use population::Population;
    let mut rules = demography_fixture_rules();
    let mut targeted = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .clone();
    targeted.id = "targeted_farm".into();
    for method in &mut targeted.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(SexShares {
                    women: 1000,
                    men: 0,
                });
                job.sex_max = None;
            }
        }
    }
    for method in &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
    {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = None;
                job.sex_max = None;
            }
        }
    }
    rules.buildings.push(targeted);
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    let high = add_building(&rules, &mut place, "farm", 1);
    let low = add_building(&rules, &mut place, "targeted_farm", 1);
    for i in [high, low] {
        place.buildings[i].method_levels = vec![1, 0, 0, 0];
    }
    place.buildings[high]
        .wage_offers
        .insert("peasant_labour".into(), 100_000_000);
    place.buildings[low]
        .wage_offers
        .insert("peasant_labour".into(), 10_000_000);
    let mut economy = state_of(place);
    let named = BTreeMap::from([("fixture".into(), vec![Population::default()])]);
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    assert_eq!(economy.places[0].buildings[high].employment[0].workers, 0);
    assert_eq!(
        economy.places[0].buildings[low].employment[0].sex_jobs["peasant_labour"].women,
        1
    );
}

#[test]
fn monthly_fill_recruits_a_nearby_adult_and_settles_the_new_pop() {
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.hire_pm = 1000;
    rules.leave_pm = 1000;
    let mut source = place(&rules, 1);
    source.id = "source".into();
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 1;
    source.pops[0].workers = 1;
    source.pops[0].dependents = 0;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(0, 1, 0);
    source.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    source.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    memberships[adult] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    source.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let oats = good(&rules, "oats");
    source.pops[0].stock[oats] = 4;
    let mut destination = place(&rules, 0);
    destination.id = "destination".into();
    let building = add_building(&rules, &mut destination, "demesne", 1);
    destination.buildings[building].method_levels = vec![
        0;
        rules
            .buildings
            .iter()
            .find(|item| item.id == "demesne")
            .unwrap()
            .methods
            .len()
    ];
    destination.buildings[building].method_levels[0] = 1;
    destination.buildings[building]
        .wage_offers
        .insert("field_hands".into(), 100_000);
    let mut economy = EconomyState {
        places: vec![source, destination],
        ..EconomyState::default()
    };
    let named = BTreeMap::from([
        ("source".into(), vec![Population::default()]),
        ("destination".into(), Vec::new()),
    ]);
    let nearby = BTreeMap::from([(
        "destination".into(),
        vec![NearbyPlace {
            id: "source".into(),
            distance_m: 30_000,
        }],
    )]);
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    let movement = place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    assert_eq!(movement, vec![vec![0], vec![1]]);
    let arrived = &economy.places[1].pops[0];
    assert_eq!(arrived.kind, "labourer");
    assert_eq!(arrived.cells.men.adults, 1);
    assert_eq!(
        arrived.disease_state.diseases["smallpox"].cells[adult].infected,
        1
    );
    assert_eq!(arrived.stock[oats], 4);
    assert_eq!(
        economy.places[1].buildings[building].employment[0].sex_jobs["field_hands"].men,
        1
    );
}

#[test]
fn ck456_monastery_hires_a_man_when_a_christian_source_has_leave() {
    use population::{Population, Sex, Stage};
    let rules = herd_rules();
    assert_eq!(rules.leave_pm, 50);
    assert_eq!(leave_allowance(20, 0, rules.leave_pm).unwrap(), 1);
    let mut source = place(&rules, 1);
    source.id = "source".into();
    source.pops[0].workers = 20;
    source.pops[0].dependents = 0;
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 10;
    source.pops[0].cells.women.adults = 10;
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    for sex in [Sex::Man, Sex::Woman] {
        let cell = deaths::DeathPlans::index(sex, Stage::Adult);
        disease_cells[cell] = disease::DiseaseCell::new(10, 0, 0);
        source.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(10, 0, 0, 0);
        memberships[cell] = population::Memberships::new(10, vec![vec![10, 0, 0, 0]]).unwrap();
    }
    source.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    source.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let mut destination = place(&rules, 0);
    destination.id = "monastery".into();
    let building = add_building(&rules, &mut destination, "monastery", 1);
    destination.buildings[building].method_levels = vec![
        0;
        rules
            .buildings
            .iter()
            .find(|item| item.id == "monastery")
            .unwrap()
            .methods
            .len()
    ];
    destination.buildings[building].method_levels[0] = 1;
    for job in ["prior", "monks"] {
        destination.buildings[building]
            .wage_offers
            .insert(job.into(), 100_000);
    }
    let mut economy = EconomyState {
        places: vec![source, destination],
        ..EconomyState::default()
    };
    let named = BTreeMap::from([
        ("source".into(), vec![Population::default()]),
        ("monastery".into(), Vec::new()),
    ]);
    let nearby = BTreeMap::from([(
        "monastery".into(),
        vec![NearbyPlace {
            id: "source".into(),
            distance_m: 100_000,
        }],
    )]);
    let degree_hours = BTreeMap::new();
    let movement = place_hiring::fill_places(
        &rules,
        &mut economy,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &nearby,
            degree_hours: &degree_hours,
            placement: None,
        },
    )
    .unwrap();
    assert_eq!(movement, vec![vec![0], vec![1]]);
    let arrived = &economy.places[1].pops[0];
    assert_eq!(arrived.kind, "clergy");
    assert_eq!(
        (arrived.cells.men.adults, arrived.cells.women.adults),
        (1, 0)
    );
    let source = &economy.places[0].pops[0];
    assert_eq!(
        (source.cells.men.adults, source.cells.women.adults),
        (9, 10)
    );
    assert_eq!(
        economy.places[1].buildings[building].employment[0].sex_jobs["prior"].men,
        1
    );
}

#[test]
fn ck486_small_source_refills_monastery_after_reload() {
    use population::{Population, Sex, Stage};
    let rules = herd_rules();
    let mut source = place(&rules, 1);
    source.id = "source".into();
    source.pops[0].workers = 10;
    source.pops[0].dependents = 0;
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 10;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[adult] = disease::DiseaseCell::new(10, 0, 0);
    source.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    source.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(10, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    memberships[adult] = population::Memberships::new(10, vec![vec![10, 0, 0, 0]]).unwrap();
    source.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let mut destination = place(&rules, 0);
    destination.id = "monastery".into();
    let building = add_building(&rules, &mut destination, "monastery", 1);
    let methods = &rules
        .buildings
        .iter()
        .find(|item| item.id == "monastery")
        .unwrap()
        .methods;
    destination.buildings[building].method_levels = vec![0; methods.len()];
    destination.buildings[building].method_levels[methods
        .iter()
        .position(|method| method.id == "monastic_farming")
        .unwrap()] = 1;
    for job in ["prior", "monks"] {
        destination.buildings[building]
            .wage_offers
            .insert(job.into(), 100_000);
    }
    let mut economy = EconomyState {
        places: vec![source, destination],
        ..EconomyState::default()
    };
    let named = BTreeMap::from([
        ("source".into(), vec![Population::default()]),
        ("monastery".into(), Vec::new()),
    ]);
    let nearby = BTreeMap::from([(
        "monastery".into(),
        vec![NearbyPlace {
            id: "source".into(),
            distance_m: 100_000,
        }],
    )]);
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    assert_eq!(
        place_hiring::fill_places(&rules, &mut economy, &input).unwrap(),
        vec![vec![0], vec![]]
    );
    assert_eq!(economy.places[0].pops[0].leave_carry, 500);
    let mut restored = EconomyState::from_bytes(&economy.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut restored).unwrap();
    assert_eq!(
        place_hiring::fill_places(&rules, &mut restored, &input).unwrap(),
        vec![vec![0], vec![1]]
    );
    assert_eq!(restored.places[0].pops[0].leave_carry, 0);
    assert_eq!(restored.places[1].pops[0].kind, "clergy");
}

#[test]
fn ck486_one_primary_budget_is_shared_and_does_not_charge_the_child() {
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.hire_pm = 1000;
    let mut source = place(&rules, 1);
    source.id = "source".into();
    source.pops[0].workers = 1;
    source.pops[0].dependents = 1;
    source.pops[0].leave_carry = 950;
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 1;
    source.pops[0].cells.men.children = 1;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    for cell in [adult, child] {
        disease_cells[cell] = disease::DiseaseCell::new(1, 0, 0);
        source.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    }
    source.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    for cell in [adult, child] {
        memberships[cell] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    }
    source.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let destination = |name: &str| {
        let mut place = place(&rules, 0);
        place.id = name.into();
        let building = add_building(&rules, &mut place, "demesne", 1);
        let methods = &rules
            .buildings
            .iter()
            .find(|item| item.id == "demesne")
            .unwrap()
            .methods;
        place.buildings[building].method_levels = vec![0; methods.len()];
        place.buildings[building].method_levels[methods
            .iter()
            .position(|method| method.id == "demesne_farming")
            .unwrap()] = 1;
        place.buildings[building]
            .wage_offers
            .insert("field_hands".into(), 100_000);
        place
    };
    let mut economy = EconomyState {
        places: vec![source, destination("first"), destination("second")],
        ..EconomyState::default()
    };
    let named = BTreeMap::from([
        ("source".into(), vec![Population::default()]),
        ("first".into(), vec![]),
        ("second".into(), vec![]),
    ]);
    let nearby = BTreeMap::from([
        (
            "first".into(),
            vec![NearbyPlace {
                id: "source".into(),
                distance_m: 1_000,
            }],
        ),
        (
            "second".into(),
            vec![NearbyPlace {
                id: "source".into(),
                distance_m: 1_000,
            }],
        ),
    ]);
    let degree_hours = BTreeMap::new();
    let movement = place_hiring::fill_places(
        &rules,
        &mut economy,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &nearby,
            degree_hours: &degree_hours,
            placement: None,
        },
    )
    .unwrap();
    assert_eq!(movement, vec![vec![0], vec![2], vec![]]);
    assert_eq!(economy.places[0].pops[0].leave_carry, 0);
    assert_eq!(
        (
            economy.places[1].pops[0].workers,
            economy.places[1].pops[0].dependents
        ),
        (1, 1)
    );
    assert_eq!(economy.places[1].pops[0].cells.men.children, 1);
}

#[test]
fn ck486_allowance_excludes_named_workers_and_does_not_bank_unused_wholes() {
    use population::Population;
    let rules = herd_rules();
    let mut source = place(&rules, 1);
    source.pops[0].workers = 20;
    source.pops[0].dependents = 0;
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 20;
    let mut named = Population::default();
    named.men.adults = 10;
    let named = BTreeMap::from([("fixture".into(), vec![named])]);
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    let mut economy = state_of(source);
    for expected in [500, 0, 500] {
        place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
        assert_eq!(economy.places[0].pops[0].leave_carry, expected);
    }
}

#[test]
fn monthly_fill_shares_a_jobs_intake_budget_across_both_passes() {
    use population::Population;
    let mut rules = demography_fixture_rules();
    rules.hire_pm = 100;
    for method in &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
    {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(SexShares {
                    women: 600,
                    men: 400,
                });
                job.sex_max = None;
            }
        }
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    place.buildings[building]
        .wage_offers
        .insert("peasant_labour".into(), 100_000);
    let mut economy = state_of(place);
    let named = BTreeMap::from([("fixture".into(), vec![Population::default()])]);
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    let entry = &economy.places[0].buildings[building].employment[0];
    assert_eq!(entry.workers, 1);
    assert_eq!(
        entry.sex_jobs["peasant_labour"],
        SexCounts { men: 1, women: 0 }
    );
    assert_eq!(
        economy.places[0].buildings[building].hire_carries["peasant_labour"],
        population::HireCarry::from_permille(600).unwrap()
    );
}

#[test]
fn monthly_nonvital_phase_keeps_cells_and_fills_jobs_without_legacy_births_or_deaths() {
    use population::Population;
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    place.buildings[building]
        .wage_offers
        .insert("peasant_labour".into(), 100_000);
    let before = place.pops[0].cells.clone();
    let prices = vec![place.prices_milli.clone()];
    let mut economy = state_of(place);
    let mut production = ProductionLedger::new(rules.goods.len(), rules.herd_species.len());
    production.places.push(PlaceProductionLedger::new(
        "fixture",
        rules.goods.len(),
        rules.herd_species.len(),
    ));
    production.intake_pm = vec![vec![1000]];
    let named = BTreeMap::from([("fixture".into(), vec![Population::default()])]);
    let shelter = BTreeMap::new();
    let nearby = BTreeMap::new();
    let quality = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    let input = place_hiring::MonthlyInputs {
        date: at(1, 12),
        named: &named,
        shelter: &shelter,
        nearby: &nearby,
        prices: &prices,
        quality: &quality,
        degree_hours: &degree_hours,
    };
    place_hiring::monthly_phase(&rules, &mut economy, &mut production, &input).unwrap();
    assert_eq!(economy.places[0].pops[0].cells, before);
    assert_eq!(economy.places[0].pops[0].workers, 2);
    assert_eq!(economy.places[0].pops[0].dependents, 0);
    assert_eq!(
        economy.places[0].buildings[building].employment[0].workers,
        1
    );
    assert_eq!(economy.places[0].pops[0].counters.current.births, 0);
    assert_eq!(economy.places[0].pops[0].counters.current.deaths, 0);
}

#[test]
fn displayed_workforce_excludes_named_and_away_people_by_sex() {
    use population::Sex;
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells.men.adults = 5;
    place.pops[0].cells.women.adults = 4;
    place.pops[0].workers = 9;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels[0] = 1;
    let entry = &mut place.buildings[building].employment[0];
    assert!(entry.add_sex_job("peasant_labour", Sex::Man, 2));
    assert!(entry.add_sex_job("peasant_labour", Sex::Woman, 2));
    place.pops[0].employment[building] = entry.clone();
    let row = |sex, flagged| away::AwayRow {
        building: Some(u32::try_from(building).unwrap()),
        job: Some("peasant_labour".into()),
        sex,
        count: 1,
        flagged,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [1, 0, 0, 0],
    };
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Held { origin: vec![] },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        hands: Some(Hands {
            pop: 0,
            count: 2,
            by_building: vec![(u32::try_from(building).unwrap(), 2)],
            rows: vec![row(Sex::Man, 1), row(Sex::Woman, 0)],
            started: 0,
            done: 100,
            paid: vec![],
        }),
        given_up: None,
    });
    let mut named = population::Population::default();
    named.men.adults = 1;
    let (employed, free) = place_ageing::home_workforce(&rules, &place, 0, &named).unwrap();
    assert_eq!(employed, SexCounts { men: 2, women: 1 });
    assert_eq!(free, SexCounts { men: 1, women: 2 });
}

#[test]
fn displayed_fuel_days_walk_seasonal_need_and_include_the_pop_account() {
    let mut rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 2_500;
    place.pops[0].consumption.comfort_milli = 1_000;
    let kind = rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == place.pops[0].kind)
        .unwrap();
    kind.fuel_need_milli_day = 100;
    kind.fuel_heat_micro_per_degree_day = 2_400_000;
    place.dh_month_days = vec![30; 12];
    place.dh_months = vec![0; 12];
    place.dh_months[1] = 300;
    let storehouse = add_building(&rules, &mut place, "storehouse", 1);
    let mut stock = vec![0; rules.goods.len()];
    stock[good(&rules, "hardwood")] = 4;
    place.buildings[storehouse].storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![stock],
        communal: vec![0; rules.goods.len()],
    });
    // 5,500 survival heat pays 3,000 for the first month, then 2,500/6,000 of 30 days.
    assert_eq!(fuel::holding_days(&rules, &place, 0), Some(42));
    place.pops[0].consumption.comfort_milli = 0;
    assert_eq!(fuel::holding_days(&rules, &place, 0), Some(47));
}

#[test]
fn displayed_clothing_holding_includes_the_pop_account() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.pops[0].clothing_state.balance_tenths = 15;
    let (index, garment) = rules
        .goods
        .iter()
        .enumerate()
        .find(|(_, good)| good.clothing_person_days > 0)
        .unwrap();
    let storehouse = add_building(&rules, &mut place, "storehouse", 1);
    let mut stock = vec![0; rules.goods.len()];
    stock[index] = 2;
    place.buildings[storehouse].storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![stock],
        communal: vec![0; rules.goods.len()],
    });
    assert_eq!(
        clothing::holding_with_accounts(&rules, &place, 0).unwrap(),
        15 + u128::from(garment.clothing_person_days) * 20
    );
}

#[test]
fn hourly_world_transaction_matches_atomic_place_phases_and_rolls_back() {
    let mut rules = herd_rules();
    rules.causes = deaths::Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
    let mut initial = place(&rules, 1);
    initial.pops[0].cells = population::Population::default();
    initial.pops[0].cells.men.elders = 1;
    initial.pops[0].workers = 0;
    initial.pops[0].dependents = 1;
    initial.pops[0].disease_state.plague[8] = disease::PlagueCell::new(1, 0, 0, 0);
    place_death_plan::opening(&rules, &mut initial, 0).unwrap();
    let named = vec![population::Population::default()];
    let when = GameTime::from_date(at(1, 0)).unwrap();
    let mut expected = initial.clone();
    expected.pops[0].demography.prepare_month(768, 3);
    place_accidents::hour(&rules, &mut expected, &named, 42, when).unwrap();
    place_deliveries::hour(&rules, &mut expected, &named).unwrap();
    place_death_plan::hour_at_temperature(&rules, &mut expected, &named, -100).unwrap();
    let mut world = state_of(initial.clone());
    let census_by_place = BTreeMap::from([(initial.id.clone(), named)]);
    let temperatures = BTreeMap::from([(initial.id.clone(), -100)]);
    let inputs = place_hour::Inputs {
        named: &census_by_place,
        temperature: &temperatures,
        seed: 42,
        when,
    };
    place_hour::apply(&rules, &mut world, &inputs).unwrap();
    assert_eq!(world.places[0], expected);

    let mut second = initial.clone();
    second.id = "missing".into();
    let mut world = state_of(initial);
    world.places.push(second);
    let before = world.clone();
    assert!(place_hour::apply(&rules, &mut world, &inputs).is_err());
    assert_eq!(world, before);
}

#[test]
fn hourly_world_preserves_cold_state_for_empty_and_populated_pops() {
    let mut rules = herd_rules();
    rules.causes = deaths::Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
    let mut initial = place(&rules, 2);
    for pop in &mut initial.pops {
        pop.cells = population::Population::default();
        pop.workers = 0;
        pop.dependents = 0;
    }
    initial.pops[0].cells.men.elders = 1;
    initial.pops[0].dependents = 1;
    initial.pops[0].cold_state.cover_pm = 1000;
    initial.pops[0].disease_state.plague[8] = disease::PlagueCell::new(1, 0, 0, 0);
    place_death_plan::opening(&rules, &mut initial, 0).unwrap();
    let named = vec![population::Population::default(); 2];
    let when = GameTime::from_date(at(1, 0)).unwrap();
    let mut expected = initial.clone();
    for pop in &mut expected.pops {
        pop.demography.prepare_month(768, 3);
    }
    place_accidents::hour(&rules, &mut expected, &named, 42, when).unwrap();
    place_deliveries::hour(&rules, &mut expected, &named).unwrap();
    place_death_plan::hour_at_temperature(&rules, &mut expected, &named, -100).unwrap();
    let mut world = state_of(initial.clone());
    let census = BTreeMap::from([(initial.id.clone(), named)]);
    let temperatures = BTreeMap::from([(initial.id.clone(), -100)]);
    place_hour::apply(
        &rules,
        &mut world,
        &place_hour::Inputs {
            named: &census,
            temperature: &temperatures,
            seed: 42,
            when,
        },
    )
    .unwrap();
    assert_eq!(world.places[0], expected);
    assert!(
        world.places[0].pops[1].cold_state.cold_day
            > num_rational::BigRational::from_integer(0.into())
    );
}

#[test]
fn hourly_world_transaction_matches_place_phases_when_a_death_is_due() {
    let mut rules = herd_rules();
    rules.causes = deaths::Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
    let mut initial = place(&rules, 1);
    initial.pops[0].cells = population::Population::default();
    initial.pops[0].cells.men.elders = 1;
    initial.pops[0].workers = 0;
    initial.pops[0].dependents = 1;
    initial.pops[0].disease_state.plague[8] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[8] = disease::DiseaseCell::new(1, 0, 0);
    initial.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[8] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    initial.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    place_death_plan::opening(&rules, &mut initial, 12).unwrap();
    let mut expected_deaths =
        vec![num_rational::BigRational::from_integer(0.into()); rules.causes.cause.len()];
    expected_deaths[0] = num_rational::BigRational::from_integer(30_000_000.into());
    initial.pops[0].death_plans.cells[8] = Some(
        deaths::DayPlan::new(
            deaths::Ledger::new(rules.causes.cause.len()),
            expected_deaths,
            &rules.causes,
        )
        .unwrap(),
    );
    let named = vec![population::Population::default()];
    let when = GameTime::from_date(at(1, 12)).unwrap();
    let mut expected = initial.clone();
    expected.pops[0].demography.prepare_month(768, 3);
    place_accidents::hour(&rules, &mut expected, &named, 42, when).unwrap();
    place_deliveries::hour(&rules, &mut expected, &named).unwrap();
    place_death_plan::hour_at_temperature(&rules, &mut expected, &named, 140).unwrap();
    assert_eq!(expected.pops[0].dependents, 0);
    let census = BTreeMap::from([(initial.id.clone(), named)]);
    let temperatures = BTreeMap::from([(initial.id.clone(), 140)]);
    let mut world = state_of(initial);
    place_hour::apply(
        &rules,
        &mut world,
        &place_hour::Inputs {
            named: &census,
            temperature: &temperatures,
            seed: 42,
            when,
        },
    )
    .unwrap();
    assert_eq!(world.places[0], expected);
}

#[test]
fn ck457_a_three_am_death_on_the_first_belongs_to_the_new_month_after_reload() {
    let mut rules = herd_rules();
    rules.causes = deaths::Causes::parse(include_str!("../../../assets/game/causes.toml")).unwrap();
    rules.causes.cause[0].hours = vec![0; 24];
    rules.causes.cause[0].hours[3] = 1;
    let mut initial = place(&rules, 1);
    let pop = &mut initial.pops[0];
    pop.cells = population::Population::default();
    pop.cells.men.elders = 1;
    pop.workers = 0;
    pop.dependents = 1;
    pop.disease_state.plague[8] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[8] = disease::DiseaseCell::new(1, 0, 0);
    pop.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[8] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    pop.condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    pop.demography.prepare_month(768, 2);
    assert!(pop.demography.death("age", population::Sex::Man));
    pop.counters.current.deaths = 1;
    initial.counters.current.deaths = 1;
    initial.counters.current.produced[0] = 3;
    place_death_plan::opening(&rules, &mut initial, 0).unwrap();
    let mut expected =
        vec![num_rational::BigRational::from_integer(0.into()); rules.causes.cause.len()];
    expected[0] = num_rational::BigRational::from_integer(1_000_000.into());
    let mut plan = deaths::DayPlan::new(
        deaths::Ledger::new(rules.causes.cause.len()),
        expected,
        &rules.causes,
    )
    .unwrap();
    let cold = rules
        .causes
        .cause
        .iter()
        .position(|cause| cause.id == "cold")
        .unwrap();
    let zero = num_rational::BigRational::from_integer(0.into());
    for _ in 0..12 {
        assert!(plan.hour(&rules.causes, cold, &zero));
    }
    initial.pops[0].death_plans.cells[8] = Some(plan);
    let id = initial.id.clone();
    let mut world = state_of(initial);
    let named = BTreeMap::from([(id.clone(), vec![population::Population::default()])]);
    let temperatures = BTreeMap::from([(id, 140)]);
    for hour in 0..=3 {
        let when = GameTime::from_date(at(1, hour)).unwrap();
        place_hour::apply(
            &rules,
            &mut world,
            &place_hour::Inputs {
                named: &named,
                temperature: &temperatures,
                seed: 42,
                when,
            },
        )
        .unwrap();
    }
    let mut restored = EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut restored).unwrap();
    assert_eq!(restored.places[0].pops[0].counters.last.deaths, 1);
    assert_eq!(restored.places[0].pops[0].counters.current.deaths, 1);
    assert_eq!(restored.places[0].counters.last.deaths, 1);
    assert_eq!(restored.places[0].counters.current.deaths, 1);
    assert_eq!(restored.places[0].counters.current.produced[0], 3);
    assert_eq!(restored.places[0].counters.last.produced[0], 0);
    let counters = &mut restored.places[0].pops[0].demography;
    assert_eq!(counters.months[0].deaths["age"].men, 1);
    assert_eq!(counters.current.deaths["age"].men, 1);
    counters.prepare_month(768, 3);
    assert_eq!(
        counters.current.deaths["age"].men, 1,
        "noon must not roll a second time"
    );
    assert_eq!(counters.months.len(), 1);
    run_monthly_production(&rules, &mut restored, at(1, 12)).unwrap();
    assert_eq!(restored.places[0].pops[0].counters.last.deaths, 1);
    assert_eq!(restored.places[0].pops[0].counters.current.deaths, 1);
    assert_eq!(restored.places[0].counters.last.deaths, 1);
    assert_eq!(restored.places[0].counters.current.deaths, 1);
    assert_eq!(restored.places[0].counters.last.produced[0], 3);
    assert_eq!(restored.places[0].counters.current.produced[0], 0);
}

#[test]
fn ck456_r9_household_share_uses_all_anonymous_able_adults_at_home() {
    use population::{EmploymentChoice, Population, Sex};
    let rules = demography_fixture_rules();
    for (adults, employed, dependents, named_adults, hires, expected_household) in [
        (1_000, 0, 400, 0, 1, 1),
        (10, 8, 4, 0, 2, 1),
        (3, 0, 4, 0, 3, 4),
        (5, 0, 4, 2, 1, 2),
    ] {
        let mut place = place(&rules, 2);
        for pop in &mut place.pops {
            pop.cells = Population::default();
            pop.workers = 0;
            pop.dependents = 0;
        }
        place.pops[0].cells.men.adults = adults;
        place.pops[0].cells.men.children = dependents;
        place.pops[0].workers = adults;
        place.pops[0].dependents = dependents;
        let adult = deaths::DeathPlans::index(Sex::Man, population::Stage::Adult);
        let child = deaths::DeathPlans::index(Sex::Man, population::Stage::Child);
        let mut cells =
            std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
        cells[adult] = population::Memberships::new(
            adults - named_adults,
            vec![vec![adults - named_adults, 0, 0, 0]],
        )
        .unwrap();
        cells[child] =
            population::Memberships::new(dependents, vec![vec![dependents, 0, 0, 0]]).unwrap();
        place.pops[0].condition_states =
            Some(conditions::ConditionStates::new(vec!["pku_mark".into()], cells).unwrap());
        let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
        disease_cells[adult] = disease::DiseaseCell::new(adults - named_adults, 0, 0);
        disease_cells[child] = disease::DiseaseCell::new(dependents, 0, 0);
        place.pops[0].disease_state.diseases.insert(
            "smallpox".into(),
            disease::DiseaseTrack {
                introduction_ppm: 0,
                cells: disease_cells,
            },
        );
        place.pops[0].disease_state.plague[adult] =
            disease::PlagueCell::new(adults - named_adults, 0, 0, 0);
        place.pops[0].disease_state.plague[child] = disease::PlagueCell::new(dependents, 0, 0, 0);
        let source = add_building(&rules, &mut place, "farm", 1);
        let target = add_building(&rules, &mut place, "farm", 1);
        place.buildings[source].method_levels = vec![1, 0, 0, 0];
        place.buildings[target].method_levels = vec![1, 0, 0, 0];
        if employed > 0 {
            let staff = Employment {
                workers: employed,
                jobs: BTreeMap::from([("peasant_labour".into(), employed)]),
                sex_jobs: BTreeMap::from([(
                    "peasant_labour".into(),
                    SexCounts {
                        men: employed,
                        women: 0,
                    },
                )]),
            };
            place.buildings[source].employment[0] = staff.clone();
            place.pops[0].employment[source] = staff;
        }
        let mut state = state_of(place);
        let mut named = Population::default();
        named.men.adults = named_adults;
        let census = vec![vec![named.clone(), Population::default()]];
        let mut ledger =
            place_movement::StagedLedger::snapshot_world_with_named(&rules, &state, &census)
                .unwrap();
        let primaries = (0..hires)
            .map(|_| place_movement::Primary {
                sex: Sex::Man,
                employment: EmploymentChoice::Unemployed,
            })
            .collect::<Vec<_>>();
        place_movement::move_local_primary_deferred(
            &rules,
            &mut state.places[0],
            0,
            &place_movement::LocalMove {
                source_pop: 0,
                destination_pop: 1,
                destination_building: target,
                destination_job: "peasant_labour",
                named: &named,
                primaries: &primaries,
                alone: false,
            },
            &mut ledger,
        )
        .unwrap_or_else(|error| {
            panic!("{adults} adults, {employed} employed, {hires} hires: {error:?}")
        });
        let moved = ledger.settle(&rules, &mut state, &census).unwrap();
        assert_eq!(
            moved, expected_household,
            "{adults} adults, {employed} employed, {hires} hires"
        );
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Each real animal job and building uses the same hiring fixture."
)]
fn animal_method_jobs_keep_their_sex_rules_after_the_move() {
    let rules = fixtures::shipped();
    for (kind, method, job_id, women_max) in [
        ("demesne", "cattle_herding", "herder", 10),
        ("monastery", "cattle_herding", "herders", 10),
        ("nunnery", "cattle_herding", "herders", 10),
        ("demesne", "butchering", "butcher", 2),
        ("monastery", "butchering", "butcher", 2),
        ("nunnery", "butchering", "butcher", 2),
    ] {
        let mut place = place(&rules, 1);
        place.pops[0].kind = "labourer".into();
        place.pops[0].workers = 20;
        place.pops[0].dependents = 0;
        place.pops[0].cells = population::Population::default();
        place.pops[0].cells.women.adults = 20;
        let building = add_building(&rules, &mut place, kind, 10);
        let def = rules.buildings.iter().find(|def| def.id == kind).unwrap();
        let index = def
            .methods
            .iter()
            .position(|item| item.id == method)
            .unwrap();
        place.buildings[building].method_levels[index] = 10;
        let job = def.methods[index]
            .jobs
            .iter()
            .find(|job| job.id == job_id)
            .unwrap();
        let hired = place_hiring::unemployed_turn(
            &rules,
            &mut place,
            &[population::Population::default()],
            building,
            job,
            20,
            20,
            2,
            &[true],
        )
        .unwrap();
        assert_eq!(hired, women_max, "{kind} {method} {job_id}");
        assert_eq!(
            place.buildings[building].employment[0].sex_jobs[job_id].women,
            women_max
        );
    }
    {
        let mut place = place(&rules, 1);
        place.pops[0].kind = "labourer".into();
        place.pops[0].workers = 10;
        place.pops[0].dependents = 0;
        place.pops[0].cells = population::Population::default();
        place.pops[0].cells.women.adults = 10;
        let building = add_building(&rules, &mut place, "nunnery", 5);
        let def = rules
            .buildings
            .iter()
            .find(|def| def.id == "nunnery")
            .unwrap();
        let index = def
            .methods
            .iter()
            .position(|method| method.id == "butchering")
            .unwrap();
        place.buildings[building].method_levels[index] = 5;
        let job = &def.methods[index].jobs[0];
        let hired = place_hiring::unemployed_turn(
            &rules,
            &mut place,
            &[population::Population::default()],
            building,
            job,
            10,
            10,
            2,
            &[true],
        )
        .unwrap();
        assert_eq!(hired, 1);
        assert_eq!(10 - hired, 9);
    }
    for kind in ["demesne", "monastery", "nunnery"] {
        let mut place = place(&rules, 1);
        place.pops[0].kind = "labourer".into();
        place.pops[0].workers = 4;
        place.pops[0].dependents = 0;
        place.pops[0].cells = population::Population::default();
        place.pops[0].cells.women.adults = 2;
        place.pops[0].cells.men.adults = 2;
        let building = add_building(&rules, &mut place, kind, 1);
        let def = rules.buildings.iter().find(|def| def.id == kind).unwrap();
        let index = def
            .methods
            .iter()
            .position(|item| item.id == "milking")
            .unwrap();
        place.buildings[building].method_levels[index] = 1;
        let job = &def.methods[index].jobs[0];
        assert_eq!(job.id, "milkers");
        let hired = place_hiring::unemployed_turn(
            &rules,
            &mut place,
            &[population::Population::default()],
            building,
            job,
            2,
            2,
            1,
            &[true],
        )
        .unwrap();
        assert_eq!(hired, 2, "{kind} milking");
        assert_eq!(
            place.buildings[building].employment[0].sex_jobs["milkers"],
            SexCounts { women: 2, men: 0 }
        );
    }
}

#[test]
fn full_milkers_budget_stays_zero_when_a_fallback_man_quits_in_pass_two() {
    use population::{Population, Sex};
    let mut rules = fixtures::shipped();
    rules.leave_pm = 1000;
    let brewer = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "demesne")
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.id == "brewing")
        .unwrap()
        .jobs
        .iter_mut()
        .find(|job| job.id == "brewer")
        .unwrap();
    brewer.sex_max = Some(SexShares {
        women: 0,
        men: 1000,
    });
    let mut place = place(&rules, 1);
    place.pops[0].kind = "labourer".into();
    place.pops[0].workers = 3;
    place.pops[0].dependents = 0;
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.women.adults = 2;
    let building = add_building(&rules, &mut place, "demesne", 1);
    let brewery = add_building(&rules, &mut place, "demesne", 1);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "demesne")
        .unwrap();
    for method in ["brewing", "milking"] {
        let index = def
            .methods
            .iter()
            .position(|item| item.id == method)
            .unwrap();
        place.buildings[if method == "milking" {
            building
        } else {
            brewery
        }]
        .method_levels[index] = 1;
    }
    let entry = &mut place.buildings[building].employment[0];
    assert!(entry.add_sex_job("milkers", Sex::Man, 1));
    assert!(entry.add_sex_job("milkers", Sex::Woman, 1));
    place.pops[0].employment[building] = entry.clone();
    place.buildings[building]
        .wage_offers
        .insert("milkers".into(), 100_000);
    place.buildings[brewery]
        .wage_offers
        .insert("brewer".into(), 200_000);
    place.buildings[brewery]
        .wage_offers
        .insert("field_hands".into(), 0);
    place.buildings[brewery]
        .wage_offers
        .insert("steward".into(), 0);
    place.buildings[brewery]
        .wage_offers
        .insert("beekeeper".into(), 0);
    let mut economy = state_of(place);
    let named = BTreeMap::from([("fixture".into(), vec![Population::default()])]);
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    place_hiring::fill_places(
        &rules,
        &mut economy,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &nearby,
            degree_hours: &degree_hours,
            placement: None,
        },
    )
    .unwrap();
    let e = &economy.places[0].buildings[building].employment[0];
    assert_eq!(
        economy.places[0].buildings[brewery].employment[0].sex_jobs["brewer"],
        SexCounts { men: 1, women: 0 }
    );
    assert_eq!(e.sex_jobs["milkers"], SexCounts { men: 0, women: 1 });
    assert_eq!(economy.places[0].pops[0].cells.women.adults, 2);
}

#[test]
fn nunnery_offices_refuse_men_but_animal_jobs_can_use_fallback_hires() {
    let rules = fixtures::shipped();
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "nunnery")
        .unwrap();
    let mut monastery = place(&rules, 1);
    monastery.pops[0].kind = "clergy".into();
    monastery.pops[0].workers = 10;
    monastery.pops[0].dependents = 0;
    monastery.pops[0].cells = population::Population::default();
    monastery.pops[0].cells.men.adults = 10;
    let building = add_building(&rules, &mut monastery, "nunnery", 1);
    monastery.buildings[building].method_levels[0] = 1;
    for job in def.methods[0]
        .jobs
        .iter()
        .filter(|job| ["abbess", "nuns"].contains(&job.id.as_str()))
    {
        for pass in [1, 2] {
            assert_eq!(
                place_hiring::unemployed_turn(
                    &rules,
                    &mut monastery,
                    &[population::Population::default()],
                    building,
                    job,
                    u64::from(job.places),
                    10,
                    pass,
                    &[true]
                )
                .unwrap(),
                0
            );
        }
    }
    let mut dairy = place(&rules, 1);
    dairy.pops[0].kind = "labourer".into();
    dairy.pops[0].workers = 2;
    dairy.pops[0].dependents = 0;
    dairy.pops[0].cells = population::Population::default();
    dairy.pops[0].cells.men.adults = 2;
    let building = add_building(&rules, &mut dairy, "nunnery", 1);
    let index = def
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    dairy.buildings[building].method_levels[index] = 1;
    let job = &def.methods[index].jobs[0];
    assert_eq!(
        place_hiring::unemployed_turn(
            &rules,
            &mut dairy,
            &[population::Population::default()],
            building,
            job,
            2,
            2,
            1,
            &[true]
        )
        .unwrap(),
        0
    );
    assert_eq!(
        place_hiring::unemployed_turn(
            &rules,
            &mut dairy,
            &[population::Population::default()],
            building,
            job,
            2,
            2,
            2,
            &[true]
        )
        .unwrap(),
        2
    );
    assert_eq!(
        dairy.buildings[building].employment[0].sex_jobs["milkers"],
        SexCounts { men: 2, women: 0 }
    );
}

#[test]
fn a_milker_death_after_the_last_turn_waits_until_next_month() {
    use population::{EmploymentChoice, Population, Sex, Stage};
    let mut rules = fixtures::shipped();
    rules.hire_pm = 1000;
    let mut place = place(&rules, 1);
    place.pops[0].kind = "labourer".into();
    place.pops[0].workers = 3;
    place.pops[0].dependents = 0;
    place.pops[0].cells = Population::default();
    place.pops[0].cells.women.adults = 3;
    let cell = deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(3, 0, 0, 0);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[cell] = disease::DiseaseCell::new(3, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(3, vec![vec![3, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let building = add_building(&rules, &mut place, "nunnery", 1);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "nunnery")
        .unwrap();
    let index = def
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    place.buildings[building].method_levels[index] = 1;
    place.buildings[building]
        .wage_offers
        .insert("milkers".into(), 100_000);
    let mut economy = state_of(place);
    let named = BTreeMap::from([("fixture".into(), vec![Population::default()])]);
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    assert_eq!(
        economy.places[0].buildings[building].employment[0].workers,
        2
    );
    let job = EmploymentChoice::Job {
        building: u32::try_from(building).unwrap(),
        job: "milkers".into(),
    };
    place_deaths::remove_from_job(
        &rules,
        &mut economy.places[0],
        0,
        &Population::default(),
        Sex::Woman,
        &job,
    )
    .unwrap();
    assert_eq!(
        economy.places[0].buildings[building].employment[0].workers,
        1
    );
    run_daily_economy(&rules, &mut economy, at(2, 12)).unwrap();
    assert_eq!(
        economy.places[0].buildings[building].employment[0].workers,
        1
    );
    place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    assert_eq!(
        economy.places[0].buildings[building].employment[0].workers,
        2
    );
}
