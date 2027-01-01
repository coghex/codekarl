//! Neighbour bids, hungry-pop priorities, trade saves, concurrency, and rollback tests.

use super::*;

#[test]
fn neighbour_pop_bids_next_door_and_two_hops_away_refused() {
    // Chain A -- B -- C (each < 4000 m, A and C not direct neighbours).
    // Only A sells oats; B and C both want oats and offer fish.
    // B bids on A's sale and gets oats; C is two hops away and cannot bid on A's sale!
    let mut r = clean_market_rules();
    let oats = good(&r, "oats");
    let mut a = place(&r, 1);
    a.id = "a".into();
    let mut b = place(&r, 1);
    b.id = "b".into();
    let mut c = place(&r, 1);
    c.id = "c".into();
    for pl in [&mut a, &mut b, &mut c] {
        small(pl, 10);
        settle_the_rest(&r, pl, &["oats", "white_fish"]);
        set_price(&r, pl, "oats", 100);
        set_price(&r, pl, "white_fish", 100);
    }
    a.pops[0].consumption.status_pm = 0;
    b.pops[0].consumption.status_pm = 100;
    c.pops[0].consumption.status_pm = 500; // higher status than B, so if eligible C would beat B!
    spare(&r, &mut a, 0, "oats", 5);
    want(&r, &mut a, 0, "white_fish", 20);
    want(&r, &mut b, 0, "oats", 5);
    spare(&r, &mut b, 0, "white_fish", 20);
    want(&r, &mut c, 0, "oats", 5);
    spare(&r, &mut c, 0, "white_fish", 20);
    ample_pool(&mut r, &mut a);

    let neighbours = BTreeMap::from([
        (
            "a".into(),
            vec![NearbyPlace {
                id: "b".into(),
                distance_m: 2000,
            }],
        ),
        (
            "b".into(),
            vec![
                NearbyPlace {
                    id: "a".into(),
                    distance_m: 2000,
                },
                NearbyPlace {
                    id: "c".into(),
                    distance_m: 2000,
                },
            ],
        ),
        (
            "c".into(),
            vec![NearbyPlace {
                id: "b".into(),
                distance_m: 2000,
            }],
        ),
    ]);
    let mut state = fixtures::world(vec![a, b, c]);
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    let c_oats_before = state.places[2].pops[0].stock[oats];
    let outcome = run_noon_market_traced(&r, &mut state, &prices, &neighbours, 0, None).unwrap();
    assert_eq!(outcome.trace.len(), 1);
    assert_eq!(
        outcome.trace[0].buyer_place, 1,
        "direct neighbour B bought from A"
    );
    assert_eq!(
        state.places[2].pops[0].stock[oats], c_oats_before,
        "two-hop C refused"
    );
}

#[test]
fn hungry_pop_bids_only_for_food_and_tiers_precede_gaps() {
    // 1. Hungry pop (< 20 days food) ignores open non-food sale (herbs) even when no food is sold.
    {
        let mut r = clean_market_rules();
        let herbs = good(&r, "herbs");
        let mut p = place(&r, 2);
        small(&mut p, 10);
        settle_the_rest(&r, &mut p, &[]);
        for id in ["oats", "barley", "white_fish", "honey"] {
            p.pops[1].stock[good(&r, id)] = 0; // < 20 days food -> hungry!
        }
        p.pops[1].stock[herbs] = 0; // wants herbs
        p.pops[1].stock[good(&r, "wool")] = 1000; // surplus wool to pay with
        p.pops[0].consumption.status_pm = 0;
        p.pops[1].consumption.status_pm = 100;
        spare(&r, &mut p, 0, "herbs", 50);
        let mut need = vec![0_u64; r.goods.len()];
        need[good(&r, "wool")] = 100;
        p.trade.jobs.push(Job {
            number: 1,
            pop: 0,
            kind: JobKind::Build {
                vehicle: 0,
                trip: None,
                parts: Vec::new(),
            },
            made: 0,
            need_goods: need,
            need_animals: vec![0; r.herd_species.len()],
            stock: vec![0; r.goods.len()],
            animals: vec![0; r.herd_species.len()],
            fleece: BTreeMap::new(),
            conditions: herd_condition::Conditions::default(),
            hands: None,
            given_up: None,
        });
        ample_pool(&mut r, &mut p);
        let fills = run_single(&r, &mut p);
        assert!(
            fills.is_empty(),
            "hungry pop must not bid on non-food herbs"
        );
    }
    // 2. Tiers before gaps: non-hungry pop wants tier-1 oats (small gap) and tier-4 herbs (huge gap),
    //    both open, and buyer only has enough payment for ONE trade -> buys tier-1 oats first!
    {
        let mut r = clean_market_rules();
        let oats = good(&r, "oats");
        let herbs = good(&r, "herbs");
        let salt = good(&r, "white_fish");
        r.goods[oats].base_price = 10;
        r.goods[herbs].base_price = 100;
        r.goods[salt].base_price = 10;
        let mut p = place(&r, 3);
        small(&mut p, 10);
        settle_the_rest(&r, &mut p, &["oats", "herbs", "white_fish"]);
        set_price(&r, &mut p, "oats", 10);
        set_price(&r, &mut p, "herbs", 100);
        set_price(&r, &mut p, "white_fish", 9); // 5 fish are a fair payment for 5 oats
        p.pops[0].consumption.status_pm = 0;
        p.pops[1].consumption.status_pm = 50;
        p.pops[2].consumption.status_pm = 100;
        // Seller 0 sells oats; Seller 1 sells herbs; both want salt.
        spare(&r, &mut p, 0, "oats", 20);
        want(&r, &mut p, 0, "white_fish", 20);
        spare(&r, &mut p, 1, "herbs", 100);
        want(&r, &mut p, 1, "white_fish", 20);
        // Buyer 2 (NOT hungry: holds plenty of barley/honey + most oats):
        // small gap in oats (tier 1: 5 units * 10 = 50), huge gap in herbs (tier 4: 50 units * 100 = 5000).
        want(&r, &mut p, 2, "oats", 5);
        p.pops[2].stock[herbs] = 0;
        spare(&r, &mut p, 2, "white_fish", 1000);
        ample_pool(&mut r, &mut p);
        let fills = run_single(&r, &mut p);
        assert!(!fills.is_empty());
        assert_eq!(
            fills[0].good, oats,
            "necessity tier (oats) precedes larger-gap comfort tier (herbs)"
        );
    }
}

#[test]
fn head_bought_into_herd_and_fuel_in_loads() {
    // Head into herd (payment to seller's building) and fuel in whole loads.
    let mut r = herd_rules();
    let mut p = place(&r, 3);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats"]);
    set_price(&r, &mut p, "cattle", 24);
    set_price(&r, &mut p, "oats", 1);
    spare(&r, &mut p, THIRD, "oats", 1000);
    want(&r, &mut p, CLERGY, "oats", 50);
    spare(&r, &mut p, CLERGY, "honey", 1000);
    capacity(&mut r, &mut p, THIRD, 100_000_000);
    let seller = cattle_farm(&r, &mut p, 8, &[(CLERGY, 1)]);
    let buyer = cattle_farm(&r, &mut p, 4, &[(THIRD, 1)]);
    let oats = good(&r, "oats");
    let before_bld = p.buildings[seller].stock[oats];
    exchange(&r, &mut p);
    assert_eq!(head(&p, seller), 7);
    assert_eq!(head(&p, buyer), 5);
    assert!(p.buildings[seller].stock[oats] > before_bld);
    assert_eq!(p.pops[THIRD].stock[good(&r, "cattle")], 0);
}

#[test]
fn caravan_posts_cargo_bids_receives_what_fits_never_reposts_and_starts_home() {
    let mut r = herd_rules();
    let mut state = two_places(&mut r);
    let (barley, fish) = (good(&r, "barley"), good(&r, "white_fish"));
    // Add a third pop at dest that ALSO wants white_fish so if the caravan reposted received fish
    // it would be bought away; rule 6/13 guarantees received goods are never surplus or posted!
    want(&r, &mut state.places[1], THIRD, "white_fish", 10);
    spare(&r, &mut state.places[1], THIRD, "oats", 100);
    state
        .order_trade(&r, 0, PEASANT, the_plan(&r, 6, 5), hours(at(10, 5)))
        .unwrap();
    for hour in 5..=12 {
        tick(&r, &mut state, at(10, hour));
    }
    let exp = &state.places[0].trade.expeditions[0];
    assert_eq!(exp.phase, Phase::Waiting);
    assert!(exp.received[fish] > 0, "caravan received fish");
    for day in 11..=15 {
        for hour in 0..=12 {
            tick(&r, &mut state, at(day, hour));
        }
        if state.places[0].trade.expeditions[0].phase == Phase::Homeward {
            break;
        }
        for hour in 13..=23 {
            tick(&r, &mut state, at(day, hour));
        }
    }
    let exp = &state.places[0].trade.expeditions[0];
    assert_eq!(exp.phase, Phase::Homeward);
    assert!(exp.traded);
    assert!(exp.cargo[fish] > 0, "caravan received fish");
    assert_eq!(exp.cargo[barley], 0, "caravan sold/handed off its barley");
    assert!(exp.assigns_home(&r, &exp.cargo));
    // Third pop did not receive the caravan's newly bought fish (never reposted).
    assert_eq!(
        stock(&r, &state.places[1], THIRD, "white_fish"),
        target(&r, &state.places[1], THIRD, "white_fish") - 10
    );
}

#[test]
fn save_and_load_keeps_pop_orders_and_next_day_matches_unbroken() {
    let mut r = herd_rules();
    // This replay fixture's fixed fish deficit represents a keeping good.
    let fish = good(&r, "white_fish");
    r.goods[fish].spoil_ppm = 0;
    r.goods[fish].kcal = 1320;
    let mut p = place(&r, 2);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats", "white_fish"]);
    spare(&r, &mut p, 0, "oats", 50);
    want(&r, &mut p, 0, "white_fish", 20);
    spare(&r, &mut p, 1, "white_fish", 50);
    want(&r, &mut p, 1, "oats", 20);
    ample_pool(&mut r, &mut p);
    let mut unbroken = fixtures::world(vec![p]);
    let ids: Vec<String> = r.goods.iter().map(|g| g.id.clone()).collect();
    for pop in &unbroken.places[0].pops {
        unbroken
            .culture_goods
            .entry(pop.culture.clone())
            .or_insert_with(|| {
                culture_goods::opening(
                    &ids,
                    &r.culture_goods["isles"],
                    &culture_goods::Defaults::default(),
                )
            });
    }
    let mut markets = vec![good_market::Market::default(); 1];
    good_market::advance_markets(&r, &unbroken, &mut markets, 0).unwrap();
    unbroken.places[0].market = markets.remove(0);
    rehydrate_market_prices(&r, &mut unbroken).unwrap();
    let day1 = Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    let day2 = Date {
        year: 768,
        month: 1,
        day: 3,
        hour: 12,
    };
    run_daily_economy(&r, &mut unbroken, day1).unwrap();
    // Every pop has saved market_orders from day 1's price step.
    assert!(
        unbroken.places[0]
            .pops
            .iter()
            .all(|pop| pop.consumption.market_orders.is_some())
    );
    let saved_orders: Vec<_> = unbroken.places[0]
        .pops
        .iter()
        .map(|pop| pop.consumption.market_orders.clone())
        .collect();
    // Encode & decode (canonical save/load).
    let mut bytes = Vec::new();
    unbroken.encode(&mut bytes).unwrap();
    let mut reloaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&r, &mut reloaded).unwrap();
    assert!(reloaded.places[0].last_market_orders.is_none());
    let loaded_orders: Vec<_> = reloaded.places[0]
        .pops
        .iter()
        .map(|pop| pop.consumption.market_orders.clone())
        .collect();
    assert_eq!(
        loaded_orders, saved_orders,
        "saved per-pop orders survive load"
    );

    // Next day's market is identical to the unbroken game!
    run_daily_economy(&r, &mut unbroken, day2).unwrap();
    run_daily_economy(&r, &mut reloaded, day2).unwrap();
    unbroken.places[0].last_market_orders = None;
    reloaded.places[0].last_market_orders = None;
    assert_eq!(reloaded, unbroken);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Verifies two independent groups, two visiting caravans, 1-vs-8-thread equality, and group isolation."
)]
fn two_trading_groups_and_caravans_away_from_home_on_1_and_8_threads() {
    // Spec Coverage lines 281–287:
    // - Group A: places 0 & 1 (neighbours < 4000 m), local trade fills.
    // - Group B: place 2 (isolated), local trade fills; pops have status 300 and 700.
    // - Two caravans from home in A (place 0, trader status 500) reaching B at the same hour,
    //   expedition numbers 10 and 20 (10 turns first among equal status, both between 300 and 700).
    // - Run on 1 thread and 8 threads: identical fills, trace order A then B, each caravan once in
    //   home list in number order with loaded goods & Homeward phase.
    // - Doubling every stock in B leaves every trade, price and tally of A unchanged.
    let build = |double_b: bool| -> (Rules, EconomyState, BTreeMap<String, Vec<NearbyPlace>>) {
        let mut r = clean_market_rules();
        let oats = good(&r, "oats");
        let fish = good(&r, "white_fish");
        let barley = good(&r, "barley");
        let honey = good(&r, "honey");
        for g in [oats, fish, barley, honey] {
            r.goods[g].base_price = 100;
            r.goods[g].volume_ml = 100;
            r.goods[g].weight_g = 100;
        }
        let mut a0 = place(&r, 2);
        a0.id = "a0".into();
        let mut a1 = place(&r, 1);
        a1.id = "a1".into();
        let mut b = place(&r, 2);
        b.id = "b".into();
        for pl in [&mut a0, &mut a1] {
            small(pl, 10);
            settle_the_rest(&r, pl, &["oats", "white_fish"]);
            set_price(&r, pl, "oats", 100);
            set_price(&r, pl, "white_fish", 100);
            set_price(&r, pl, "barley", 100);
            set_price(&r, pl, "honey", 100);
        }
        small(&mut b, 10);
        settle_the_rest(&r, &mut b, &["oats", "barley", "honey"]);
        set_price(&r, &mut b, "oats", 92); // two oats are a fair payment for four barley
        set_price(&r, &mut b, "white_fish", 100);
        set_price(&r, &mut b, "barley", 100);
        set_price(&r, &mut b, "honey", 100);
        // Group A: a0 pop 0 (trader, status 500; 6 of its 10 workers are away on caravans, so
        // 4 remain at home -> set fish to 0 so it wants fish at home) sells oats; a1 pop 0 (status 600)
        // buys oats paying fish.
        a0.pops[0].consumption.status_pm = 500;
        a0.pops[1].consumption.status_pm = 100;
        a1.pops[0].consumption.status_pm = 600;
        spare(&r, &mut a0, 0, "oats", 10);
        a0.pops[0].stock[fish] = 0;
        want(&r, &mut a1, 0, "oats", 5);
        spare(&r, &mut a1, 0, "white_fish", 10);
        ample_pool(&mut r, &mut a0);
        ample_pool(&mut r, &mut a1);

        // Group B: pop 0 (status 300) sells barley (wants honey & oats); pop 1 (status 700) buys barley paying honey.
        b.pops[0].consumption.status_pm = 300;
        b.pops[1].consumption.status_pm = 700;
        spare(&r, &mut b, 0, "barley", 50);
        want(&r, &mut b, 0, "honey", 15);
        want(&r, &mut b, 0, "oats", 15);
        want(&r, &mut b, 1, "barley", 5);
        spare(&r, &mut b, 1, "honey", 20);
        if double_b {
            for pop in &mut b.pops {
                for s in &mut pop.stock {
                    *s *= 2;
                }
            }
        }
        ample_pool(&mut r, &mut b);

        // Two caravans from a0 pop 0 (status 500) arriving at B (place 2) at hour 11, numbers 20 and 10
        // (stored out of order in home list to verify sorted staging & number-ordered reinsertion!).
        let make_caravan = |num: u64| {
            let mut plan = the_plan(&r, 1, 1);
            plan.destination = 2;
            plan.vehicles.clear();
            plan.people = vec![(0, 2)];
            plan.cargo = vec![0; r.goods.len()];
            plan.cargo[oats] = 5;
            plan.wanted = vec![0; r.goods.len()];
            plan.wanted[barley] = 4; // two oats
            plan.supplies = vec![0; r.goods.len()];
            Expedition {
                number: num,
                trader: 0,
                plan,
                groups: vec![Group {
                    pop: 0,
                    count: 2,
                    by_building: Vec::new(),
                    rows: vec![away::AwayRow {
                        building: None,
                        job: None,
                        sex: population::Sex::Man,
                        count: 2,
                        flagged: 0,
                        disease: BTreeMap::new(),
                        conditions: BTreeMap::new(),
                        plague: [2, 0, 0, 0],
                    }],
                    paid: Vec::new(),
                }],
                vehicles: Vec::new(),
                cargo: {
                    let mut c = vec![0; r.goods.len()];
                    c[oats] = 5;
                    c
                },
                fleece: BTreeMap::new(),
                conditions: herd_condition::Conditions::default(),
                supplies: vec![0; r.goods.len()],
                food: food_expedition::FoodRoster::default(),
                gone: false,
                fed: None,
                phase: Phase::Waiting,
                traded: false,
                received: vec![0; r.goods.len()],
                received_live: vec![0; r.goods.len()],
                received_spoilage: spoilage::Ages::default(),
                sold: vec![0; r.goods.len()],
                homeward_load: vec![0; r.goods.len()],
                market_packed_cargo: vec![0; r.goods.len()],
                market_packed_supplies: vec![0; r.goods.len()],
                market_appended: vec![0; r.goods.len()],
                market_departure_bought: vec![0; r.goods.len()],
                market_departure_supplies: vec![0; r.goods.len()],
                received_fleece: BTreeMap::new(),
                received_conditions: herd_condition::Conditions::default(),
                cargo_spoilage: spoilage::Ages::default(),
                leg: 0,
                done: trade_data::expedition::ratio(0, 1),
                pace_pm: 1000,
                limiter: Limiter::Walkers,
                reckoned: vec![0; r.goods.len()],
                reckoned_cargo: vec![0; r.goods.len()],
                reckoned_mode: Mode::Land,
                left: 0,
                arrived: Some(11),
                daily: false,
                loaded: vec![0; r.goods.len()],
            }
        };
        a0.trade.expeditions.push(make_caravan(10));
        a0.trade.expeditions.push(make_caravan(20));
        // Plus one unrelated expedition (number 15, still outbound) to verify exact number-ordered reinsertion!
        let mut outbound = make_caravan(15);
        outbound.phase = Phase::Outbound;
        outbound.arrived = None;
        a0.trade.expeditions.insert(1, outbound);

        let neighbours = BTreeMap::from([
            (
                "a0".into(),
                vec![NearbyPlace {
                    id: "a1".into(),
                    distance_m: 1500,
                }],
            ),
            (
                "a1".into(),
                vec![NearbyPlace {
                    id: "a0".into(),
                    distance_m: 1500,
                }],
            ),
        ]);
        (r, fixtures::world(vec![a0, a1, b]), neighbours)
    };

    let run_on = |threads: usize, double_b: bool| {
        let (r, mut state, neighbours) = build(double_b);
        let prices: Vec<_> = state
            .places
            .iter()
            .map(|p| p.prices_milli.clone())
            .collect();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let outcome = pool
            .install(|| run_noon_market_traced(&r, &mut state, &prices, &neighbours, 12, None))
            .unwrap();
        (state, outcome.trace)
    };

    let (state_1, trace_1) = run_on(1, false);
    let (state_8, trace_8) = run_on(8, false);
    assert_eq!(state_1, state_8, "1 thread and 8 threads match identically");
    assert_eq!(trace_1, trace_8, "trace order identical on 1 and 8 threads");

    // Trace order: Group A (group_first_place == 0) precedes Group B (group_first_place == 2).
    let a_fills: Vec<_> = trace_1
        .iter()
        .filter(|f| f.group_first_place == 0)
        .collect();
    let b_fills: Vec<_> = trace_1
        .iter()
        .filter(|f| f.group_first_place == 2)
        .collect();
    assert!(!a_fills.is_empty(), "Group A traded");
    assert!(!b_fills.is_empty(), "Group B traded");
    let last_a = trace_1
        .iter()
        .rposition(|f| f.group_first_place == 0)
        .unwrap();
    let first_b = trace_1
        .iter()
        .position(|f| f.group_first_place == 2)
        .unwrap();
    assert!(
        last_a < first_b,
        "all Group A trace entries precede Group B"
    );

    // Caravans turned in status 500 between B's pop 0 (300) and pop 1 (700), #10 before #20.
    // On B's pop 0's barley sale, both caravans bid (status 500) and pop 1 bids (status 700),
    // all taking barley. Among equal status/quote, expedition #10 turns before #20.
    let exp_nums: Vec<u64> = state_1.places[0]
        .trade
        .expeditions
        .iter()
        .map(|e| e.number)
        .collect();
    assert_eq!(
        exp_nums,
        vec![10, 15, 20],
        "each caravan reinserted once in number order"
    );
    for idx in [0, 2] {
        let e = &state_1.places[0].trade.expeditions[idx];
        assert_eq!(e.phase, Phase::Homeward);
        assert!(e.traded);
        assert!(e.cargo[good(&build(false).0, "barley")] > 0);
    }
    // Check that caravan #10 was ordered before #20 in B's fills when tied on quote & status.
    let pos10 = b_fills.iter().position(|f| {
        matches!(
            f.buyer,
            ParticipantKind::Caravan {
                expedition_number: 10,
                ..
            }
        )
    });
    let pos20 = b_fills.iter().position(|f| {
        matches!(
            f.buyer,
            ParticipantKind::Caravan {
                expedition_number: 20,
                ..
            }
        )
    });
    assert!(pos10.is_some() && pos20.is_some() && pos10 < pos20);

    // The opening runs these same staged caravans in one ordinary market and in the same order.
    let (opening_rules, mut opening_state, neighbours) = build(false);
    let opening_prices: Vec<_> = opening_state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    let opening_outcome = market::run_opening_market(
        &opening_rules,
        &mut opening_state,
        &opening_prices,
        &neighbours,
        12,
    )
    .unwrap();
    let opening_b: Vec<_> = opening_outcome
        .trace
        .iter()
        .filter(|fill| fill.group_first_place == 2)
        .collect();
    assert_eq!(opening_b, b_fills);
    for trip in opening_state.places[0]
        .trade
        .expeditions
        .iter()
        .filter(|trip| trip.number != 15)
    {
        assert_eq!(trip.phase, Phase::Homeward);
        assert!(trip.traded);
    }

    // Doubling every stock in B leaves every trade, price and tally of A unchanged!
    let (state_doubled, trace_doubled) = run_on(8, true);
    let a_fills_doubled: Vec<_> = trace_doubled
        .iter()
        .filter(|f| f.group_first_place == 0)
        .collect();
    assert_eq!(
        a_fills_doubled, a_fills,
        "Group A fills unchanged when B doubles"
    );
    assert_eq!(
        state_doubled.places[0].pops, state_1.places[0].pops,
        "Group A place 0 pops unchanged"
    );
    assert_eq!(
        state_doubled.places[1].pops, state_1.places[1].pops,
        "Group A place 1 pops unchanged"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Verifies public daily-step rollback, earliest-group error precedence on 1 and 8 threads, and staging-first error order."
)]
fn rollback_through_public_daily_step_and_error_order() {
    // Spec Coverage lines 288–291:
    // 1. Visiting caravan staged + failure in a group's market after staging -> day returns that
    //    group's error and caller's state is completely unchanged (caravan still in home list,
    //    Waiting, untraded, original cargo).
    // 2. Two groups that both fail give the earlier group's error on 1 thread and on 8 threads.
    // 3. A staging error is reported before any market error.
    let r = herd_rules();
    let base_world = || {
        let mut p0 = place(&r, 1);
        p0.id = "group_a".into();
        let mut p1 = place(&r, 1);
        p1.id = "group_b".into();
        for pl in [&mut p0, &mut p1] {
            small(pl, 10);
            settle_the_rest(&r, pl, &[]);
        }
        let mut plan = the_plan(&r, 1, 1);
        plan.destination = 1;
        plan.vehicles.clear();
        plan.people = vec![(0, 1)];
        plan.cargo = vec![0; r.goods.len()];
        plan.cargo[good(&r, "barley")] = 5;
        plan.wanted = vec![0; r.goods.len()];
        plan.supplies = vec![0; r.goods.len()];
        p0.trade.expeditions.push(Expedition {
            number: 1,
            trader: 0,
            plan,
            groups: Vec::new(),
            vehicles: Vec::new(),
            cargo: {
                let mut c = vec![0; r.goods.len()];
                c[good(&r, "barley")] = 5;
                c
            },
            fleece: BTreeMap::new(),
            conditions: herd_condition::Conditions::default(),
            supplies: vec![0; r.goods.len()],
            food: food_expedition::FoodRoster::default(),
            gone: false,
            fed: None,
            phase: Phase::Waiting,
            traded: false,
            received: vec![0; r.goods.len()],
            received_live: vec![0; r.goods.len()],
            received_spoilage: spoilage::Ages::default(),
            sold: vec![0; r.goods.len()],
            homeward_load: vec![0; r.goods.len()],
            market_packed_cargo: vec![0; r.goods.len()],
            market_packed_supplies: vec![0; r.goods.len()],
            market_appended: vec![0; r.goods.len()],
            market_departure_bought: vec![0; r.goods.len()],
            market_departure_supplies: vec![0; r.goods.len()],
            received_fleece: BTreeMap::new(),
            received_conditions: herd_condition::Conditions::default(),
            cargo_spoilage: spoilage::Ages::default(),
            leg: 0,
            done: trade_data::expedition::ratio(0, 1),
            pace_pm: 1000,
            limiter: Limiter::Walkers,
            reckoned: vec![0; r.goods.len()],
            reckoned_cargo: vec![0; r.goods.len()],
            reckoned_mode: Mode::Land,
            left: 0,
            arrived: Some(0),
            daily: false,
            loaded: vec![0; r.goods.len()],
        });
        fixtures::world(vec![p0, p1])
    };
    let bad_job = || Job {
        number: 99,
        pop: 999, // invalid pop index: passes morning steps, fails in Phase 2 group market!
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![0; r.goods.len()],
        need_animals: vec![0; r.herd_species.len()],
        stock: vec![0; r.goods.len()],
        animals: vec![0; r.herd_species.len()],
        fleece: BTreeMap::new(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: Some(0),
    };
    let date = Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };

    // Case 1: Caravan staged, Group B fails in market -> Group B error, state untouched!
    let mut state = base_world();
    state.places[1].trade.jobs.push(bad_job());
    let before = state.clone();
    let err = run_daily_economy(&r, &mut state, date).unwrap_err();
    assert!(
        err.to_string().contains("places.group_b.trade.jobs"),
        "expected group_b error, got: {err}"
    );
    assert_eq!(state, before, "state completely unchanged on market error");
    assert_eq!(state.places[0].trade.expeditions.len(), 1);
    assert_eq!(state.places[0].trade.expeditions[0].phase, Phase::Waiting);
    assert!(!state.places[0].trade.expeditions[0].traded);
    assert_eq!(
        state.places[0].trade.expeditions[0].cargo[good(&r, "barley")],
        5
    );

    // Case 2: Both Group A and Group B fail -> Group A's error reported on 1 thread AND 8 threads!
    for threads in [1, 8] {
        let mut both_fail = base_world();
        both_fail.places[0].trade.jobs.push(bad_job());
        both_fail.places[1].trade.jobs.push(bad_job());
        let snap = both_fail.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let err = pool
            .install(|| run_daily_economy(&r, &mut both_fail, date))
            .unwrap_err();
        assert!(
            err.to_string().contains("places.group_a.trade.jobs"),
            "threads={threads}: expected earlier group_a error, got: {err}"
        );
        assert_eq!(both_fail, snap);
    }

    // Case 3: Staging error + market error -> staging error reported BEFORE any market error!
    let mut staging_and_market = base_world();
    staging_and_market.places[0].trade.expeditions[0]
        .plan
        .destination = 99;
    staging_and_market.places[0].trade.jobs.push(bad_job());
    staging_and_market.places[1].trade.jobs.push(bad_job());
    let snap = staging_and_market.clone();
    let err = run_daily_economy(&r, &mut staging_and_market, date).unwrap_err();
    assert!(
        err.to_string().contains("expeditions.1.destination"),
        "expected staging error before market error, got: {err}"
    );
    assert_eq!(staging_and_market, snap);
}
