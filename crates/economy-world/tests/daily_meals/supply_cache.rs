//! Cached plans, invalidation, and cached owner draws.

use ck_economy_consumption::fixtures::supply_support::survival_draw_fixture;
use ck_economy_consumption::internal::day_tests::{MealCache, feed_noon_at_prices_in_place};
use ck_economy_consumption::internal::testing::owner_turn_outside;
use ck_economy_production::supply::Cache;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Differential multi-household meal cache test covers unlocked/locked reuse, draws, slaughter, and rollback."
)]
fn meal_place_cache_matches_uncached_across_households_locks_draws_slaughter_and_rollback() {
    let mut rules = ck_economy::fixtures::rules();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    rules.goods[oats].kcal = 600;
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.carcass_units > 0)
        .unwrap_or(0);

    for with_locks in [false, true] {
        let mut place = ck_economy::fixtures::place(&rules, 3);
        let pop3 = place.pops[0].clone();
        place.pops.push(pop3);
        for (i, pop) in place.pops.iter_mut().enumerate() {
            pop.id = 100 + i as u64;
            pop.cells = ck_economy::population::Population::default();
            pop.cells.men.adults = 1;
            pop.workers = 1;
            pop.dependents = 0;
        }
        let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 4);
        for pop in 0..4 {
            ck_economy::fixtures::own(&mut place, farm, pop, 1);
        }
        place.buildings[farm].stock[oats] = 20;
        place.buildings[farm].herds = vec![0; rules.herd_species.len()];
        place.buildings[farm].herds[cattle] = 4;
        let house = ck_economy::fixtures::storehouse(&rules, &mut place);
        ck_economy::fixtures::account(&mut place, house, 2, oats, 2);
        place.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[oats] = 6;
        place.buildings[house].stock[oats] = 8;

        // Pop 0 and Pop 1 have plenty of personal food (personal-only meals).
        place.pops[0].stock[oats] = 40;
        place.pops[1].stock[oats] = 40;
        // Pop 2 has no personal food and draws from storehouse account / farm / communal.
        place.pops[2].stock[oats] = 0;
        // Pop 3 has no personal food and owns a separate farm with only herds (forces emergency slaughter).
        place.pops[3].stock[oats] = 0;
        let ranch = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
        ck_economy::fixtures::own(&mut place, ranch, 3, 1);
        place.buildings[ranch].herds = vec![0; rules.herd_species.len()];
        place.buildings[ranch].herds[cattle] = 3;

        let mut book = ck_economy::contracts::ContractBook::default();
        if with_locks {
            book.capture_estate(&place, 0).unwrap();
            // Add unlocked personal food after capture so pop 0 still feeds purely from personal stock.
            place.pops[0].stock[oats] += 40;
        }
        let locks = ck_economy::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        assert_eq!(!locks.is_empty(), with_locks);

        let owners = vec![
            vec![250, 250, 250, 0], // farm: pops 0..=2 (pop 3 cannot draw oats from farm)
            vec![334, 333, 333, 0], // storehouse: pops 0..=2
            vec![0, 0, 0, 1000],    // ranch: pop 3 only (forces emergency slaughter)
        ];
        let prices = place.prices_milli.clone();
        let make_ledger = || ck_economy::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..Default::default()
        };
        let mut allowances_cached = vec![vec![10; rules.goods.len()]; 4];
        let mut allowances_uncached = allowances_cached.clone();
        let mut place_cached = place.clone();
        let mut place_uncached = place.clone();
        let mut ledger_cached = make_ledger();
        let mut ledger_uncached = make_ledger();
        let mut cache = MealCache::default();

        for pop in 0..4 {
            let mut turn_c = owner_turn_outside();
            let mut turn_u = owner_turn_outside();
            let meal_c = feed_noon_at_prices_in_place(
                &rules,
                &mut place_cached,
                pop,
                &owners,
                &mut allowances_cached,
                &ck_economy_consumption::food_energy::FoodAhead::year(0),
                530_000,
                1,
                &mut ledger_cached,
                &prices,
                None,
                &locks,
                &mut turn_c,
                &mut cache,
            )
            .unwrap();
            let meal_u = ck_economy_consumption::internal::testing::feed_noon_at_prices(
                &rules,
                &mut place_uncached,
                pop,
                &owners,
                &mut allowances_uncached,
                &ck_economy_consumption::food_energy::FoodAhead::year(0),
                530_000,
                1,
                &mut ledger_uncached,
                &prices,
                None,
                &locks,
                &mut turn_u,
            )
            .unwrap();
            assert_eq!(meal_c, meal_u, "with_locks={with_locks} pop={pop}");
            assert_eq!(
                place_cached, place_uncached,
                "with_locks={with_locks} pop={pop}"
            );
            assert_eq!(
                ledger_cached, ledger_uncached,
                "with_locks={with_locks} pop={pop}"
            );
            assert_eq!(
                allowances_cached, allowances_uncached,
                "with_locks={with_locks} pop={pop}"
            );
            if pop == 1 {
                // Pop 0 and Pop 1 both fed purely from personal stock: single build reused.
                assert_eq!(cache.protected_day_builds(), 1, "with_locks={with_locks}");
                assert_eq!(
                    cache.locked_supply_builds(),
                    usize::from(with_locks),
                    "with_locks={with_locks}"
                );
            } else if pop == 2 {
                // Pop 2 drew from buildings/storehouse: cache refreshed.
                if with_locks {
                    assert!(
                        cache.locked_supply_builds() >= 2,
                        "building draw must refresh locked_supply"
                    );
                }
            }
        }
        assert!(
            ledger_cached.herd_slaughter.iter().any(|&n| n > 0),
            "pop 3 must exercise emergency slaughter"
        );
        if with_locks {
            assert!(
                !cache.is_populated(),
                "emergency slaughter on pop 3 must invalidate locked cache for subsequent households"
            );
        }

        // Late failure after warming the cache on pop 0: pop 0 succeeds with valid month 1,
        // populating the cache, then pop 1 fails with invalid month 13 on the same staged state
        // and warmed cache. Discarding the failed transaction restores the exact opening snapshot,
        // matching the uncached sequence.
        let mut staged_place = place_cached.clone();
        let mut staged_allow = allowances_cached.clone();
        let mut staged_ledger = ledger_cached.clone();
        let mut uncached_place = place_cached.clone();
        let mut uncached_allow = allowances_cached.clone();
        let mut uncached_ledger = ledger_cached.clone();
        let mut rollback_cache = MealCache::default();
        let mut fail_place = staged_place.clone();
        let mut fail_allow = staged_allow.clone();
        let mut fail_ledger = staged_ledger.clone();
        let failed = (|| -> Option<()> {
            feed_noon_at_prices_in_place(
                &rules,
                &mut fail_place,
                0,
                &owners,
                &mut fail_allow,
                &ck_economy_consumption::food_energy::FoodAhead::year(0),
                530_000,
                1,
                &mut fail_ledger,
                &prices,
                None,
                &locks,
                &mut owner_turn_outside(),
                &mut rollback_cache,
            )?;
            assert!(
                rollback_cache.is_populated(),
                "pop 0 must warm the cache before pop 1 fails"
            );
            feed_noon_at_prices_in_place(
                &rules,
                &mut fail_place,
                1,
                &owners,
                &mut fail_allow,
                &ck_economy_consumption::food_energy::FoodAhead::year(0),
                530_000,
                13,
                &mut fail_ledger,
                &prices,
                None,
                &locks,
                &mut owner_turn_outside(),
                &mut rollback_cache,
            )?;
            staged_place = fail_place;
            staged_allow = fail_allow;
            staged_ledger = fail_ledger;
            Some(())
        })();
        assert!(failed.is_none());
        let mut uncached_try_place = uncached_place.clone();
        let mut uncached_try_allow = uncached_allow.clone();
        let mut uncached_try_ledger = uncached_ledger.clone();
        let uncached_failed = (|| -> Option<()> {
            ck_economy_consumption::internal::testing::feed_noon_at_prices(
                &rules,
                &mut uncached_try_place,
                0,
                &owners,
                &mut uncached_try_allow,
                &ck_economy_consumption::food_energy::FoodAhead::year(0),
                530_000,
                1,
                &mut uncached_try_ledger,
                &prices,
                None,
                &locks,
                &mut owner_turn_outside(),
            )?;
            ck_economy_consumption::internal::testing::feed_noon_at_prices(
                &rules,
                &mut uncached_try_place,
                1,
                &owners,
                &mut uncached_try_allow,
                &ck_economy_consumption::food_energy::FoodAhead::year(0),
                530_000,
                13,
                &mut uncached_try_ledger,
                &prices,
                None,
                &locks,
                &mut owner_turn_outside(),
            )?;
            uncached_place = uncached_try_place;
            uncached_allow = uncached_try_allow;
            uncached_ledger = uncached_try_ledger;
            Some(())
        })();
        assert!(uncached_failed.is_none());
        assert_eq!(staged_place, uncached_place);
        assert_eq!(staged_allow, uncached_allow);
        assert_eq!(staged_ledger, uncached_ledger);
    }

    // Exercise the production `run_daily_consumption` transaction boundary with a late
    // second-household failure (invalid pantry_kcal length on pop 1 after pop 0 warms the cache).
    let (_, mut tx_place, _, wood) = survival_draw_fixture();
    let mut pop1 = tx_place.pops[0].clone();
    pop1.id = 2;
    tx_place.pops.push(pop1);
    for building in &mut tx_place.buildings {
        building
            .employment
            .resize(tx_place.pops.len(), ck_economy::Employment::default());
    }
    tx_place.pops[0].stock[wood] = 20;
    tx_place.pops[0].stock[oats] = 20;
    tx_place.pops[1].stock[wood] = 20;
    tx_place.pops[1].stock[oats] = 20;
    tx_place.pops[1].consumption.pantry_kcal = vec![0; 1]; // triggers meal failure on pop 1
    let mut tx_state = ck_economy::EconomyState {
        places: vec![tx_place],
        ..Default::default()
    };
    let tx_before = tx_state.clone();
    let date = ck_sim::Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    assert!(ck_economy_world::run_daily_consumption(&rules, &mut tx_state, date).is_err());
    assert_eq!(
        tx_state, tx_before,
        "late second-household failure must roll back the entire place transaction"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests earlier-pop locked salt revalidation and winter hospitality lord invalidation."
)]
fn meal_place_cache_validates_earlier_pop_locked_salt_and_invalidates_after_hospitality_lord_draw()
{
    // 1. Locked sea_salt opened by pop 0's `use_household_salt` must cause pop 1's cached meal
    // to fail at the exact same boundary as uncached `locks.supply_view`.
    let rules = ck_economy::fixtures::rules();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let salt = ck_economy::fixtures::good(&rules, "sea_salt");
    let mut place = ck_economy::fixtures::place(&rules, 2);
    for (i, pop) in place.pops.iter_mut().enumerate() {
        pop.id = 10 + i as u64;
        pop.cells = ck_economy::population::Population::default();
        pop.cells.men.adults = 1;
        pop.workers = 1;
        pop.dependents = 0;
        pop.consumption.salt_pantry_milli = 0;
        pop.stock[oats] = 20;
    }
    place.pops[0].stock[salt] = 1;
    let mut book = ck_economy::contracts::ContractBook::default();
    let mut hold = ck_economy::contracts::EstateHold {
        pop: place.pops[0].id,
        place: place.id.clone(),
        ..Default::default()
    };
    hold.personal.insert(u32::try_from(salt).unwrap(), 1);
    book.estates.insert(place.pops[0].id, hold);
    let locks = ck_economy::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let prices = place.prices_milli.clone();
    let make_ledger = || ck_economy::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..Default::default()
    };
    let mut cached_place = place.clone();
    let mut uncached_place = place.clone();
    let mut cached_allow = vec![vec![0; rules.goods.len()]; 2];
    let mut uncached_allow = cached_allow.clone();
    let mut cached_ledger = make_ledger();
    let mut uncached_ledger = make_ledger();
    let mut cache = MealCache::default();

    // Pop 0 feeds from unlocked oats and opens its 1 unit of locked sea_salt.
    assert!(
        feed_noon_at_prices_in_place(
            &rules,
            &mut cached_place,
            0,
            &[],
            &mut cached_allow,
            &ck_economy_consumption::food_energy::FoodAhead::year(0),
            530_000,
            1,
            &mut cached_ledger,
            &prices,
            None,
            &locks,
            &mut owner_turn_outside(),
            &mut cache,
        )
        .is_some()
    );
    assert!(
        ck_economy_consumption::internal::testing::feed_noon_at_prices(
            &rules,
            &mut uncached_place,
            0,
            &[],
            &mut uncached_allow,
            &ck_economy_consumption::food_energy::FoodAhead::year(0),
            530_000,
            1,
            &mut uncached_ledger,
            &prices,
            None,
            &locks,
            &mut owner_turn_outside(),
        )
        .is_some()
    );
    assert_eq!(cached_place.pops[0].stock[salt], 0);
    assert_eq!(cached_place, uncached_place);

    // Pop 1 must now fail on BOTH cached and uncached because pop 0's personal salt hold is violated.
    let before_pop1 = cached_place.clone();
    assert!(
        feed_noon_at_prices_in_place(
            &rules,
            &mut cached_place,
            1,
            &[],
            &mut cached_allow,
            &ck_economy_consumption::food_energy::FoodAhead::year(0),
            530_000,
            1,
            &mut cached_ledger,
            &prices,
            None,
            &locks,
            &mut owner_turn_outside(),
            &mut cache,
        )
        .is_none()
    );
    assert!(
        ck_economy_consumption::internal::testing::feed_noon_at_prices(
            &rules,
            &mut uncached_place,
            1,
            &[],
            &mut uncached_allow,
            &ck_economy_consumption::food_energy::FoodAhead::year(0),
            530_000,
            1,
            &mut uncached_ledger,
            &prices,
            None,
            &locks,
            &mut owner_turn_outside(),
        )
        .is_none()
    );
    assert_eq!(cached_place, before_pop1);
    assert_eq!(uncached_place, before_pop1);

    // 2. Winter hospitality (Dec 1) in ExplicitMeal: skipped hospitality lord (pop 1) draws fuel
    // from `farm` between ordinary households pop 0 and pop 2, and must invalidate `meal_cache`
    // before pop 2 runs.
    let (hosp_rules, mut hosp_place, farm, wood) = survival_draw_fixture();
    let hosp_oats = ck_economy::fixtures::good(&hosp_rules, "oats");
    let hosp_kind = hosp_rules
        .contract_kinds
        .iter()
        .find(|k| k.has_effect("winter_hospitality"))
        .expect("shipped rules include a winter_hospitality contract kind")
        .id
        .clone();
    hosp_place.pops[0].id = 1;
    hosp_place.pops[0].cells = ck_economy::population::Population::default();
    hosp_place.pops[0].cells.men.adults = 1;
    hosp_place.pops[0].workers = 1;
    hosp_place.pops[0].dependents = 0;
    let mut lord = hosp_place.pops[0].clone();
    lord.id = 2;
    let mut pop2 = hosp_place.pops[0].clone();
    pop2.id = 3;
    hosp_place.pops.push(lord);
    hosp_place.pops.push(pop2);
    for building in &mut hosp_place.buildings {
        building
            .employment
            .resize(hosp_place.pops.len(), ck_economy::Employment::default());
    }
    ck_economy::fixtures::own(&mut hosp_place, farm, 1, 1);
    ck_economy::fixtures::own(&mut hosp_place, farm, 2, 1);
    // Pop 0 and pop 2 eat/burn purely personal stocks; pop 1 (hospitality lord) draws fuel from farm.
    hosp_place.pops[0].stock[wood] = 20;
    hosp_place.pops[0].stock[hosp_oats] = 20;
    hosp_place.pops[1].stock[wood] = 0;
    hosp_place.pops[1].consumption.hearth_milli = 0;
    hosp_place.pops[1].stock[hosp_oats] = 20;
    hosp_place.pops[2].stock[wood] = 20;
    hosp_place.pops[2].stock[hosp_oats] = 20;
    hosp_place.buildings[farm].stock[wood] = 40;
    hosp_place.dh_months[11] = 61_277;

    let dec1 = ck_sim::Date {
        year: 768,
        month: 12,
        day: 1,
        hour: 12,
    };
    let mut contracts = ck_economy::contracts::ContractBook::default();
    contracts.records.insert(
        1,
        ck_economy::contracts::Contract {
            kind: hosp_kind,
            parties: [2, 1], // lord=2 (pop 1), base client=1 (pop 0)
            start: 0,
            number: 1,
            schedule: ck_economy::contracts::Schedule::new(
                dec1,
                ck_economy::contracts::Period::Monthly,
                None,
            )
            .unwrap(),
            directions: Vec::new(),
        },
    );
    let mut hosp_state = ck_economy::EconomyState {
        places: vec![hosp_place],
        contracts,
        ..Default::default()
    };
    let mut hosp_cold = hosp_state.clone();
    hosp_cold.places[0].supply_cache = Cache::default();
    ck_economy::internal::consumption_tests::disable_cache(&hosp_cold.places[0].supply_cache)
        .unwrap();

    let actual =
        ck_economy_world::run_daily_consumption(&hosp_rules, &mut hosp_state, dec1).unwrap();
    let (_, protected_builds) =
        ck_economy_world::fixtures::meals::daily_consumption::last_meal_cache_builds();
    let expected =
        ck_economy_world::run_daily_consumption(&hosp_rules, &mut hosp_cold, dec1).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(hosp_state, hosp_cold);
    assert!(
        hosp_state.places[0].buildings[farm].stock[wood] < 40,
        "hospitality lord (pop 1) must draw fuel from the farm"
    );
    // Built on pop 0, invalidated immediately after pop 1's building fuel draw, rebuilt on pop 2.
    assert_eq!(protected_builds, 2);
}

#[test]
fn explicit_phase_reuses_meal_cache_on_personal_draws_and_refreshes_on_building_draw() {
    let (rules, mut place, farm, wood) = survival_draw_fixture();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let mut pop1 = place.pops[0].clone();
    pop1.id = 2;
    let mut pop2 = place.pops[0].clone();
    pop2.id = 3;
    place.pops.push(pop1);
    place.pops.push(pop2);
    for building in &mut place.buildings {
        building
            .employment
            .resize(place.pops.len(), ck_economy::Employment::default());
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts
                .pops
                .resize(place.pops.len(), vec![0; rules.goods.len()]);
        }
    }
    ck_economy::fixtures::own(&mut place, farm, 1, 1);
    ck_economy::fixtures::own(&mut place, farm, 2, 1);

    // Pops 0 and 1 have ample personal fuel and food (within 1-person storage) so their
    // fuel/clothing/comfort/meal draws never touch buildings. Pop 2 has zero personal wood
    // so its fuel draw mutates `farm`.
    for pop in 0..2 {
        place.pops[pop].stock[wood] = 20;
        place.pops[pop].stock[oats] = 20;
    }
    place.pops[2].stock[wood] = 0;
    place.pops[2].consumption.hearth_milli = 0;
    place.pops[2].stock[oats] = 20;
    place.buildings[farm].stock[wood] = 40;

    let mut state = ck_economy::EconomyState {
        places: vec![place],
        ..Default::default()
    };
    let mut cold = state.clone();
    cold.places[0].supply_cache = Cache::default();
    ck_economy::internal::consumption_tests::disable_cache(&cold.places[0].supply_cache).unwrap();

    let date = ck_sim::Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    let actual = ck_economy_world::run_daily_consumption(&rules, &mut state, date).unwrap();
    let (_, protected_builds) =
        ck_economy_world::fixtures::meals::daily_consumption::last_meal_cache_builds();
    let expected = ck_economy_world::run_daily_consumption(&rules, &mut cold, date).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(state, cold);
    assert!(
        state.places[0].buildings[farm].stock[wood] < 40,
        "pop 2 must draw fuel from the farm"
    );
    // Built on pop 0, reused on pop 1 (no building mutation), invalidated & rebuilt on pop 2
    // after pop 2's intervening fuel draw from `farm`.
    assert_eq!(protected_builds, 2);
}
