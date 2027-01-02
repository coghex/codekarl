//! Animals exchanged, returned, sold, or slaughtered for jobs.

use super::*;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};

#[test]
fn a_funded_herd_receives_cattle_before_the_older_job() {
    let rules = herd_rules();
    let mut rules = rules;
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "cattle", 24);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats"]);
    // Enough to pay for all fifteen head it wants.
    spare(&rules, &mut place, THIRD, "oats", 3000);
    want(&rules, &mut place, CLERGY, "oats", 100);
    // Herd animals do not fund orders: the seller needs other surplus to fund its payment want.
    spare(&rules, &mut place, CLERGY, "honey", 1000);
    capacity(&mut rules, &mut place, THIRD, 100_000_000);
    let seller = cattle_farm(&rules, &mut place, 8, &[(CLERGY, 1)]);
    // The buyer's two herds are empty, so its order finds no ox of its own (CK-731): shortfalls 7 and 7.
    let first = cattle_farm(&rules, &mut place, 0, &[(THIRD, 1)]);
    let second = cattle_farm(&rules, &mut place, 0, &[(THIRD, 1)]);
    // Beside its year's fuel, so that no oats go for firewood first.
    place.pops[THIRD].stock[wood(&rules)] += 4;
    let mut state = state_of(place);
    state.order_build(&rules, 0, THIRD, "ox_cart", 0).unwrap();
    let cattle = good(&rules, "cattle");
    let job = &state.places[0].trade.jobs[0];
    assert_eq!(job.stock[wood(&rules)], 4, "the wood was set aside at once");
    assert_eq!(job.animal_lack(0), 1);
    // Its lack and the herds' shortfalls are separate wants of the trader's: 1 + 7 + 7, all in the place's buy orders.
    let orders = daily_market_orders(&rules, &state.places[0]).unwrap();
    assert_eq!(
        (orders.buy_units[cattle], orders.sell_units[cattle]),
        (15, 1)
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
        (1, 0),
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
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals: need,
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    let with_fleece = herd_condition::HerdTransfer::healthy(5, 60_000);
    let without = herd_condition::HerdTransfer::healthy(5, 0);
    assert_eq!(
        trade::place_head(&rules, &mut place, THIRD, 0, with_fleece).unwrap(),
        herd_condition::HerdTransfer::default()
    );
    assert_eq!(
        trade::place_head(&rules, &mut place, THIRD, 0, without).unwrap(),
        herd_condition::HerdTransfer::default()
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
    // The job holds three of its four wood and one head of its trader's own herd.
    assert_eq!(state.places[0].trade.jobs[0].animals[0], 1);
    assert_eq!(head(&state.places[0], farm), 3);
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
        4,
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

/// The held job of animals that found no room when they arrived at `since`, as a contract or an expedition makes it.
fn held_on_arrival(rules: &Rules, species: usize, heads: u64, fleece: u64, since: u64) -> Job {
    let mut animals = vec![0; rules.herd_species.len()];
    animals[species] = heads;
    let name = rules.herd_species[species].animal.clone();
    Job {
        number: 1,
        pop: u32::try_from(THIRD).unwrap(),
        kind: JobKind::Held {
            origin: animals.clone(),
        },
        made: since,
        need_goods: vec![0; rules.goods.len()],
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals,
        fleece: (fleece > 0).then_some((name, fleece)).into_iter().collect(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: Some(since),
    }
}

/// A place whose trader has a full herd of ten cattle and five more on offer since `since`.
fn five_held_beside_a_full_herd(rules: &Rules, since: u64) -> (EconomyState, usize) {
    let mut place = place(rules, 3);
    let farm = cattle_farm(rules, &mut place, 10, &[(THIRD, 1)]);
    place
        .trade
        .jobs
        .push(held_on_arrival(rules, 0, 5, 0, since));
    let mut state = state_of(place);
    state.trade.jobs = 1;
    (state, farm)
}

#[test]
fn held_cattle_join_their_holders_herd_when_it_gets_room() {
    let rules = herd_rules();
    let since = hours(at(2, 0));
    let date = |hour: u64| GameTime::from_hours(hour).date().unwrap();
    let (mut state, farm) = five_held_beside_a_full_herd(&rules, since);
    run_trade_hour(&rules, &mut state, date(since + 1)).unwrap();
    assert_eq!(state.places[0].trade.offered(THIRD, 0), 5, "no room");
    state.places[0].buildings[farm].herds[0] = 7;
    run_trade_hour(&rules, &mut state, date(since + 2)).unwrap();
    assert_eq!(head(&state.places[0], farm), 10, "three joined the herd");
    assert_eq!(
        state.places[0].trade.offered(THIRD, 0),
        2,
        "two stay on offer"
    );
    // Their time runs from the hour they were first held.
    let slaughter = since + rules.held_animal_hours;
    run_trade_hour(&rules, &mut state, date(slaughter - 1)).unwrap();
    assert_eq!(state.places[0].trade.offered(THIRD, 0), 2);
    run_trade_hour(&rules, &mut state, date(slaughter)).unwrap();
    let place = &state.places[0];
    assert!(place.trade.jobs.is_empty());
    assert_eq!(head(place, farm), 10);
    assert_eq!(place.pops[THIRD].stock[good(&rules, "beef")], 440);
}

#[test]
fn held_cattle_join_a_herd_with_room_in_the_hour_their_time_runs_out() {
    let rules = herd_rules();
    let since = hours(at(2, 0));
    let date = |hour: u64| GameTime::from_hours(hour).date().unwrap();
    let (mut state, farm) = five_held_beside_a_full_herd(&rules, since);
    state.places[0].buildings[farm].herds[0] = 5;
    run_trade_hour(&rules, &mut state, date(since + rules.held_animal_hours)).unwrap();
    let place = &state.places[0];
    assert_eq!(head(place, farm), 10);
    assert!(place.trade.jobs.is_empty());
    assert_eq!(
        place.pops[THIRD].stock[good(&rules, "beef")],
        0,
        "none killed"
    );
}

#[test]
fn held_sheep_take_their_share_of_the_fleece_into_the_herd() {
    let mut rules = herd_rules();
    let sheep = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .unwrap();
    let mut place = place(&rules, 3);
    let farm = cattle_farm(&rules, &mut place, 0, &[(THIRD, 1)]);
    // The farm's one level keeps sheep and not cattle.
    let definition = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    definition
        .herds
        .insert("sheep".to_owned(), HerdCapacity { maximum: 10 });
    for method in &mut definition.methods {
        if method.herding.is_some() {
            method.herding = Some("sheep".to_owned());
        }
    }
    place.buildings[farm].herds[sheep] = 7;
    let since = hours(at(2, 0));
    place
        .trade
        .jobs
        .push(held_on_arrival(&rules, sheep, 5, 60_000, since));
    let mut state = state_of(place);
    state.trade.jobs = 1;
    let next = GameTime::from_hours(since + 1).date().unwrap();
    run_trade_hour(&rules, &mut state, next).unwrap();
    let place = &state.places[0];
    assert_eq!(place.buildings[farm].herds[sheep], 10);
    assert_eq!(place.buildings[farm].recipe_state.fleece["sheep"], 36_000);
    assert_eq!(place.trade.jobs[0].animals[sheep], 2);
    assert_eq!(place.trade.jobs[0].fleece["sheep"], 24_000);
}

/// Herd rules under which a farm level keeps at most 25 cattle and 17 by its standard.
fn roomy_herd_rules() -> Rules {
    let mut rules = herd_rules();
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let herds = &mut farm.unwrap().herds;
    herds.insert("cattle".to_owned(), HerdCapacity { maximum: 25 });
    rules
}

#[test]
fn ck886_one_arrival_is_averaged_once_past_the_standard_level() {
    let rules = roomy_herd_rules();
    let arrive = |points: u32, starving: u32, arriving| {
        let mut place = place(&rules, 3);
        let farm = cattle_farm(&rules, &mut place, 16, &[(THIRD, 1)]);
        let standing = herd_condition::Condition {
            points,
            starving,
            ..Default::default()
        };
        place.buildings[farm]
            .recipe_state
            .conditions
            .set(0, standing);
        let left = trade::place_head(&rules, &mut place, THIRD, 0, arriving).unwrap();
        assert_eq!(left, herd_condition::HerdTransfer::default());
        (place, farm)
    };
    let of = herd_condition::HerdTransfer::standing;
    let (place, farm) = arrive(490_000, 0, of(2, 0, 580_000, 0));
    assert_eq!(head(&place, farm), 18);
    assert_eq!(
        place.buildings[farm].recipe_state.conditions.of(0).points,
        500_000
    );
    assert_eq!(place.counters.current.losses, 0);
    // Two parts of a death make one, which is a loss of the place and its owner.
    let (place, farm) = arrive(200_000, 1_300_000, of(2, 0, 200_000, 1_300_000));
    let condition = place.buildings[farm].recipe_state.conditions.of(0);
    assert_eq!((head(&place, farm), condition.starving), (17, 100_000));
    assert_eq!(condition.starved, 1);
    let lost = &place.counters.current.lost;
    assert_eq!(
        (lost[good(&rules, "cattle")], lost.iter().sum::<u64>()),
        (1, 1)
    );
    assert_eq!(place.pops[THIRD].counters.current.losses, 1);
}

#[test]
fn ck886_held_animals_give_the_wool_that_has_grown_on_them() {
    let mut rules = herd_rules();
    fixtures::shear_cattle(&mut rules);
    let since = hours(at(2, 0));
    let date = GameTime::from_hours(since + rules.held_animal_hours)
        .date()
        .unwrap();
    for (points, beef) in [(1_000_000, 1100), (500_000, 825)] {
        let mut place = place(&rules, 3);
        let mut job = held_on_arrival(&rules, 0, 5, 60_000, since);
        let condition = herd_condition::Condition {
            points,
            ..Default::default()
        };
        job.conditions.set(0, condition);
        place.trade.jobs.push(job);
        let mut state = state_of(place);
        state.trade.jobs = 1;
        run_trade_hour(&rules, &mut state, date).unwrap();
        let place = &state.places[0];
        assert!(place.trade.jobs.is_empty());
        let stock = ["beef", "wool"].map(|id| place.pops[THIRD].stock[good(&rules, id)]);
        assert_eq!(stock, [beef, 7]);
    }
}

#[test]
fn ck886_a_save_must_know_the_last_day_at_home_and_any_day_away() {
    use herd_condition::Condition;
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    let farm = cattle_farm(&rules, &mut place, 5, &[(THIRD, 1)]);
    let state = state_of(place);
    let fed = |fed_on, new_here| Condition {
        fed_on,
        new_here,
        ..Default::default()
    };
    let loads = |condition: Option<Condition>, hour: u8, change: fn(&mut BuildingState)| {
        let mut state = state.clone();
        let building = &mut state.places[0].buildings[farm];
        if let Some(condition) = condition {
            building.recipe_state.conditions.set(0, condition);
        }
        change(building);
        let state = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        validate_trade_state_at(&rules, &state, hours(at(10, hour))).is_ok()
    };
    let same: fn(&mut BuildingState) = |_| {};
    let (ninth, tenth) = (fed(7_680_309, false), fed(7_680_310, false));
    // A save at noon has yet to feed them, and one at the hour after has fed them.
    for (hour, last, other) in [(9, ninth, tenth), (12, ninth, tenth), (13, tenth, ninth)] {
        assert!(loads(Some(last), hour, same), "{hour}");
        assert!(!loads(Some(other), hour, same), "{hour}");
    }
    assert!(!loads(None, 9, same), "no record at all");
    assert!(!loads(Some(fed(7_680_301, false)), 9, same), "long unfed");
    // Animals that have come home since keep the day on which they left, and those of a new start have none.
    assert!(loads(Some(fed(7_680_301, true)), 9, same));
    assert!(loads(Some(fed(0, true)), 9, same));
    assert!(!loads(Some(fed(7_680_310, true)), 9, same), "not yet");
    let wrong: [fn(&mut BuildingState); 6] = [
        |b| b.herd_death_carries[0] = 12_000,
        |b| b.herd_birth_carries[0] = 1_000_000_000_000,
        |b| b.herd_birth_carries[1] = 1,
        |b| b.herd_death_carries.truncate(1),
        |b| b.herds.truncate(1),
        |b| b.herds[0] = 0,
    ];
    for (case, change) in wrong.into_iter().enumerate() {
        assert!(!loads(Some(ninth), 9, change), "{case}");
    }
    assert!(loads(Some(ninth), 9, |b| b.herd_death_carries[0] = 11_999));
    // The last hour of the calendar is an hour like others, and a check without an hour knows no day.
    let mut state = state.clone();
    let conditions = &mut state.places[0].buildings[farm].recipe_state.conditions;
    conditions.set(0, ninth);
    assert!(validate_trade_state(&rules, &state).is_ok());
    assert!(validate_trade_state_at(&rules, &state, trade::last_hour()).is_err());
}
