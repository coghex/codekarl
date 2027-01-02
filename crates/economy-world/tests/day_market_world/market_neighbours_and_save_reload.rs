//! Whole-day market save/reload and rollback tests (moved from `ck-economy` in CK-924).

use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};
use std::collections::BTreeMap;

use ck_economy::internal::trade_tests::trade_data::expedition;
use ck_economy_world::fixtures::expeditions::the_plan;
use ck_sim::Reader;

use super::*;

/// Gives a place an ample market pool (both volume and weight) via a 1-unit farm.
fn ample_pool(rules: &mut Rules, place: &mut PlaceState) {
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.market_capacity_ml_per_unit = 1_000_000_000;
    farm.market_capacity_g_per_unit = 1_000_000_000;
    let b = add_building(rules, place, "farm", 1);
    place.buildings[b].levels = 0;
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
    let mut unbroken = world(vec![p]);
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
    ck_economy_market::internal::good_market::advance_markets(&r, &unbroken, &mut markets, 0)
        .unwrap();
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
            done: expedition::ratio(0, 1),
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
        world(vec![p0, p1])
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
