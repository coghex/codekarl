//! Cached plans, invalidation, and cached owner draws.

use crate::fixtures::supply_support::survival_draw_fixture;
use crate::{Rules, fuel};
use ck_economy::fixtures::supply_support::cold_plan;
use ck_economy::internal::consumption_tests::{cache_counts, disable_cache};
use ck_economy::supply::{Cache, cached_plan};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

#[test]
fn cached_owner_draws_match_cold_draws_at_each_existing_refresh() {
    let (rules, mut cached, farm, wood) = survival_draw_fixture();
    cached.buildings[farm].stock[wood] = 2;
    for id in 1..3 {
        let mut pop = cached.pops[0].clone();
        pop.id += id;
        cached.pops.push(pop);
        let employment = cached.buildings[farm].employment[0].clone();
        cached.buildings[farm].employment.push(employment);
    }
    let mut cold = cached.clone();
    cold.supply_cache = Cache::default();
    disable_cache(&cold.supply_cache).unwrap();
    let prices = cached.prices_milli.clone();
    let mut cached_ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    let mut cold_ledger = cached_ledger.clone();
    for pop in 0..3 {
        fuel::draw_and_burn(&rules, &mut cached, pop, &prices, &mut cached_ledger).unwrap();
        fuel::draw_and_burn(&rules, &mut cold, pop, &prices, &mut cold_ledger).unwrap();
        assert_eq!(cached, cold);
        assert_eq!(cached_ledger, cold_ledger);
        assert_eq!(
            cached_plan(&rules, &cached, farm, &prices, "supply.protection").unwrap(),
            cold_plan(&rules, &cold, farm, &prices)
        );
    }
    let (targets, plans) = cache_counts(&cached.supply_cache).unwrap();
    assert_eq!(targets, 1);
    assert_eq!(
        plans, 3,
        "two assigned draws each refresh the changed building"
    );
}

/// The building's cached plan is the one made afresh. Returns how often its year of work has been worked out.
fn like_cold(rules: &Rules, place: &crate::PlaceState, building: usize) -> usize {
    let prices = &place.prices_milli;
    let cached = cached_plan(rules, place, building, prices, "fixture").unwrap();
    assert_eq!(cached, cold_plan(rules, place, building, prices));
    cache_counts(&place.supply_cache).unwrap().0
}

#[test]
fn a_levels_boat_and_the_homes_wood_are_seen_by_the_next_plan() {
    use ck_economy::fixtures::home_fuel::flat_rules;
    use ck_economy::fixtures::home_fuel::four_homes;
    let rules = flat_rules();
    let wood = ck_economy::fixtures::good(&rules, "hardwood");
    let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();

    // A boat that brings less than the cells would give, then a slower one, then one whose cells alone weigh less (CK-740).
    let mut made = like_cold(&rules, &place, camp);
    for (weight_pm, factor_pm) in [(475, 402), (475, 370), (474, 370)] {
        let level = &mut place.buildings[camp].level_records[0];
        (level.boat, level.weight_pm, level.ore_factor_pm) = (Some(0), weight_pm, factor_pm);
        let now = like_cold(&rules, &place, camp);
        assert!(now > made, "{weight_pm} {factor_pm}");
        made = now;
    }

    // The camp's own store is filled first, and the rest of the lot goes to the homes (CK-757).
    let date = ck_economy::fixtures::noon(769, 12, 1);
    place.buildings[camp].stock[wood] -= 10;
    like_cold(&rules, &place, camp);
    let homes =
        |place: &crate::PlaceState| place.pops.iter().map(|pop| pop.stock[wood]).sum::<u64>();
    let before = (homes(&place), place.buildings[camp].stock[wood]);
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut output = vec![0; rules.goods.len()];
    output[wood] = 100;
    crate::route_daily_raw(&rules, &mut place, camp, &output, date, &mut ledger).unwrap();
    let after = (homes(&place), place.buildings[camp].stock[wood]);
    assert_eq!(after, (before.0 + 90, before.1 + 10));
    like_cold(&rules, &place, camp);
}

#[test]
fn two_slot_mru_cache_avoids_thrash_between_two_price_vectors() {
    let (rules, place, farm, wood) = survival_draw_fixture();
    let day_prices = place.prices_milli.clone();
    let mut moved_prices = day_prices.clone();
    moved_prices[wood] = moved_prices[wood].saturating_add(500);
    let mut third_prices = day_prices.clone();
    third_prices[wood] = third_prices[wood].saturating_add(1000);

    let first_day = cached_plan(&rules, &place, farm, &day_prices, "supply.protection").unwrap();
    let first_moved =
        cached_plan(&rules, &place, farm, &moved_prices, "supply.protection").unwrap();
    assert_eq!(first_day, cold_plan(&rules, &place, farm, &day_prices));
    assert_eq!(first_moved, cold_plan(&rules, &place, farm, &moved_prices));
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 2);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 2);

    // Alternating between the two active price vectors hits both MRU slots without recomputing.
    for _ in 0..4 {
        assert_eq!(
            cached_plan(&rules, &place, farm, &day_prices, "supply.protection").unwrap(),
            first_day
        );
        assert_eq!(
            cached_plan(&rules, &place, farm, &moved_prices, "supply.protection").unwrap(),
            first_moved
        );
    }
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 2);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 2);

    // Promote the older vector (`day_prices`, currently in LRU slot 1) to slot 0 right before
    // inserting `third_prices`, so `moved_prices` becomes the LRU entry to be evicted.
    assert_eq!(
        cached_plan(&rules, &place, farm, &day_prices, "supply.protection").unwrap(),
        first_day
    );
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 2);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 2);

    // Inserting a third distinct price vector evicts the LRU slot (`moved_prices`).
    let third = cached_plan(&rules, &place, farm, &third_prices, "supply.protection").unwrap();
    assert_eq!(third, cold_plan(&rules, &place, farm, &third_prices));
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 3);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 3);

    // The promoted vector (`day_prices`) remains a hit with zero extra computations.
    assert_eq!(
        cached_plan(&rules, &place, farm, &day_prices, "supply.protection").unwrap(),
        first_day
    );
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 3);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 3);

    // The evicted vector (`moved_prices`) misses and causes exactly one new target + plan.
    assert_eq!(
        cached_plan(&rules, &place, farm, &moved_prices, "supply.protection").unwrap(),
        first_moved
    );
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 4);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 4);
}

#[test]
fn repair_carry_change_alone_recomputes_targets_and_matches_cold_plan() {
    let (rules, mut place, farm, _) = survival_draw_fixture();
    let prices_a = place.prices_milli.clone();
    let disabled_plan = |p: &crate::PlaceState, pr: &[u64]| {
        let mut cold = p.clone();
        cold.supply_cache = Cache::default();
        disable_cache(&cold.supply_cache).unwrap();
        cached_plan(&rules, &cold, farm, pr, "fixture").unwrap()
    };

    place.buildings[farm].condition.value = 100_000;
    place.buildings[farm].condition.recovery_carry = ExactRatio::ZERO;
    place.buildings[farm].condition.repair_intent =
        Some(ck_economy::building_condition::RepairIntent {
            target: 120_000,
            remaining_materials: BTreeMap::from([(
                "straw".into(),
                ck_economy::building_condition::RepairAmount(ExactRatio::from(20)),
            )]),
            plan: None,
        });

    let before = cached_plan(&rules, &place, farm, &prices_a, "fixture").unwrap();
    let expected_before = disabled_plan(&place, &prices_a);
    assert_eq!(before.wants, expected_before.wants);
    assert_eq!(before.protected, expected_before.protected);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 1);

    place.buildings[farm].condition.recovery_carry = ExactRatio::new(1.into(), 2.into());
    let after = cached_plan(&rules, &place, farm, &prices_a, "fixture").unwrap();
    let expected_after = disabled_plan(&place, &prices_a);
    assert_eq!(after.wants, expected_after.wants);
    assert_eq!(after.protected, expected_after.protected);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 2);
}
