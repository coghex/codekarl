//! Opening market caravans, upkeep reservations, and return-capacity tests.

use super::*;

#[test]
fn ck477_opening_market_trades_once_then_sends_a_partly_filled_caravan_home() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let barley = good(&rules, "barley");
    let fish = good(&rules, "white_fish");
    let pool = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    pool.market_capacity_ml_per_unit =
        5 * (rules.goods[barley].volume_ml + rules.goods[fish].volume_ml);
    pool.market_capacity_g_per_unit =
        5 * (rules.goods[barley].weight_g + rules.goods[fish].weight_g);
    let mut plan = the_plan(&rules, 6, 5);
    plan.wanted[fish] = 4;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    market::run_opening_market(
        &rules,
        &mut state,
        &prices,
        &BTreeMap::new(),
        hours(at(10, 12)),
    )
    .unwrap();
    let trip = &state.places[0].trade.expeditions[0];
    assert_eq!(trip.phase, Phase::Homeward);
    assert!(trip.traded);
    assert!(trip.cargo[fish] > 0 && trip.cargo[fish] < 4);
}

#[test]
fn ck477_a_traded_caravan_short_of_food_continues_home_at_half_pace() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let fish = good(&rules, "white_fish");
    let mut plan = the_plan(&rules, 6, 5);
    plan.supplies.fill(0);
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    market::run_opening_market(
        &rules,
        &mut state,
        &prices,
        &BTreeMap::new(),
        hours(at(10, 12)),
    )
    .unwrap();
    let trip = &mut state.places[0].trade.expeditions[0];
    assert_eq!(trip.phase, Phase::Homeward);
    assert!(trip.traded && trip.cargo[fish] > 0);
    let bought = trip.cargo[fish];
    let full_pace = trip.pace_pm;
    food_expedition::feed_one(&rules, trip, hours(at(10, 18))).unwrap();
    assert!(trip.gone);
    assert_eq!(
        trip.pace_pm,
        full_pace * rules.expedition.no_supplies_pace_pm / 1000
    );
    trade_data::expedition::step(&rules, trip, hours(at(10, 12))).unwrap();
    assert!(trip.traded);
    assert_eq!(
        trip.cargo[fish], bought,
        "the completed market trade stands"
    );
}

#[test]
fn ck477_a_full_caravan_uses_room_freed_by_its_outbound_meals() {
    let mut rules = herd_rules();
    let barley = good(&rules, "barley");
    let oats = good(&rules, "oats");
    let fish = good(&rules, "white_fish");
    // Selling all cargo alone frees less than one fish; the outbound meal makes room.
    rules.goods[barley].weight_g = 1;
    rules.goods[fish].weight_g = 1_000;
    let loaded_g = 10 * rules.goods[barley].weight_g + 8 * rules.goods[oats].weight_g;
    let cart = rules
        .vehicles
        .iter_mut()
        .find(|kind| kind.id == "ox_cart")
        .unwrap();
    cart.carries_g = loaded_g;
    cart.carries_ml = 10_000_000;
    let mut state = two_places(&mut rules);
    let mut plan = the_plan(&rules, 30, 5);
    // The forecast reserves no fish; the market can use room actually freed on the way out.
    plan.back_load = Some(vec![0; rules.goods.len()]);
    assert_eq!(
        10 * rules.goods[barley].weight_g + 8 * rules.goods[oats].weight_g,
        loaded_g
    );
    let start = hours(at(10, 5));
    state.order_trade(&rules, 0, PEASANT, plan, start).unwrap();
    for hour in start..=hours(at(11, 11)) {
        tick(&rules, &mut state, expedition_tests::date_of(hour));
    }
    let trip = &state.places[0].trade.expeditions[0];
    assert_eq!(trip.phase, Phase::Waiting);
    assert!(trip.supplies[oats] < 8, "a meal freed whole-load capacity");
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    let result = market::run_opening_market(
        &rules,
        &mut state,
        &prices,
        &BTreeMap::new(),
        hours(at(11, 12)),
    )
    .unwrap();
    assert!(result.trace.iter().any(|fill| {
        fill.good == barley
            && fill.quantity > 0
            && matches!(
                fill.seller,
                ParticipantKind::Caravan {
                    expedition_number: 1,
                    ..
                }
            )
            && fill
                .payment
                .iter()
                .any(|(good, units)| *good == fish && *units > 0)
    }));
    assert!(state.places[0].trade.expeditions[0].cargo[fish] > 0);
}

fn assert_ck477_settling_keeps_market_membership(rules: &Rules, state: &EconomyState) {
    let membership: Vec<Vec<u32>> = state
        .places
        .iter()
        .map(|place| place.market.0.keys().copied().collect())
        .collect();
    let mut settling = state.clone();
    let iterations = opening::settle_prices(rules, &mut settling, hours(at(10, 5))).unwrap();
    assert!(iterations.iter().any(|count| *count > 1));
    for (place, expected) in settling.places.iter().zip(&membership) {
        assert_eq!(
            place.market.0.keys().copied().collect::<Vec<_>>(),
            *expected
        );
        assert!(place.market.0.values().all(|entry| entry.absent_days == 0));
    }
}

fn assert_ck477_first_live_membership(rules: &Rules, state: &EconomyState, barley_key: u32) {
    // The first live snapshot sees the placed cargo gone from home and present
    // in the buyer's stock. Opening iterations did not age the old membership.
    assert_eq!(state.places[0].market.0[&barley_key].absent_days, 0);
    let mut markets: Vec<_> = state
        .places
        .iter()
        .map(|place| place.market.clone())
        .collect();
    good_market::advance_markets(rules, state, &mut markets, hours(at(10, 13))).unwrap();
    assert_eq!(markets[0].0[&barley_key].absent_days, 1);
    assert!(!markets[0].0[&barley_key].present_today);
    assert!(markets[1].0[&barley_key].present_today);
    assert_eq!(
        markets[1].0[&barley_key].price_milli,
        rules.goods[usize::try_from(barley_key).unwrap()].base_price * 1000
    );
}

fn dispatch_ck477_trial_caravan(rules: &Rules, state: &mut EconomyState) {
    let plan = the_plan(rules, 6, 5);
    state
        .order_trade(rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(rules, state, at(10, hour));
    }
}

#[test]
fn ck477_staged_cargo_makes_an_unknown_food_available_for_a_funded_trial() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let barley = good(&rules, "barley");
    let fish = good(&rules, "white_fish");
    // The pool's dormant farm recipes would otherwise make barley a functional member.
    for definition in &mut rules.buildings {
        for method in &mut definition.methods {
            for recipe in &mut method.recipes {
                if matches!(&recipe.input, RecipeInput::Good(id) if id == "barley") {
                    recipe.input = RecipeInput::Good("oats".into());
                }
            }
        }
    }
    rules
        .diet_profiles
        .insert("clergy".into(), BTreeMap::from([("barley".into(), 1000)]));
    // The only resident barley at home is the cargo placed on the trip.
    for pop in &mut state.places[0].pops {
        pop.stock[barley] = 0;
        pop.consumption.pantry_kcal[barley] = 0;
    }
    state.places[0].pops[PEASANT].stock[barley] = 10;
    for pop in &mut state.places[1].pops {
        pop.stock[barley] = 0;
        pop.consumption.pantry_kcal[barley] = 0;
    }
    state.places[1].pops[CLERGY].stock[fish] = 100;
    let mut entries = vec![
        culture_goods::CultureGood {
            known: true,
            factor_pm: 1000,
            used_year: 0,
            wanted_year: 0,
            arrival: None,
            comparison: None,
            skipped_year: None,
        };
        rules.goods.len()
    ];
    entries[barley].known = false;
    for place in &state.places {
        for pop in &place.pops {
            state
                .culture_goods
                .insert(pop.culture.clone(), entries.clone());
        }
    }
    let mut markets: Vec<_> = state
        .places
        .iter()
        .map(|place| place.market.clone())
        .collect();
    good_market::opening_markets(&rules, &state, &mut markets, hours(at(10, 5))).unwrap();
    for (place, market) in state.places.iter_mut().zip(markets) {
        place.market = market;
    }
    rehydrate_market_prices(&rules, &mut state).unwrap();
    assert!(
        !state.places[1]
            .market
            .0
            .contains_key(&u32::try_from(barley).unwrap())
    );
    let barley_key = u32::try_from(barley).unwrap();
    assert!(state.places[0].market.0[&barley_key].present_today);
    assert_ck477_settling_keeps_market_membership(&rules, &state);
    dispatch_ck477_trial_caravan(&rules, &mut state);
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    let outcome = market::run_opening_market(
        &rules,
        &mut state,
        &prices,
        &BTreeMap::new(),
        hours(at(10, 12)),
    )
    .unwrap();
    let entry = &state.places[1].market.0[&u32::try_from(barley).unwrap()];
    assert_eq!(entry.price_milli, rules.goods[barley].base_price * 1000);
    assert!(entry.present_today);
    assert!(
        outcome.trace.iter().any(|fill| fill.good == barley
            && fill.buyer_place == 1
            && matches!(
                fill.seller,
                ParticipantKind::Caravan {
                    expedition_number: 1,
                    ..
                }
            )
            && matches!(fill.buyer, ParticipantKind::Pop(_))
            && fill.quantity > 0),
        "trial must be funded and traded: {:?}",
        outcome.trace
    );
    assert_ck477_first_live_membership(&rules, &state, barley_key);
}

#[test]
fn ck477_opening_market_keeps_repair_stock_but_sells_unearmarked_surplus() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let fish = good(&rules, "white_fish");
    let dest = &mut state.places[1];
    let monastery = add_building(&rules, dest, "monastery", 1);
    own(dest, monastery, CLERGY, 1);
    // The monks count on this much fish in their monastery, and it keeps it.
    dest.pops[CLERGY].stock[fish] = 0;
    let food_reserve = target(&rules, dest, CLERGY, "white_fish");
    dest.buildings[monastery].stock[fish] = food_reserve + 10;
    dest.buildings[monastery]
        .recipe_state
        .pantry_milli
        .insert("white_fish".into(), 500);
    dest.buildings[monastery]
        .condition
        .repair_reserve
        .entry(building_condition::RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(fish).unwrap(),
            building_condition::RepairReserveLot::new(8500, 500, 8).unwrap(),
        );
    let locks =
        contracts::PlaceEstateLocks::snapshot(dest, &contracts::ContractBook::default()).unwrap();
    let book = market::PlaceDay::new_with_locks(
        &rules,
        dest,
        &dest.prices_milli,
        vec![],
        None,
        locks,
        None,
    )
    .unwrap();
    let missing = u64::try_from(book.book.raw_position(CLERGY, fish).want).unwrap();
    dest.pops[CLERGY].stock[fish] = missing;
    let mut plan = the_plan(&rules, 6, 5);
    plan.wanted[fish] = 10;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let locks = contracts::PlaceEstateLocks::snapshot(&state.places[1], &state.contracts).unwrap();
    let view = locks.supply_view(&state.places[1], &rules).unwrap();
    let (orders, pop_orders) =
        daily_market_orders_with_pop_orders(&rules, &state.places[1], &view, None, Some(&locks))
            .unwrap();
    assert_eq!(view.buildings[monastery].stock[fish], food_reserve + 2);
    assert_eq!(orders.sell_units[fish], 2);
    assert_eq!(pop_orders[CLERGY].buy_orders[good(&rules, "barley")], 10);
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    let outcome = market::run_opening_market(
        &rules,
        &mut state,
        &prices,
        &BTreeMap::new(),
        hours(at(10, 12)),
    )
    .unwrap();
    let trip = &state.places[0].trade.expeditions[0];
    assert_eq!(
        trip.cargo[fish], 2,
        "only the unearmarked surplus was sold; trace={:?}",
        outcome.trace
    );
    assert_eq!(
        state.places[1].buildings[monastery].stock[fish],
        food_reserve + 8
    );
    assert_eq!(
        state.places[1].buildings[monastery]
            .recipe_state
            .pantry_milli["white_fish"],
        500
    );
}

#[test]
fn ck477_prices_reassign_structural_upkeep_and_repair_without_spending_stock() {
    let mut rules = herd_rules();
    let wood = good(&rules, "hardwood");
    let brush = good(&rules, "brushwood");
    rules.building_class_values.insert(
        "wood".into(),
        BTreeMap::from([("hardwood".into(), 1000), ("brushwood".into(), 1000)]),
    );
    let mut home = place(&rules, 1);
    let farm = add_building(&rules, &mut home, "farm", 0);
    own(&mut home, farm, 0, 1);
    home.buildings[farm].units = 5;
    let building_form = home.buildings[farm].form.key().to_owned();
    *rules
        .building_costs
        .get_mut("farm")
        .unwrap()
        .get_mut(&building_form)
        .unwrap() = BuildingCost {
        wood: 300,
        work_days: 1,
        ..BuildingCost::default()
    };
    home.buildings[farm].condition.value = 60_000;
    let mut without_repair = home.clone();
    home.buildings[farm].condition.repair_intent = Some(building_condition::RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::from([(
            "wood".into(),
            building_condition::RepairAmount(ck_sim::exact_ratio::ExactRatio::from(20)),
        )]),
        plan: None,
    });
    let mut low_wood = home.prices_milli.clone();
    low_wood[wood] = 1_000;
    low_wood[brush] = 10_000;
    let mut low_brush = low_wood.clone();
    low_brush[wood] = 10_000;
    low_brush[brush] = 1_000;
    let before = home.clone();
    let with_wood = supply::cached_plan(&rules, &home, farm, &low_wood, "fixture").unwrap();
    let with_brush = supply::cached_plan(&rules, &home, farm, &low_brush, "fixture").unwrap();
    let upkeep = supply::cached_plan(&rules, &without_repair, farm, &low_wood, "fixture").unwrap();
    assert!(
        upkeep.wants[wood] > 0,
        "standing capacity makes upkeep demand"
    );
    assert!(
        with_wood.wants[wood] > upkeep.wants[wood],
        "repair adds demand"
    );
    assert_eq!(with_wood.wants[brush], 0);
    assert!(with_brush.wants[brush] > 0);
    assert_eq!(with_brush.wants[wood], 0);
    assert_eq!(
        home, before,
        "pricing both iterations does not spend the building or its stocks"
    );
    without_repair.buildings[farm].condition.repair_intent =
        home.buildings[farm].condition.repair_intent.clone();
    assert_eq!(without_repair, home);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows the caravan across consecutive market noons. "
)]
fn ck474_caravan_continues_a_pool_limited_trade_next_noon() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let barley = good(&rules, "barley");
    let fish = good(&rules, "white_fish");
    let pool = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    pool.market_capacity_ml_per_unit =
        5 * (rules.goods[barley].volume_ml + rules.goods[fish].volume_ml);
    pool.market_capacity_g_per_unit =
        5 * (rules.goods[barley].weight_g + rules.goods[fish].weight_g);
    let mut plan = the_plan(&rules, 6, 5);
    plan.wanted[fish] = 4;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let before_meal = state.places[0].trade.expeditions[0].food.clone();
    let oats = good(&rules, "oats");
    let before_oats = state.places[0].trade.expeditions[0].supplies[oats];
    state.places[1].pops[CLERGY]
        .consumption
        .stock_spoilage
        .set(u32::try_from(fish).unwrap(), 500_000);
    tick(&rules, &mut state, at(10, 12));
    let trip = &state.places[0].trade.expeditions[0];
    assert_eq!(trip.phase, Phase::Waiting);
    assert!(!trip.traded);
    assert!(trip.received[fish] > 0 && trip.received[fish] < trip.plan.wanted[fish]);
    assert_eq!(
        trip.market_packed_cargo, trip.received_live,
        "a successful admission saves its complete packing"
    );
    assert!(
        trip.received_spoilage.get(u32::try_from(fish).unwrap()) > 0,
        "purchased food retains its seller's age"
    );
    assert_eq!(trip.supplies[oats], before_oats);
    assert_eq!(trip.food, before_meal);
    assert_eq!(state.places[0].trade.away(PEASANT), 2);
    let after_first_food = trip.food.clone();
    let after_first_oats = trip.supplies[oats];
    let stayed = trip.clone();
    let mut decay_rules = rules.clone();
    decay_rules.goods[fish].spoil_ppm = 300_000;
    let mut bought = stayed.clone();
    bought.received[fish] = 2;
    bought.received_live[fish] = 2;
    bought.market_packed_cargo[fish] = 2;
    bought
        .received_spoilage
        .set(u32::try_from(fish).unwrap(), 600_000);
    spoilage::spoil_expedition(&decay_rules, &mut bought).unwrap();
    assert_eq!((bought.received[fish], bought.received_live[fish]), (2, 1));
    assert_eq!(
        bought.received_spoilage.get(u32::try_from(fish).unwrap()),
        200_000
    );
    let mut bought_bytes = Vec::new();
    bought.encode(&mut bought_bytes).unwrap();
    let bought_reload = Expedition::decode(&mut Reader::new(&bought_bytes)).unwrap();
    assert_eq!(bought_reload, bought);
    assert!(bought_reload.assigns_home_appending(
        &decay_rules,
        &bought_reload.received_live,
        &vec![0; rules.goods.len()]
    ));
    let arrival = stayed.arrived.expect("the first arrival is retained");
    let mut ordering = state.clone();
    let mut earlier = stayed.clone();
    earlier.number += 1;
    earlier.arrived = Some(arrival - 1);
    let mut later = stayed.clone();
    later.number += 2;
    later.arrived = Some(arrival + 1);
    ordering.places[0]
        .trade
        .expeditions
        .extend([later, earlier]);
    let visitors = market::stage_visits(&rules, &mut ordering, hours(at(11, 12))).unwrap();
    assert_eq!(
        visitors[1]
            .iter()
            .map(|v| v.expedition.number)
            .collect::<Vec<_>>(),
        vec![stayed.number + 1, stayed.number, stayed.number + 2],
        "a stayed visitor retains its arrival position at the second market"
    );
    let first = trip.received[fish];
    fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut restored = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut restored).unwrap();
    for hour in 13..=23 {
        tick(&rules, &mut state, at(10, hour));
        tick(&rules, &mut restored, at(10, hour));
    }
    for hour in 0..=12 {
        tick(&rules, &mut state, at(11, hour));
        tick(&rules, &mut restored, at(11, hour));
    }
    assert_eq!(state, restored, "the saved stay continues exactly");
    let trip = &state.places[0].trade.expeditions[0];
    assert_eq!(
        trip.phase,
        Phase::Homeward,
        "first noon {first}, second noon {} of {}",
        trip.received[fish],
        trip.plan.wanted[fish]
    );
    assert_eq!(trip.cargo[fish], trip.plan.wanted[fish]);
    assert_eq!(trip.received_live[fish], 0);
    assert_eq!(trip.received[fish], trip.plan.wanted[fish]);
    assert!(trip.supplies[oats] < after_first_oats || trip.food != after_first_food);
    assert_eq!(state.places[0].trade.away(PEASANT), 2);
}

#[test]
fn ck474_return_projection_uses_a_copy_and_refuses_exhausted_supplies() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let plan = the_plan(&rules, 6, 20);
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let trip = state.places[0].trade.expeditions[0].clone();
    let visit = swap::Visit::new(&rules, &state.places[0], 0, trip.clone()).unwrap();
    let prices = state.places[1].prices_milli.clone();
    let before = visit.expedition.clone();
    assert!(market::can_stay(&rules, &prices, &visit, hours(at(10, 12))).unwrap());
    assert_eq!(visit.expedition, before);
    let mut hungry = visit.clone();
    hungry.expedition.supplies.fill(0);
    hungry.expedition.food.pantry_kcal.fill(0);
    assert!(!market::can_stay(&rules, &prices, &hungry, hours(at(10, 12))).unwrap());
    assert_eq!(visit.expedition, trip);

    // Each oat is at most one meal: the second is eaten at the departure noon.
    let oats = good(&rules, "oats");
    let meal = visit.expedition.food.burn(&rules.food_energy).unwrap();
    rules.goods[oats].kcal = meal;
    let mut last_meal = visit.clone();
    last_meal.expedition.supplies.fill(0);
    last_meal.expedition.food.pantry_kcal.fill(0);
    last_meal.expedition.supplies[oats] = 2;
    assert!(!market::can_stay(&rules, &prices, &last_meal, hours(at(10, 12))).unwrap());
    let mut leaving = last_meal.clone();
    leaving.expedition.cargo.clone_from(&leaving.cargo);
    leaving
        .expedition
        .market_appended
        .clone_from(&leaving.cargo);
    leaving
        .expedition
        .market_packed_supplies
        .clone_from(&leaving.expedition.supplies);
    leaving
        .expedition
        .market_departure_supplies
        .clone_from(&leaving.expedition.supplies);
    leaving.expedition.start_back(&rules).unwrap();
    food_expedition::feed_one(&rules, &mut leaving.expedition, hours(at(10, 18))).unwrap();
    let mut home_at = None;
    for hour in hours(at(10, 12))..hours(at(11, 12)) {
        if trade_data::expedition::step(&rules, &mut leaving.expedition, hour).unwrap() {
            home_at = Some(hour);
            break;
        }
    }
    assert!(
        home_at.is_some(),
        "leaving today gets home before the next noon"
    );
    assert!(!leaving.expedition.gone);
    assert_eq!(
        leaving.expedition.supplies[oats], 1,
        "a meal remains aboard"
    );
    last_meal.expedition.supplies[oats] = 3;
    assert!(market::can_stay(&rules, &prices, &last_meal, hours(at(10, 12))).unwrap());
}

#[test]
fn ck474_packed_weight_can_move_the_return_across_an_extra_meal() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let plan = the_plan(&rules, 6, 20);
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let trip = state.places[0].trade.expeditions[0].clone();
    let mut heavy = swap::Visit::new(&rules, &state.places[0], 0, trip).unwrap();
    let oats = good(&rules, "oats");
    let meal = heavy.expedition.food.burn(&rules.food_energy).unwrap();
    rules.goods[oats].kcal = meal;
    heavy.expedition.supplies.fill(0);
    heavy.expedition.supplies[oats] = 3;
    heavy.expedition.food.pantry_kcal.fill(0);
    let mut light = heavy.clone();
    light.cargo.fill(0);
    let prices = state.places[1].prices_milli.clone();
    let now = hours(at(10, 12));
    let mut boundary = None;
    for work in (20_000..=80_000).step_by(500) {
        let leg = Leg {
            mode: Mode::Land,
            terms: vec![Term {
                work: trade_data::expedition::ratio(work, 1),
                speed: Speed::Plain(1_500),
            }],
            fixed: trade_data::expedition::ratio(0, 1),
            delays: Delays::Along,
            key: [0; 4],
            path: Vec::new(),
            along: Vec::new(),
            tide: None,
        };
        light.expedition.plan.back = vec![leg.clone()];
        heavy.expedition.plan.back = vec![leg];
        if market::can_stay(&rules, &prices, &light, now).unwrap()
            && !market::can_stay(&rules, &prices, &heavy, now).unwrap()
        {
            boundary = Some(work);
            break;
        }
    }
    assert!(
        boundary.is_some(),
        "the packed load must move arrival across another noon"
    );
}

#[test]
fn ck474_a_market_with_no_possible_trade_does_not_hold_a_caravan() {
    for case in 0..4 {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        match case {
            0 | 1 => {
                let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
                farm.market_capacity_ml_per_unit = case;
                farm.market_capacity_g_per_unit = case;
            }
            2 => {
                let fish = good(&rules, "white_fish");
                for pop in &mut state.places[1].pops {
                    pop.stock[fish] = 0;
                }
            }
            _ => {
                // Each side alone fits, but the smallest exchange takes 10 L and 8 kg.
                for id in ["barley", "white_fish"] {
                    let item = good(&rules, id);
                    rules.goods[item].volume_ml = 5_000;
                    rules.goods[item].weight_g = 4_000;
                }
                let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
                farm.market_capacity_ml_per_unit = 9_000;
                farm.market_capacity_g_per_unit = 20_000;
            }
        }
        let plan = the_plan(&rules, 6, 5);
        state
            .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
            .unwrap();
        for hour in 5..=12 {
            tick(&rules, &mut state, at(10, hour));
        }
        let trip = &state.places[0].trade.expeditions[0];
        assert_eq!(trip.phase, Phase::Homeward, "market case: {case}");
    }
}

#[test]
fn ck906_synthetic_opening_market_posts_all_surplus_upfront() {
    let mut rules = herd_rules();
    let [oats, barley, herbs, salt] =
        ["oats", "barley", "herbs", "sea_salt"].map(|id| good(&rules, id));
    rules.goods[herbs].base_price = 1;
    for (id, price) in [(oats, 4), (barley, 5)] {
        let item = &mut rules.goods[id];
        item.tags.push("gruel".to_owned());
        item.base_price = price;
        item.kcal = 60_000;
        item.volume_ml = 100;
        item.spoil_ppm = 0;
        item.pop_limit_milli = 1_000_000_000;
    }
    let mut state = two_places(&mut rules);
    rules.diet_profiles.insert(
        "peasant".to_owned(),
        BTreeMap::from([("gruel".to_owned(), 1000)]),
    );
    for kind in ["clergy", "labourer"] {
        rules.diet_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([("honey".to_owned(), 1000)]),
        );
    }
    state.places[0].pops[PEASANT].stock[salt] += 1;
    let mut plan = the_plan(&rules, 6, 5);
    plan.cargo.fill(0);
    plan.cargo[salt] = 1;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let dest = &mut state.places[1];
    small(dest, 5);
    dest.pops[CLERGY].workers = 15;
    dest.pops[CLERGY].cells.men.adults = 15;
    dest.pops[PEASANT].consumption.status_pm = 1000;
    for pop in [PEASANT, CLERGY, THIRD] {
        capacity(&mut rules, dest, pop, 1_000_000_000);
    }
    for (id, price) in [("oats", 4), ("barley", 5), ("herbs", 1)] {
        set_price(&rules, dest, id, price);
    }
    settle_the_rest(&rules, dest, &[]);
    let all_gruel = target(&rules, dest, PEASANT, "oats") + target(&rules, dest, PEASANT, "barley");
    let opening_oats = all_gruel - 5;
    dest.pops[PEASANT].stock[oats] = opening_oats;
    dest.pops[PEASANT].stock[barley] = 0;
    spare(&rules, dest, PEASANT, "herbs", 500);
    // CLERGY offers 10 barley (50 value, larger #1 surplus) and 2 oats (8 value, cheaper #2 surplus).
    // Old round-by-round posting exposed only barley in Round 1, so PEASANT bought [0 oats, 5 barley].
    // Upfront posting exposes both before bidding, so PEASANT prefers cheaper oats first: [2 oats, 3 barley].
    spare(&rules, dest, CLERGY, "barley", 10);
    spare(&rules, dest, CLERGY, "oats", 2);
    dest.pops[CLERGY].consumption.status_pm = 0;
    dest.pops[CLERGY].stock[herbs] = 0;
    dest.pops[THIRD].consumption.status_pm = 0;
    dest.pops[THIRD].stock[herbs] = 0;
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    market::run_opening_market(
        &rules,
        &mut state,
        &prices,
        &BTreeMap::new(),
        hours(at(10, 12)),
    )
    .unwrap();
    let bought_oats = state.places[1].pops[PEASANT].stock[oats] - opening_oats;
    let bought_barley = state.places[1].pops[PEASANT].stock[barley];
    assert_eq!((bought_oats, bought_barley), (2, 3));
}
