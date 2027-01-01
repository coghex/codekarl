//! Vehicle orders, construction stock, wages, and ownership.

use super::*;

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
fn ck519_waiting_collection_ledger_tracks_real_job_stock() {
    let rules = herd_rules();
    let mut state = state_of(place(&rules, 3));
    let good = wood(&rules);
    state.places[0].pops[PEASANT].stock[good] = 0;
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(10, 5)))
        .unwrap();
    state.places[0].pops[PEASANT].stock[good] = 2;
    let good_key = u32::try_from(good).unwrap();
    state.places[0].pops[PEASANT]
        .consumption
        .stock_spoilage
        .set(good_key, 600_000);
    let place = &mut state.places[0];
    let before = total_stored_goods(&rules, place).unwrap();
    let prices = place.prices_milli.clone();
    trade::take_waiting(&rules, place, &prices).unwrap();
    let after = total_stored_goods(&rules, place).unwrap();
    let segment = daily_ledger::waiting_collection(before, after).unwrap();
    assert_eq!(segment.left["waiting-job collections"][good], 2);
    assert_eq!(place.trade.jobs[0].stock[good], 2);
    assert_eq!(
        place.pops[PEASANT].consumption.stock_spoilage.get(good_key),
        0
    );
    assert_eq!(
        place.trade.job_spoilage[&place.trade.jobs[0].number].get(good_key),
        600_000
    );
    assert!(segment.reconciles());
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

/// A currach ordered by a pop that holds all of its materials, the four hides so old that the next noon's spoilage takes one of them.
fn currach_job_with_old_hides(rules: &Rules) -> EconomyState {
    let mut place = place(rules, 3);
    place.pops[PEASANT].culture = "ulaid".to_owned();
    place.pops[PEASANT].stock[wood(rules)] = 4;
    let hides = good(rules, "hides");
    place.pops[PEASANT].stock[hides] = 4;
    place.pops[PEASANT]
        .consumption
        .stock_spoilage
        .set(u32::try_from(hides).unwrap(), 999_000);
    tests::prepare_test_people(&mut place);
    let mut state = state_of(place);
    state
        .order_build(rules, 0, PEASANT, "currach", hours(at(10, 5)))
        .unwrap();
    let trade = &state.places[0].trade;
    assert!(trade.jobs[0].ready());
    assert_eq!(
        trade.job_spoilage[&trade.jobs[0].number].get(u32::try_from(hides).unwrap()),
        999_000,
        "the hides brought their age to the job"
    );
    state
}

/// The place's noon spoilage pass: what it reports lost from the job's stock, as `(good, units)`.
fn job_losses_at_noon(rules: &Rules, state: &mut EconomyState) -> Vec<(u32, u64)> {
    let number = state.places[0].trade.jobs[0].number;
    spoilage::spoil_place(rules, &mut state.places[0], &mut state.contracts)
        .unwrap()
        .travelling
        .iter()
        .filter(|entry| entry.holding == daily_ledger::SpoilageHolding::Job(number))
        .map(|entry| (entry.good, entry.amount))
        .collect()
}

#[test]
fn started_build_keeps_its_materials_and_their_ages_through_the_noon_spoilage() {
    let rules = herd_rules();
    let mut state = currach_job_with_old_hides(&rules);
    run_trade_hour(&rules, &mut state, at(10, 5)).unwrap();
    assert!(
        state.places[0].trade.jobs[0].hands.is_some(),
        "it has started"
    );
    validate_trade_state(&rules, &state).unwrap();
    let before = state.places[0].trade.clone();
    let lost = job_losses_at_noon(&rules, &mut state);
    let after = &state.places[0].trade;
    // Compared together, so a failure shows the loss and the refused save it causes.
    assert_eq!(
        (
            &after.jobs[0].stock,
            &after.job_spoilage,
            lost,
            validate_trade_state(&rules, &state).map_err(|error| error.to_string()),
        ),
        (
            &before.jobs[0].stock,
            &before.job_spoilage,
            Vec::new(),
            Ok(())
        )
    );
}

#[test]
fn started_build_rule_leaves_a_waiting_jobs_materials_spoiling() {
    let rules = herd_rules();
    let mut state = currach_job_with_old_hides(&rules);
    assert!(state.places[0].trade.jobs[0].hands.is_none());
    let hides = good(&rules, "hides");
    let key = u32::try_from(hides).unwrap();
    assert_eq!(job_losses_at_noon(&rules, &mut state), [(key, 1)]);
    let trade = &state.places[0].trade;
    assert_eq!(trade.jobs[0].stock[hides], 3);
    assert_eq!(
        trade.job_spoilage[&trade.jobs[0].number].get(key),
        340,
        "four hides at 335 a day on top of 999,000, less the unit lost"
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
fn ck519_hired_job_start_preserves_place_held_stock() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood"]);
    only_workers(&mut place, CLERGY, 5);
    farm_workers(&rules, &mut place, CLERGY, 5);
    // Leave room for the wage and make oats the payer's only available food.
    place.pops[CLERGY].stock.fill(0);
    place.pops[PEASANT].stock.fill(0);
    spare(&rules, &mut place, PEASANT, "oats", 5);
    let oats = good(&rules, "oats");
    let age_per_unit = 1_000_u128;
    let source_units = place.pops[PEASANT].stock[oats];
    place.pops[PEASANT].consumption.stock_spoilage.set(
        u32::try_from(oats).unwrap(),
        u128::from(source_units) * age_per_unit,
    );
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    tests::prepare_test_people(&mut place);
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(14, 8)))
        .unwrap();
    assert!(
        state.places[0].trade.jobs[0].ready(),
        "job {:?}",
        state.places[0].trade.jobs[0]
    );
    assert!(
        trade::free_hand_count(&state.places[0], CLERGY).unwrap() > 0,
        "no free hands"
    );
    let wage = u128::from(trade::pop_wage(&rules, &state.places[0], CLERGY)) / 30 + 1;
    assert!(
        trade::wage_goods_with_locks(
            &rules,
            &state.places[0],
            PEASANT,
            CLERGY,
            wage,
            &contracts::PlaceEstateLocks::default()
        )
        .unwrap()
        .is_some(),
        "no wage, source {source_units}, wage {wage}"
    );
    let before = total_stored_goods(&rules, &state.places[0]).unwrap();
    trade::start_ready(
        &rules,
        &mut state.places[0],
        &mut state.trade,
        hours(at(14, 12)),
        true,
    )
    .unwrap();
    let after = total_stored_goods(&rules, &state.places[0]).unwrap();
    assert!(
        !state.places[0].trade.jobs[0]
            .hands
            .as_ref()
            .unwrap()
            .paid
            .is_empty()
    );
    let paid = state.places[0].trade.jobs[0].hands.as_ref().unwrap().paid[0].1;
    assert_eq!(
        state.places[0].pops[CLERGY]
            .consumption
            .stock_spoilage
            .get(u32::try_from(oats).unwrap()),
        u128::from(paid) * age_per_unit
    );
    assert_eq!(
        state.places[0].pops[PEASANT]
            .consumption
            .stock_spoilage
            .get(u32::try_from(oats).unwrap()),
        u128::from(source_units - paid) * age_per_unit
    );
    assert!(
        daily_ledger::unchanged(daily_ledger::Phase::Consumption, before, after)
            .unwrap()
            .reconciles()
    );
}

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
    tests::prepare_test_people(&mut place);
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
fn a_vehicle_finished_for_a_pop_with_nobody_left_passes_to_the_churchs_owner() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    settle_the_rest(&rules, &mut place, &["hardwood"]);
    only_workers(&mut place, CLERGY, 5);
    spare(&rules, &mut place, PEASANT, "oats", 5);
    place.pops[CLERGY].stock[good(&rules, "oats")] = 0;
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let church = add_building(&rules, &mut place, "monastery", 1);
    own(&mut place, church, CLERGY, 1);
    tests::prepare_test_people(&mut place);
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(10, 5)))
        .unwrap();
    run_trade_hour(&rules, &mut state, at(10, 5)).unwrap();
    let hands = state.places[0].trade.jobs[0].hands.as_ref().unwrap();
    assert_eq!(hands.pop as usize, CLERGY, "hired");
    leave_nobody(&mut state.places[0], PEASANT);
    run_trade_hour(&rules, &mut state, at(10, 9)).unwrap();
    let trade = &state.places[0].trade;
    assert!(trade.jobs.is_empty());
    assert_eq!(trade.held(CLERGY), 0, "the hands are released");
    let vehicles: Vec<_> = trade.vehicles.iter().map(|v| (v.pop, v.free)).collect();
    assert_eq!(vehicles, [(u32::try_from(CLERGY).unwrap(), true)]);
    validate_trade_state(&rules, &state).unwrap();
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
    tests::prepare_test_people(&mut place);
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

/// The payer's oats lie in the second of two storehouses (CK-831).
#[test]
fn a_hired_builder_is_paid_out_of_a_second_account() {
    let rules = herd_rules();
    let oats = good(&rules, "oats");
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood"]);
    only_workers(&mut place, CLERGY, 5);
    farm_workers(&rules, &mut place, CLERGY, 5);
    place.pops[CLERGY].stock[oats] = 0;
    spare(&rules, &mut place, PEASANT, "oats", 5);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let houses = [0, 1].map(|_| swap_tests::storehouse(&rules, &mut place));
    let units = std::mem::take(&mut place.pops[PEASANT].stock[oats]);
    swap_tests::account(&mut place, houses[1], PEASANT, oats, units);
    tests::prepare_test_people(&mut place);
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(14, 8)))
        .unwrap();
    run_trade_hour(&rules, &mut state, at(14, 8)).unwrap();
    let place = &state.places[0];
    let hands = place.trade.jobs[0].hands.clone().unwrap();
    assert_eq!(hands.pop as usize, CLERGY);
    assert_eq!(hands.paid, [(u32::try_from(oats).unwrap(), 1)]);
    let accounts = place.buildings[houses[1]].storehouse_accounts.as_ref();
    assert_eq!(accounts.unwrap().pops[PEASANT][oats], units - 1);
    assert_eq!(place.pops[CLERGY].stock[oats], 1);
}

#[test]
fn ck886_a_build_whose_animal_starves_stops_and_waits_for_another() {
    let rules = herd_rules();
    let mut state = state_of(place(&rules, 3));
    state.places[0].pops[PEASANT].stock[wood(&rules)] = 2;
    let now = hours(at(10, 5));
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", now)
        .unwrap();
    // The cart is to be drawn by one ox, which has all but starved.
    let job = &mut state.places[0].trade.jobs[0];
    (job.need_animals[0], job.animals[0]) = (1, 1);
    job.conditions.set(
        0,
        herd_condition::Condition {
            points: 10_000,
            ..Default::default()
        },
    );
    run_trade_hour(&rules, &mut state, at(10, 5)).unwrap();
    assert!(state.places[0].trade.jobs[0].hands.is_some());
    assert_eq!(state.places[0].trade.held(PEASANT), 1);
    let noon = at(10, 12);
    let access = grazing::GrazingAccess::all_open();
    let grass = grazing::allot(&rules, &state.places[0], noon, access).unwrap();
    let hunger = grazing::feed(&rules, &mut state.places[0], &grass, noon).unwrap();
    // It is counted apart from those of the herds.
    assert_eq!((hunger.held[0], hunger.starved[0]), (1, 0));
    run_trade_hour(&rules, &mut state, noon).unwrap();
    let place = &state.places[0];
    assert!(place.trade.vehicles.is_empty());
    assert!(place.trade.jobs[0].hands.is_none());
    assert_eq!(place.trade.jobs[0].animal_lack(0), 1);
    assert_eq!(place.trade.held(PEASANT), 0);
    assert!(place.trade.jobs[0].conditions.valid(
        &place.trade.jobs[0].animals,
        herd_condition::Fed::Home(7_680_310)
    ));
}
