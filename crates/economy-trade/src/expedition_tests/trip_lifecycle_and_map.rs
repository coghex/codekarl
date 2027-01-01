//! Dispatch splitting, roster reload, map markers, noon turnarounds, and mid-trip saves.

use super::*;

#[test]
fn ck518_dispatch_splits_waiting_job_age_between_cargo_and_supplies() {
    let mut rules = herd_rules();
    let oats = good(&rules, "oats");
    rules.goods[oats].spoil_ppm = 500_000;
    let key = u32::try_from(oats).unwrap();
    let mut state = two_places(&mut rules);
    let pop = &mut state.places[0].pops[PEASANT];
    pop.stock.fill(0);
    pop.stock[oats] = 2;
    pop.consumption.stock_spoilage.set(key, 500_000);
    let mut plan = the_plan(&rules, 100, 100);
    plan.cargo.fill(0);
    plan.wanted.fill(0);
    plan.supplies.fill(0);
    plan.cargo[oats] = 1;
    plan.supplies[oats] = 1;
    let made = hours(at(10, 5));
    state.order_trade(&rules, 0, PEASANT, plan, made).unwrap();
    let prices = state.places[0].prices_milli.clone();
    trade::take_waiting(&rules, &mut state.places[0], &prices).unwrap();
    trade::start_ready(&rules, &mut state.places[0], &mut state.trade, made, true).unwrap();
    let trip = &state.places[0].trade.expeditions[0];
    assert_eq!(trip.food.supply_spoilage.get(key), 250_000);
    assert_eq!(trip.cargo_spoilage.get(key), 250_000);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut restored = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(restored.places[0].trade, state.places[0].trade);
    let first = ck_economy::internal::spoilage::spoil_place(
        &rules,
        &mut restored.places[0],
        &mut restored.contracts,
    )
    .unwrap();
    assert!(!first.travelling.iter().any(|entry| entry.good == key));
    let trip = &restored.places[0].trade.expeditions[0];
    assert_eq!(trip.food.supply_spoilage.get(key), 750_000);
    assert_eq!(trip.cargo_spoilage.get(key), 750_000);
    expedition::feed(&rules, &mut restored.places[0], made + 13).unwrap();
    let second = ck_economy::internal::spoilage::spoil_place(
        &rules,
        &mut restored.places[0],
        &mut restored.contracts,
    )
    .unwrap();
    assert!(second.travelling.iter().any(|entry| entry.holding
        == daily_ledger::SpoilageHolding::Cargo(1)
        && entry.good == key
        && entry.amount == 1));
    assert_eq!(restored.places[0].trade.expeditions[0].cargo[oats], 0);
}

#[test]
fn gathered_planning_roster_survives_reload_before_a_different_hand_leaves() {
    let mut rules = herd_rules();
    let oats = good(&rules, "oats");
    rules.goods[oats].kcal = 1_000;
    rules.food_energy.basal_pm = 1_000;
    rules.food_energy.basal[1][0] = [0, 2_000];
    rules.food_energy.basal[1][1] = [0, 3_000];
    rules.food_energy.expedition_met = 1;
    let mut state = two_places(&mut rules);
    let pop = &mut state.places[0].pops[PEASANT];
    pop.workers = 2;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 1;
    pop.cells.women.adults = 1;
    pop.stock[oats] = 0;
    pop.disease_state = disease::DiseaseStates::default();
    fixtures::seed_planning_cells(&mut state);

    let mut planned = the_plan(&rules, 100, 100);
    planned.people = vec![(u32::try_from(PEASANT).unwrap(), 1)];
    planned.cargo.fill(0);
    planned.wanted.fill(0);
    planned.supplies.fill(0);
    planned.supplies[oats] = 6;
    planned.planning_food =
        food_expedition::planning_roster(&rules, &state.places[0], &planned.people).unwrap();
    planned.planned_food_kcal =
        u128::from(planned.planning_food.burn(&rules.food_energy).unwrap()) * 3;
    assert_eq!(planned.planned_food_kcal, 6_000);
    let mut other = planned.clone();
    other.vehicles = vec![add_vehicle(&mut state, &rules, "ox_cart")];
    other.supplies.fill(0);
    let made = hours(at(10, 5));
    state
        .order_trade(&rules, 0, PEASANT, planned.clone(), made)
        .unwrap();
    state.order_trade(&rules, 0, PEASANT, other, made).unwrap();
    trade::start_ready(&rules, &mut state.places[0], &mut state.trade, made, true).unwrap();
    assert_eq!(state.places[0].trade.expeditions.len(), 1);
    state.places[0].pops[PEASANT].stock[oats] = 6;
    let prices = state.places[0].prices_milli.clone();
    trade::take_waiting(&rules, &mut state.places[0], &prices).unwrap();
    assert!(state.places[0].trade.jobs[0].ready());
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut restored = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(restored.places[0].trade.jobs, state.places[0].trade.jobs);
    trade::start_ready(
        &rules,
        &mut restored.places[0],
        &mut restored.trade,
        made + 1,
        true,
    )
    .unwrap();
    let trip = &restored.places[0].trade.expeditions[1];
    assert_eq!(trip.plan.planning_food, planned.planning_food);
    assert_eq!(trip.plan.planned_food_kcal, planned.planned_food_kcal);
    assert_eq!(trip.supplies[oats], 6);
    assert_eq!(trip.food.burn(&rules.food_energy).unwrap(), 3_000);
    for day in 0..3 {
        expedition::feed(&rules, &mut restored.places[0], made + 13 + day * 24).unwrap();
        let trip = &restored.places[0].trade.expeditions[1];
        assert_eq!(trip.supplies[oats], 6 - 3 * (day + 1).min(2));
        assert_eq!(
            trip.gone,
            day >= 1,
            "the pace changes as soon as supplies run out"
        );
    }
}

#[test]
fn everyone_away_has_no_household_burn_but_keeps_a_return_reserve() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let pop = &mut state.places[0].pops[PEASANT];
    pop.workers = 2;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 2;
    pop.disease_state = disease::DiseaseStates::default();
    fixtures::seed_planning_cells(&mut state);
    let made = hours(at(10, 5));
    state
        .order_trade(&rules, 0, PEASANT, first_noon_plan(&rules, 6, 5), made)
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    let place = &mut state.places[0];
    let all_home = food_energy::all_home_burn(&rules, place, PEASANT).unwrap();
    assert!(all_home > 0);
    let reserve = food_energy::household_target(
        &rules.food_energy,
        0,
        all_home,
        &food_energy::FoodAhead::year(0),
    )
    .unwrap();
    assert_eq!(reserve, u128::from(all_home) * 60);
    let mut ledger = DailyConsumptionLedger::default();
    let mut allowances = vec![vec![0; rules.goods.len()]];
    let meal = food_energy::feed_noon(
        &rules,
        place,
        PEASANT,
        &[],
        &mut allowances,
        &food_energy::FoodAhead::year(0),
        530_000,
        1,
        &mut ledger,
    )
    .unwrap();
    assert_eq!((meal.sustainability, meal.realised), (None, 0));
    assert_eq!(place.pops[PEASANT].consumption.food_part_pm, 1_000);
    assert_eq!(
        births::held_factor(None),
        ck_sim::exact_ratio::ExactRatio::from(1_000)
    );
    for hour in 6..=16 {
        tick(&rules, &mut state, at(10, hour));
    }
    assert!(state.places[0].trade.expeditions.is_empty());
    let home = food_energy::household_burn(&rules, &state.places[0], PEASANT).unwrap();
    assert!(home.cells.iter().any(|cell| cell.burn > 0));
}

#[test]
fn map_icon_names_the_moving_vehicle() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    state
        .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    let expedition = trip_expedition(&state);
    assert_eq!(
        expedition.map_vehicle(&rules),
        Some(kind(&rules, "ox_cart"))
    );
    let mut trip = expedition.clone();
    trip.cargo.fill(0);
    trip.loaded.fill(0);
    trip.reckoned.fill(0);
    trip.groups[0].count = 4;
    trip.vehicles = vehicles(&rules, &["covered_wagon", "ox_cart"]);
    trip.reckoned_mode = Mode::Land;
    assert_eq!(trip.map_vehicle(&rules), Some(kind(&rules, "ox_cart")));
    trip.vehicles = vehicles(&rules, &["currach", "simple_barge"]);
    trip.reckoned_mode = Mode::Water;
    assert_eq!(trip.map_vehicle(&rules), Some(kind(&rules, "simple_barge")));
    trip.vehicles.clear();
    trip.reckoned_mode = Mode::Land;
    assert_eq!(trip.map_vehicle(&rules), None);
}

#[test]
fn map_path_split_uses_the_same_distance_as_the_travelling_position() {
    let mut leg = four_hour_road();
    leg.path = vec![[0, 0], [100, 0], [100, 300]];
    leg.along = vec![0, 100, 400];
    assert_eq!(leg.path_segment(&ratio(1, 2)), Some((1, ratio(1, 3))));
    assert_eq!(
        leg.position(&ratio(1, 2)),
        Some((ratio(100, 1), ratio(100, 1)))
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows the trip and its saved state through arrival, exchange and return."
)]
fn an_expedition_that_arrives_at_11_trades_that_noon_starts_back_and_unloads_in_the_hour_it_comes_home()
 {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let adult_index = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let pop = &mut state.places[0].pops[PEASANT];
    let adults = pop.cells.men.adults;
    let track = pop.disease_state.diseases.get_mut("smallpox").unwrap();
    track.introduction_ppm = 900_000;
    track.cells[adult_index] = disease::DiseaseCell::new(0, adults, 0);
    let (barley, fish, oats) = (
        good(&rules, "barley"),
        good(&rules, "white_fish"),
        good(&rules, "oats"),
    );
    let fish_before = stock(&rules, &state.places[0], PEASANT, "white_fish");
    let made = hours(at(10, 5));
    state
        .order_trade(&rules, 0, PEASANT, first_noon_plan(&rules, 6, 5), made)
        .unwrap();
    assert!(
        !state.places[0].trade.vehicles[0].free,
        "the vehicle is reserved from the moment the job is made"
    );
    // The job is ready at once and starts in the hour it is made; the people are then away and the vehicle is not free.
    tick(&rules, &mut state, at(10, 5));
    assert!(state.places[0].trade.jobs.is_empty());
    assert_eq!(state.places[0].trade.held(PEASANT), 2);
    assert_eq!(
        trip_expedition(&state).groups[0]
            .rows
            .iter()
            .map(|row| row.disease["smallpox"][1])
            .sum::<u64>(),
        1
    );
    fixtures::save_fixture_prices(&mut state);
    state.places[0].market.0.retain(|good, _| {
        *good == u32::try_from(oats).unwrap() || *good == u32::try_from(barley).unwrap()
    });
    state.places[1].market.0.retain(|good, _| {
        *good == u32::try_from(oats).unwrap()
            || *good == u32::try_from(barley).unwrap()
            || *good == u32::try_from(fish).unwrap()
    });
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    state = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut state).unwrap();
    assert_eq!(trip_expedition(&state).phase, Phase::Outbound);
    assert_eq!(trip_expedition(&state).left, made);
    // Six hours of travel: it arrives in the step of 11:00, a whole hour before the noon step.
    for hour in 6..11 {
        tick(&rules, &mut state, at(10, hour));
        assert_eq!(
            trip_expedition(&state).phase,
            Phase::Outbound,
            "hour {hour}"
        );
    }
    tick(&rules, &mut state, at(10, 11));
    assert_eq!(trip_expedition(&state).phase, Phase::Waiting);
    assert_eq!(trip_expedition(&state).arrived, Some(hours(at(10, 11))));
    // The noon's market: the caravan sells 10 barley at ask 500 (5_000) and clergy pays 4 white_fish at
    // the caravan's willing price 1_500 (ceil(5_000 / 1_500) = 4), starting back in the same noon step.
    tick(&rules, &mut state, at(10, 12));
    let expedition = trip_expedition(&state);
    assert_eq!(expedition.phase, Phase::Homeward);
    assert!(expedition.traded);
    assert_eq!((expedition.cargo[fish], expedition.cargo[barley]), (4, 0));
    assert_eq!(
        stock(&rules, &state.places[1], CLERGY, "white_fish"),
        target(&rules, &state.places[1], CLERGY, "white_fish") + 6
    );
    assert_eq!(
        state.places[1].pops[CLERGY].stock[barley],
        target(&rules, &state.places[1], CLERGY, "barley")
    );
    // Five hours back from the noon step: 12, 13, 14, 15 and 16 are the five hours, so it is home in the step of 16:00.
    for hour in 13..16 {
        tick(&rules, &mut state, at(10, hour));
        assert_eq!(state.places[0].trade.expeditions.len(), 1, "hour {hour}");
    }
    assert_eq!(
        state.places[0].market.price(u32::try_from(fish).unwrap()),
        None
    );
    tick(&rules, &mut state, at(10, 16));
    assert_eq!(
        state.places[0].market.price(u32::try_from(fish).unwrap()),
        Some(rules.goods[fish].base_price * 1000)
    );
    assert!(
        state.places[0].trade.expeditions.is_empty(),
        "unloaded in the hour it arrived"
    );
    assert_eq!(
        state.places[0].trade.held(PEASANT),
        0,
        "its people are home"
    );
    assert_eq!(
        state.places[0].pops[PEASANT].disease_state.diseases["smallpox"].cells[adult_index]
            .infected,
        adults
    );
    assert!(
        state.places[0].trade.vehicles[0].free,
        "and its vehicle free that hour"
    );
    // What it brought and what is left of its supplies are in the trader's store, and nothing is lost.
    assert_eq!(
        stock(&rules, &state.places[0], PEASANT, "white_fish"),
        fish_before + 4
    );
    assert!(state.places[0].pops[PEASANT].stock[oats] > 0);
    validate_trade_state(&rules, &state).unwrap();
}

#[test]
fn returning_expedition_offers_a_flagged_worker_a_place() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let farm = add_building(&rules, &mut state.places[0], "farm", 1);
    let farm_slot = u32::try_from(farm).unwrap();
    state.places[0].buildings[farm].method_levels[0] = 1;
    state.places[0].buildings[farm]
        .level_records
        .push(LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: boat_wear::BoatWear::default(),
            paused: false,
            number: 0,
            method: 0,
            ground: None,
            paydays: 0,
            unpaid_work: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        });
    state.places[0].buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 1_000_000);
    state
        .order_trade(
            &rules,
            0,
            PEASANT,
            first_noon_plan(&rules, 6, 5),
            hours(at(10, 5)),
        )
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    let group = &mut state.places[0].trade.expeditions[0].groups[0];
    assert_eq!(group.count, 2);
    let row = group
        .rows
        .iter_mut()
        .find(|row| row.sex == population::Sex::Man)
        .unwrap();
    assert_eq!(row.count, 1);
    row.building = Some(farm_slot);
    row.job = Some("peasant_labour".into());
    row.flagged = 1;
    group.by_building = vec![(farm_slot, 1)];
    for hour in 6..=16 {
        tick(&rules, &mut state, at(10, hour));
    }
    let place = &state.places[0];
    assert!(place.trade.expeditions.is_empty());
    assert_eq!(
        place.buildings[farm].employment[PEASANT].sex_jobs["peasant_labour"].men,
        1
    );
    assert_eq!(
        place.pops[PEASANT].employment[farm],
        place.buildings[farm].employment[PEASANT]
    );
}

/// The monk is of the party's first household. With a labourer in the party the only place goes to the labourer (CK-818).
#[test]
fn ck818_a_party_is_offered_its_old_work_once_everybody_is_home() {
    for with_labourer in [false, true] {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let mut buildings = rules.buildings.iter_mut();
        let farm = buildings.find(|item| item.id == "farm").unwrap();
        for job in farm.methods.iter_mut().flat_map(|method| &mut method.jobs) {
            job.pop_types = vec!["labourer".into(), "clergy".into()];
            job.places = 1;
        }
        let home = &mut state.places[0];
        home.pops[THIRD].kind = "labourer".into();
        let farm = add_building(&rules, home, "farm", 1);
        let farm_slot = u32::try_from(farm).unwrap();
        home.buildings[farm].method_levels[0] = 1;
        fixtures::sync_levels(&rules, &mut home.buildings[farm]);
        home.buildings[farm]
            .wage_offers
            .insert("peasant_labour".into(), 1_000_000);
        let mut plan = first_noon_plan(&rules, 6, 5);
        plan.people = [CLERGY, THIRD]
            .map(|pop| (u32::try_from(pop).unwrap(), 1))
            .to_vec();
        state
            .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
            .unwrap();
        tick(&rules, &mut state, at(10, 5));
        let groups = &mut state.places[0].trade.expeditions[0].groups;
        assert_eq!(groups.len(), 2);
        for group in groups.iter_mut().take(1 + usize::from(with_labourer)) {
            let row = &mut group.rows[0];
            row.building = Some(farm_slot);
            row.job = Some("peasant_labour".into());
            row.flagged = 1;
            group.by_building = vec![(farm_slot, 1)];
        }
        for hour in 6..=16 {
            tick(&rules, &mut state, at(10, hour));
        }
        let place = &state.places[0];
        assert!(place.trade.expeditions.is_empty());
        let hands = [CLERGY, THIRD].map(|pop| place.buildings[farm].employment[pop].workers);
        assert_eq!(hands, if with_labourer { [0, 1] } else { [1, 0] });
    }
}

#[test]
fn one_that_arrives_at_12_waits_for_the_next_noon() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let fish = good(&rules, "white_fish");
    state
        .order_trade(
            &rules,
            0,
            PEASANT,
            first_noon_plan(&rules, 7, 5),
            hours(at(10, 5)),
        )
        .unwrap();
    for hour in 5..=12 {
        tick(&rules, &mut state, at(10, hour));
    }
    // Seven hours from the start at 5:00: its last hour of travel is the noon hour's step, after that noon's exchange.
    let expedition = trip_expedition(&state);
    assert_eq!(expedition.phase, Phase::Waiting);
    assert_eq!(expedition.arrived, Some(hours(at(10, 12))));
    assert!(!expedition.traded, "it has not traded at this noon");
    assert_eq!(expedition.cargo[fish], 0);
    for hour in 13..24 {
        tick(&rules, &mut state, at(10, hour));
    }
    for hour in 0..12 {
        tick(&rules, &mut state, at(11, hour));
        assert_eq!(
            trip_expedition(&state).phase,
            Phase::Waiting,
            "day 11, hour {hour}"
        );
    }
    tick(&rules, &mut state, at(11, 12));
    assert_eq!(trip_expedition(&state).phase, Phase::Homeward);
    assert_eq!(trip_expedition(&state).cargo[fish], 4);
}

#[test]
fn a_moving_trip_ends_its_way_in_the_last_of_its_remaining_hours_counted_from_the_clock() {
    // A start in an hour's own step, one in a noon's daily step, a way with a part of an hour, and an opening trip that left at the clock.
    for (hour, out, opening) in [
        (5, fixed_leg(Mode::Land, 6), false),
        (12, fixed_leg(Mode::Land, 6), false),
        (5, road(6000, (1, 3)), false),
        (8, fixed_leg(Mode::Land, 4), true),
    ] {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let mut plan = first_noon_plan(&rules, 6, 5);
        plan.out = vec![out];
        let mut clock = hours(at(10, hour));
        let made = clock - u64::from(opening);
        state.order_trade(&rules, 0, PEASANT, plan, made).unwrap();
        if opening {
            let place = &mut state.places[0];
            trade::start_ready(&rules, place, &mut state.trade, made, false).unwrap();
            place.trade.expeditions[0].left = clock;
        }
        let (mut outbound, mut homeward, mut arrived) = (Vec::new(), Vec::new(), None);
        loop {
            if let Some(trip) = state.places[0].trade.expeditions.first() {
                let remaining = trip.remaining_hours(&rules).unwrap().ceil().to_integer();
                // A trip that left in the clock's own hour moves from the next.
                let last =
                    clock + u64::try_from(remaining).unwrap() - u64::from(trip.left != clock);
                match trip.phase {
                    Phase::Outbound => outbound.push(last),
                    Phase::Waiting => arrived = trip.arrived,
                    Phase::Homeward => homeward.push(last),
                }
            }
            tick(&rules, &mut state, date_of(clock));
            if state.places[0].trade.expeditions.is_empty() {
                break;
            }
            clock += 1;
        }
        let arrived = arrived.unwrap();
        assert_eq!(outbound, vec![arrived; outbound.len()], "out from {hour}");
        assert_eq!(homeward, vec![clock; homeward.len()], "home from {hour}");
        assert!(outbound.len() > 2 && homeward.len() > 2);
    }
}

#[test]
fn the_hours_behind_a_trip_going_home_are_the_hours_it_has_moved() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let mut plan = first_noon_plan(&rules, 6, 5);
    // A way of more than one leg that does not end on the hour.
    plan.back = vec![fixed_leg(Mode::Land, 1), road(3000, (1, 3))];
    let left = hours(at(10, 5));
    state.order_trade(&rules, 0, PEASANT, plan, left).unwrap();
    let (mut behind, mut paces) = (Vec::new(), Vec::new());
    for hour in left..left + 24 {
        tick(&rules, &mut state, date_of(hour));
        let Some(trip) = state.places[0].trade.expeditions.first() else {
            break;
        };
        if trip.phase == Phase::Homeward {
            behind.push(trip.hours_behind(&rules).unwrap());
            paces.push(trip.pace_pm);
        }
    }
    // It turns for home at noon and moves in that same hour, so its first homeward clock has one hour behind it.
    assert_eq!(behind, (1..=behind.len() as u64).collect::<Vec<_>>());
    assert!(behind.len() > 2 && paces.iter().all(|pace| *pace == paces[0]));
}

#[test]
fn a_game_saved_at_any_hour_of_the_trip_and_loaded_goes_on_as_the_unbroken_game_would() {
    // Both arrival hours (a way out of 6 hours arrives at 11:00 and one of 7 at 12:00), saved at every hour of the trip, before the
    // first noon, between its noons and after the trade.
    for out in [6_u64, 7] {
        for save_hour in 5..=23_u8 {
            let mut rules = herd_rules();
            let mut unbroken = two_places(&mut rules);
            unbroken
                .order_trade(
                    &rules,
                    0,
                    PEASANT,
                    first_noon_plan(&rules, out, 5),
                    hours(at(10, 5)),
                )
                .unwrap();
            for hour in 5..=save_hour {
                tick(&rules, &mut unbroken, at(10, hour));
            }
            // Saved and loaded in the middle of the trip, the position and its fractions included.
            fixtures::save_fixture_prices(&mut unbroken);
            let mut bytes = Vec::new();
            unbroken.encode(&mut bytes).unwrap();
            let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
            rehydrate_market_prices(&rules, &mut loaded).unwrap();
            assert_eq!(loaded, unbroken);
            validate_trade_state(&rules, &loaded).unwrap();
            for day in [10_u8, 11] {
                for hour in 0..24 {
                    if day == 10 && hour <= save_hour {
                        continue;
                    }
                    tick(&rules, &mut unbroken, at(day, hour));
                    tick(&rules, &mut loaded, at(day, hour));
                    assert_eq!(
                        loaded, unbroken,
                        "day {day} hour {hour}, out {out}, saved at {save_hour}"
                    );
                }
            }
            assert!(
                unbroken.places[0].trade.expeditions.is_empty(),
                "it is home by the end of day 11"
            );
        }
    }
}
