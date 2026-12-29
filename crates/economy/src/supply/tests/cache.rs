//! Cached plans, invalidation, and cached owner draws.

use super::*;

#[test]
fn ck499_supply_cache_refreshes_when_structural_capacity_changes() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let straw = crate::fixtures::good(&rules, "straw");
    let prices = rules
        .goods
        .iter()
        .map(|item| item.base_price * 1000)
        .collect::<Vec<_>>();
    place.buildings[farm].units = 5;
    let full = cached_plan(&rules, &place, farm, &prices, "fixture").unwrap();
    place.buildings[farm].units = 1;
    let partial = cached_plan(&rules, &place, farm, &prices, "fixture").unwrap();
    assert_eq!(full.wants[straw], 23);
    assert_eq!(partial.wants[straw], 5);
    place.buildings[farm].units = 5;
    place.buildings[farm].form = crate::BuildingForm::Timber;
    let changed_form = cached_plan(&rules, &place, farm, &prices, "fixture").unwrap();
    assert_eq!(changed_form.wants[straw], 18);
}

#[test]
fn recipe_preference_and_cache_follow_price_and_stock_views() {
    use crate::swap_tests::good;
    let (rules, mut place, farm, mut prices) = cheese_plan_fixture();
    let cow = good(&rules, "cow_milk");
    let sheep = good(&rules, "sheep_milk");
    let salt = good(&rules, "sea_salt");
    let cached = |place: &crate::PlaceState, prices: &[u64]| {
        cached_plan(&rules, place, farm, prices, "fixture").unwrap()
    };
    let check_cold = |view: &crate::PlaceState, input_prices: &[u64], expected: &StockPlan| {
        view.supply_cache.0.lock().unwrap().disabled = true;
        assert_eq!(&cached(view, input_prices), expected);
        view.supply_cache.0.lock().unwrap().disabled = false;
    };
    let empty = cached(&place, &prices);
    check_cold(&place, &prices, &empty);
    assert_eq!(empty.wants[cow], 3650);
    place.buildings[farm].stock[sheep] = 1825;
    place.buildings[farm].stock[salt] = 58;
    let half = cached(&place, &prices);
    check_cold(&place, &prices, &half);
    assert_eq!(half.wants[cow], 1825);
    let mut book = crate::contracts::ContractBook::default();
    let mut hold = crate::contracts::EstateHold {
        pop: place.pops[0].id,
        place: place.id.clone(),
        ..Default::default()
    };
    hold.buildings.insert(
        u32::try_from(farm).unwrap(),
        BTreeMap::from([
            (
                crate::contracts::Resource::Good(u32::try_from(sheep).unwrap()),
                1825,
            ),
            (
                crate::contracts::Resource::Good(u32::try_from(salt).unwrap()),
                58,
            ),
        ]),
    );
    book.estates.insert(42, hold);
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let masked = locks.supply_view(&place, &rules).unwrap();
    assert_eq!(cached(&masked, &prices), empty);
    check_cold(&masked, &prices, &empty);
    assert_eq!(cached(&place, &prices), half);
    check_cold(&place, &prices, &half);
    prices[cow] = 2;
    prices[sheep] = 1;
    let sheep_preferred = cached(&masked, &prices);
    check_cold(&masked, &prices, &sheep_preferred);
    assert_eq!(
        (sheep_preferred.wants[cow], sheep_preferred.wants[sheep]),
        (0, 3650)
    );
    let cow_cheese = good(&rules, "cow_cheese");
    let sheep_cheese = good(&rules, "sheep_cheese");
    prices[cow] = 1;
    prices[sheep] = 1;
    prices[cow_cheese] = 10;
    prices[sheep_cheese] = 10;
    let tie = cached(&masked, &prices);
    assert_eq!((tie.wants[cow], tie.wants[sheep]), (3650, 0));
    check_cold(&masked, &prices, &tie);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows the same five buildings through every cache invalidation boundary."
)]
fn cached_plans_match_cold_plans_and_only_recompute_changed_buildings() {
    use crate::swap_tests::{add_building, good};
    let rules = rules();
    let mut place = crate::swap_tests::place(&rules, 3);
    for kind in ["farm", "farm", "farm", "monastery", "demesne"] {
        let index = add_building(&rules, &mut place, kind, 1);
        place.buildings[index]
            .level_records
            .push(crate::tests::level(0, 0, None, 13));
        place.buildings[index].method_levels[0] = 1;
    }
    let butter = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    place.buildings[2].level_records[0].method = u32::try_from(butter).unwrap();
    place.buildings[2].method_levels[0] = 0;
    place.buildings[2].method_levels[butter] = 1;
    let wood = good(&rules, "hardwood");
    let mut prices = place.prices_milli.clone();
    let compare = |place: &crate::PlaceState, prices: &[u64]| {
        for index in 0..5 {
            assert_eq!(
                cached_plan(&rules, place, index, prices, "supply.protection").unwrap(),
                cold_plan(&rules, place, index, prices)
            );
        }
    };
    for _ in 0..3 {
        compare(&place, &prices);
    }
    {
        let cache = place.supply_cache.0.lock().unwrap();
        assert_eq!((cache.target_computations, cache.plan_computations), (5, 5));
    }
    place.buildings[1].stock[wood] += 1;
    compare(&place, &prices);
    {
        let cache = place.supply_cache.0.lock().unwrap();
        assert_eq!((cache.target_computations, cache.plan_computations), (5, 6));
    }
    // An estate hold changes the planner view without moving physical stock.
    let mut book = crate::contracts::ContractBook::default();
    let mut hold = crate::contracts::EstateHold {
        pop: place.pops[0].id,
        place: place.id.clone(),
        ..Default::default()
    };
    hold.buildings.insert(
        1,
        BTreeMap::from([(
            crate::contracts::Resource::Good(u32::try_from(wood).unwrap()),
            1,
        )]),
    );
    book.estates.insert(42, hold);
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let masked = locks.supply_view(&place, &rules).unwrap();
    compare(&masked, &prices);
    compare(&masked, &prices);
    {
        let cache = place.supply_cache.0.lock().unwrap();
        assert_eq!((cache.target_computations, cache.plan_computations), (5, 7));
    }
    compare(&place, &prices); // release the hold, then deliver to another building
    place.buildings[2].stock[wood] += 1;
    compare(&place, &prices);
    place.buildings[3]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 500);
    compare(&place, &prices);
    place.buildings[3].recipe_state.pantry_fractions.insert(
        "hardwood".into(),
        crate::RecipeFraction {
            numerator: vec![1],
            denominator: vec![2],
        },
    );
    compare(&place, &prices);
    prices[wood] += 1;
    compare(&place, &prices);
    place.buildings[4]
        .level_records
        .push(crate::tests::level(1, 0, None, 13));
    compare(&place, &prices);
    place.supply_year += 1;
    compare(&place, &prices);
    // Saving and loading drops the derived cache while preserving the planner view.
    let state = crate::EconomyState {
        places: vec![place.clone()],
        ..Default::default()
    };
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let loaded = crate::EconomyState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
    let reloaded = &loaded.places[0];
    assert_eq!(reloaded.supply_cache.0.lock().unwrap().plan_computations, 0);
    compare(reloaded, &prices);
    assert_eq!(reloaded.supply_cache.0.lock().unwrap().plan_computations, 5);
}

#[test]
fn changing_one_levels_ore_factor_recomputes_its_cached_targets() {
    let rules = rules();
    let mut place = crate::swap_tests::place(&rules, 3);
    let index = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    place.buildings[index]
        .level_records
        .push(crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            None,
            13,
        ));
    place.buildings[index].method_levels[method] = 1;
    let prices: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let first = cached_plan(&rules, &place, index, &prices, "supply.protection").unwrap();
    assert_eq!(first, cold_plan(&rules, &place, index, &prices));
    let first_target = {
        let cache = place.supply_cache.0.lock().unwrap();
        assert_eq!(cache.target_computations, 1);
        cache.buildings[index][0]
            .as_ref()
            .unwrap()
            .targets
            .purposes
            .iter()
            .find(|purpose| matches!(&purpose.input, Input::Class { id, .. } if id == "tools"))
            .unwrap()
            .target
            .clone()
    };
    // CK-499 §3.3 adds 0.024 structural tools for this one-unit fixture.
    assert_eq!(first_target, ExactRatio::from_signed(128, 125));
    place.buildings[index].level_records[0].ore_factor_pm = 400;
    let second = cached_plan(&rules, &place, index, &prices, "supply.protection").unwrap();
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 2);
    assert_eq!(second, cold_plan(&rules, &place, index, &prices));
    let cached_target = place.supply_cache.0.lock().unwrap().buildings[index][0]
        .as_ref()
        .unwrap()
        .targets
        .purposes
        .iter()
        .find(|purpose| matches!(&purpose.input, Input::Class { id, .. } if id == "tools"))
        .unwrap()
        .target
        .clone();
    let targets = annual_targets(
        &rules,
        def,
        &place.buildings[index],
        place.supply_year,
        &prices,
    )
    .unwrap();
    let tools = targets
        .iter()
        .find(|purpose| matches!(&purpose.input, Input::Class { id, .. } if id == "tools"))
        .unwrap();
    assert_eq!(tools.target, ExactRatio::from_signed(53, 125));
    assert_eq!(cached_target, tools.target);
    assert_ne!(cached_target, first_target);
}

#[test]
fn changing_rules_instances_discards_cached_targets_and_plans() {
    use crate::swap_tests::add_building;
    let first = rules();
    let mut place = crate::swap_tests::place(&first, 1);
    let farm = add_building(&first, &mut place, "farm", 1);
    place.buildings[farm]
        .level_records
        .push(crate::tests::level(0, 0, None, 13));
    place.buildings[farm].method_levels[0] = 1;
    let prices = place.prices_milli.clone();
    let plan = cached_plan(&first, &place, farm, &prices, "supply.protection").unwrap();
    assert_eq!(plan, cold_plan(&first, &place, farm, &prices));
    let second = first.clone();
    assert!(!std::sync::Arc::ptr_eq(
        &first.supply_rules_identity.0,
        &second.supply_rules_identity.0
    ));
    let plan = cached_plan(&second, &place, farm, &prices, "supply.protection").unwrap();
    assert_eq!(plan, cold_plan(&second, &place, farm, &prices));
    let stats = place.supply_cache.0.lock().unwrap();
    assert_eq!((stats.target_computations, stats.plan_computations), (2, 2));
}

#[test]
fn changed_class_prices_choose_a_different_member_in_cached_wants() {
    use crate::swap_tests::{add_building, good};
    let mut rules = rules();
    let wood = good(&rules, "hardwood");
    let hemp = good(&rules, "hemp");
    rules.goods[hemp].supplies.insert("tools".into(), 1000);
    rules.goods[hemp].tags.push("tools".into());
    let mut place = crate::swap_tests::place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm]
        .level_records
        .push(crate::tests::level(0, 0, None, 13));
    place.buildings[farm].method_levels[0] = 1;
    let mut prices = place.prices_milli.clone();
    prices[wood] = 1;
    prices[hemp] = 10_000;
    let first = cached_plan(&rules, &place, farm, &prices, "supply.protection").unwrap();
    assert_eq!(first, cold_plan(&rules, &place, farm, &prices));
    assert!(first.wants[wood] > 0);
    prices[wood] = 10_000;
    prices[hemp] = 1;
    let second = cached_plan(&rules, &place, farm, &prices, "supply.protection").unwrap();
    assert_eq!(second, cold_plan(&rules, &place, farm, &prices));
    assert!(second.wants[hemp] > 0);
    assert_ne!(first.wants, second.wants);
}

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
    cold.supply_cache.0.lock().unwrap().disabled = true;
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
    let stats = cached.supply_cache.0.lock().unwrap();
    assert_eq!(stats.target_computations, 1);
    assert_eq!(
        stats.plan_computations, 3,
        "two assigned draws each refresh the changed building"
    );
}

#[test]
fn daily_price_and_owner_draw_paths_match_with_cache_disabled() {
    let (rules, place, _, _) = survival_draw_fixture();
    let mut cached = crate::EconomyState {
        places: vec![place],
        ..Default::default()
    };
    let mut cold = cached.clone();
    cold.places[0].supply_cache = Cache::default();
    cold.places[0].supply_cache.0.lock().unwrap().disabled = true;
    for day in [2, 3] {
        let date = ck_sim::Date {
            year: 768,
            month: 1,
            day,
            hour: 12,
        };
        let actual = crate::run_daily_economy(&rules, &mut cached, date).unwrap();
        let expected = crate::run_daily_economy(&rules, &mut cold, date).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(cached, cold);
    }
}

/// The building's cached plan is the one made afresh. Returns how often its year of work has been worked out.
fn like_cold(rules: &Rules, place: &crate::PlaceState, building: usize) -> usize {
    let prices = &place.prices_milli;
    let cached = cached_plan(rules, place, building, prices, "fixture").unwrap();
    assert_eq!(cached, cold_plan(rules, place, building, prices));
    place.supply_cache.0.lock().unwrap().target_computations
}

#[test]
fn a_levels_boat_and_the_homes_wood_are_seen_by_the_next_plan() {
    use crate::fuel::surplus::tests::{flat_rules, four_homes};
    let rules = flat_rules();
    let wood = crate::fixtures::good(&rules, "hardwood");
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
    let date = crate::fixtures::noon(769, 12, 1);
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
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 2);
    assert_eq!(place.supply_cache.0.lock().unwrap().plan_computations, 2);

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
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 2);
    assert_eq!(place.supply_cache.0.lock().unwrap().plan_computations, 2);

    // Promote the older vector (`day_prices`, currently in LRU slot 1) to slot 0 right before
    // inserting `third_prices`, so `moved_prices` becomes the LRU entry to be evicted.
    assert_eq!(
        cached_plan(&rules, &place, farm, &day_prices, "supply.protection").unwrap(),
        first_day
    );
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 2);
    assert_eq!(place.supply_cache.0.lock().unwrap().plan_computations, 2);

    // Inserting a third distinct price vector evicts the LRU slot (`moved_prices`).
    let third = cached_plan(&rules, &place, farm, &third_prices, "supply.protection").unwrap();
    assert_eq!(third, cold_plan(&rules, &place, farm, &third_prices));
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 3);
    assert_eq!(place.supply_cache.0.lock().unwrap().plan_computations, 3);

    // The promoted vector (`day_prices`) remains a hit with zero extra computations.
    assert_eq!(
        cached_plan(&rules, &place, farm, &day_prices, "supply.protection").unwrap(),
        first_day
    );
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 3);
    assert_eq!(place.supply_cache.0.lock().unwrap().plan_computations, 3);

    // The evicted vector (`moved_prices`) misses and causes exactly one new target + plan.
    assert_eq!(
        cached_plan(&rules, &place, farm, &moved_prices, "supply.protection").unwrap(),
        first_moved
    );
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 4);
    assert_eq!(place.supply_cache.0.lock().unwrap().plan_computations, 4);
}

#[test]
fn two_slot_mru_cache_refreshes_promoted_slot_after_condition_change() {
    use crate::swap_tests::good;
    let (mut rules, mut place, farm, prices_a) = cheese_plan_fixture();
    let cow = good(&rules, "cow_milk");
    let sheep = good(&rules, "sheep_milk");
    rules.goods[cow].spoil_ppm = 500_000;
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .spoil_pm
        .classes
        .insert("milk".into(), 500);
    let mut prices_b = prices_a.clone();
    prices_b[sheep] = prices_b[sheep].saturating_add(500);

    let disabled_plan = |p: &crate::PlaceState, pr: &[u64]| {
        let mut cold = p.clone();
        cold.supply_cache = Cache::default();
        cold.supply_cache.0.lock().unwrap().disabled = true;
        cached_plan(&rules, &cold, farm, pr, "fixture").unwrap()
    };

    // Warm slot 1 (`prices_a`) and slot 0 (`prices_b`) at full structural condition 120_000.
    place.buildings[farm].condition.value = 120_000;
    let full_a = cached_plan(&rules, &place, farm, &prices_a, "fixture").unwrap();
    let full_b = cached_plan(&rules, &place, farm, &prices_b, "fixture").unwrap();
    assert_eq!(full_a, disabled_plan(&place, &prices_a));
    assert_eq!(full_b, disabled_plan(&place, &prices_b));
    assert_eq!(full_a.wants[cow], 30);

    // Lower structural condition between B and re-requesting A; slot 1 must not be promoted stale.
    place.buildings[farm].condition.value = 60_000;
    let damaged_a = cached_plan(&rules, &place, farm, &prices_a, "fixture").unwrap();
    let expected_damaged_a = disabled_plan(&place, &prices_a);
    assert_eq!(damaged_a, expected_damaged_a);
    assert_eq!(damaged_a.wants[cow], 20);
    assert_ne!(damaged_a.wants[cow], full_a.wants[cow]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Differential multi-household meal cache test covers unlocked/locked reuse, draws, slaughter, and rollback."
)]
fn meal_place_cache_matches_uncached_across_households_locks_draws_slaughter_and_rollback() {
    let mut rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    rules.goods[oats].kcal = 600;
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.carcass_units > 0)
        .unwrap_or(0);

    for with_locks in [false, true] {
        let mut place = crate::fixtures::place(&rules, 3);
        let pop3 = place.pops[0].clone();
        place.pops.push(pop3);
        for (i, pop) in place.pops.iter_mut().enumerate() {
            pop.id = 100 + i as u64;
            pop.cells = crate::population::Population::default();
            pop.cells.men.adults = 1;
            pop.workers = 1;
            pop.dependents = 0;
        }
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 4);
        for pop in 0..4 {
            crate::swap_tests::own(&mut place, farm, pop, 1);
        }
        place.buildings[farm].stock[oats] = 20;
        place.buildings[farm].herds = vec![0; rules.herd_species.len()];
        place.buildings[farm].herds[cattle] = 4;
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::account(&mut place, house, 2, oats, 2);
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
        let ranch = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, ranch, 3, 1);
        place.buildings[ranch].herds = vec![0; rules.herd_species.len()];
        place.buildings[ranch].herds[cattle] = 3;

        let mut book = crate::contracts::ContractBook::default();
        if with_locks {
            book.capture_estate(&place, 0).unwrap();
            // Add unlocked personal food after capture so pop 0 still feeds purely from personal stock.
            place.pops[0].stock[oats] += 40;
        }
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        assert_eq!(!locks.is_empty(), with_locks);

        let owners = vec![
            vec![250, 250, 250, 0], // farm: pops 0..=2 (pop 3 cannot draw oats from farm)
            vec![334, 333, 333, 0], // storehouse: pops 0..=2
            vec![0, 0, 0, 1000],    // ranch: pop 3 only (forces emergency slaughter)
        ];
        let prices = place.prices_milli.clone();
        let make_ledger = || crate::DailyConsumptionLedger {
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
        let mut cache = crate::food_energy::MealPlaceCache::default();

        for pop in 0..4 {
            let mut turn_c = crate::OwnerTurn::outside();
            let mut turn_u = crate::OwnerTurn::outside();
            let meal_c = crate::food_energy::feed_noon_at_prices_in_place(
                &rules,
                &mut place_cached,
                pop,
                &owners,
                &mut allowances_cached,
                &crate::food_energy::FoodAhead::year(0),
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
            let meal_u = crate::food_energy::feed_noon_at_prices(
                &rules,
                &mut place_uncached,
                pop,
                &owners,
                &mut allowances_uncached,
                &crate::food_energy::FoodAhead::year(0),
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
                assert_eq!(cache.protected_day_builds, 1, "with_locks={with_locks}");
                assert_eq!(
                    cache.locked_supply_builds,
                    usize::from(with_locks),
                    "with_locks={with_locks}"
                );
            } else if pop == 2 {
                // Pop 2 drew from buildings/storehouse: cache refreshed.
                if with_locks {
                    assert!(
                        cache.locked_supply_builds >= 2,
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
        let mut rollback_cache = crate::food_energy::MealPlaceCache::default();
        let mut fail_place = staged_place.clone();
        let mut fail_allow = staged_allow.clone();
        let mut fail_ledger = staged_ledger.clone();
        let failed = (|| -> Option<()> {
            crate::food_energy::feed_noon_at_prices_in_place(
                &rules,
                &mut fail_place,
                0,
                &owners,
                &mut fail_allow,
                &crate::food_energy::FoodAhead::year(0),
                530_000,
                1,
                &mut fail_ledger,
                &prices,
                None,
                &locks,
                &mut crate::OwnerTurn::outside(),
                &mut rollback_cache,
            )?;
            assert!(
                rollback_cache.is_populated(),
                "pop 0 must warm the cache before pop 1 fails"
            );
            crate::food_energy::feed_noon_at_prices_in_place(
                &rules,
                &mut fail_place,
                1,
                &owners,
                &mut fail_allow,
                &crate::food_energy::FoodAhead::year(0),
                530_000,
                13,
                &mut fail_ledger,
                &prices,
                None,
                &locks,
                &mut crate::OwnerTurn::outside(),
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
            crate::food_energy::feed_noon_at_prices(
                &rules,
                &mut uncached_try_place,
                0,
                &owners,
                &mut uncached_try_allow,
                &crate::food_energy::FoodAhead::year(0),
                530_000,
                1,
                &mut uncached_try_ledger,
                &prices,
                None,
                &locks,
                &mut crate::OwnerTurn::outside(),
            )?;
            crate::food_energy::feed_noon_at_prices(
                &rules,
                &mut uncached_try_place,
                1,
                &owners,
                &mut uncached_try_allow,
                &crate::food_energy::FoodAhead::year(0),
                530_000,
                13,
                &mut uncached_try_ledger,
                &prices,
                None,
                &locks,
                &mut crate::OwnerTurn::outside(),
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
            .resize(tx_place.pops.len(), crate::Employment::default());
    }
    tx_place.pops[0].stock[wood] = 20;
    tx_place.pops[0].stock[oats] = 20;
    tx_place.pops[1].stock[wood] = 20;
    tx_place.pops[1].stock[oats] = 20;
    tx_place.pops[1].consumption.pantry_kcal = vec![0; 1]; // triggers meal failure on pop 1
    let mut tx_state = crate::EconomyState {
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
    assert!(crate::run_daily_consumption(&rules, &mut tx_state, date).is_err());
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
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let salt = crate::fixtures::good(&rules, "sea_salt");
    let mut place = crate::fixtures::place(&rules, 2);
    for (i, pop) in place.pops.iter_mut().enumerate() {
        pop.id = 10 + i as u64;
        pop.cells = crate::population::Population::default();
        pop.cells.men.adults = 1;
        pop.workers = 1;
        pop.dependents = 0;
        pop.consumption.salt_pantry_milli = 0;
        pop.stock[oats] = 20;
    }
    place.pops[0].stock[salt] = 1;
    let mut book = crate::contracts::ContractBook::default();
    let mut hold = crate::contracts::EstateHold {
        pop: place.pops[0].id,
        place: place.id.clone(),
        ..Default::default()
    };
    hold.personal.insert(u32::try_from(salt).unwrap(), 1);
    book.estates.insert(place.pops[0].id, hold);
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let prices = place.prices_milli.clone();
    let make_ledger = || crate::DailyConsumptionLedger {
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
    let mut cache = crate::food_energy::MealPlaceCache::default();

    // Pop 0 feeds from unlocked oats and opens its 1 unit of locked sea_salt.
    assert!(
        crate::food_energy::feed_noon_at_prices_in_place(
            &rules,
            &mut cached_place,
            0,
            &[],
            &mut cached_allow,
            &crate::food_energy::FoodAhead::year(0),
            530_000,
            1,
            &mut cached_ledger,
            &prices,
            None,
            &locks,
            &mut crate::OwnerTurn::outside(),
            &mut cache,
        )
        .is_some()
    );
    assert!(
        crate::food_energy::feed_noon_at_prices(
            &rules,
            &mut uncached_place,
            0,
            &[],
            &mut uncached_allow,
            &crate::food_energy::FoodAhead::year(0),
            530_000,
            1,
            &mut uncached_ledger,
            &prices,
            None,
            &locks,
            &mut crate::OwnerTurn::outside(),
        )
        .is_some()
    );
    assert_eq!(cached_place.pops[0].stock[salt], 0);
    assert_eq!(cached_place, uncached_place);

    // Pop 1 must now fail on BOTH cached and uncached because pop 0's personal salt hold is violated.
    let before_pop1 = cached_place.clone();
    assert!(
        crate::food_energy::feed_noon_at_prices_in_place(
            &rules,
            &mut cached_place,
            1,
            &[],
            &mut cached_allow,
            &crate::food_energy::FoodAhead::year(0),
            530_000,
            1,
            &mut cached_ledger,
            &prices,
            None,
            &locks,
            &mut crate::OwnerTurn::outside(),
            &mut cache,
        )
        .is_none()
    );
    assert!(
        crate::food_energy::feed_noon_at_prices(
            &rules,
            &mut uncached_place,
            1,
            &[],
            &mut uncached_allow,
            &crate::food_energy::FoodAhead::year(0),
            530_000,
            1,
            &mut uncached_ledger,
            &prices,
            None,
            &locks,
            &mut crate::OwnerTurn::outside(),
        )
        .is_none()
    );
    assert_eq!(cached_place, before_pop1);
    assert_eq!(uncached_place, before_pop1);

    // 2. Winter hospitality (Dec 1) in ExplicitMeal: skipped hospitality lord (pop 1) draws fuel
    // from `farm` between ordinary households pop 0 and pop 2, and must invalidate `meal_cache`
    // before pop 2 runs.
    let (hosp_rules, mut hosp_place, farm, wood) = survival_draw_fixture();
    let hosp_oats = crate::fixtures::good(&hosp_rules, "oats");
    let hosp_kind = hosp_rules
        .contract_kinds
        .iter()
        .find(|k| k.has_effect("winter_hospitality"))
        .expect("shipped rules include a winter_hospitality contract kind")
        .id
        .clone();
    hosp_place.pops[0].id = 1;
    hosp_place.pops[0].cells = crate::population::Population::default();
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
            .resize(hosp_place.pops.len(), crate::Employment::default());
    }
    crate::swap_tests::own(&mut hosp_place, farm, 1, 1);
    crate::swap_tests::own(&mut hosp_place, farm, 2, 1);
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
    let mut contracts = crate::contracts::ContractBook::default();
    contracts.records.insert(
        1,
        crate::contracts::Contract {
            kind: hosp_kind,
            parties: [2, 1], // lord=2 (pop 1), base client=1 (pop 0)
            start: 0,
            number: 1,
            schedule: crate::contracts::Schedule::new(
                dec1,
                crate::contracts::Period::Monthly,
                None,
            )
            .unwrap(),
            directions: Vec::new(),
        },
    );
    let mut hosp_state = crate::EconomyState {
        places: vec![hosp_place],
        contracts,
        ..Default::default()
    };
    let mut hosp_cold = hosp_state.clone();
    hosp_cold.places[0].supply_cache = Cache::default();
    hosp_cold.places[0].supply_cache.0.lock().unwrap().disabled = true;

    let actual = crate::run_daily_consumption(&hosp_rules, &mut hosp_state, dec1).unwrap();
    let (_, protected_builds) = crate::daily_consumption::last_meal_cache_builds();
    let expected = crate::run_daily_consumption(&hosp_rules, &mut hosp_cold, dec1).unwrap();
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
    let oats = crate::fixtures::good(&rules, "oats");
    let mut pop1 = place.pops[0].clone();
    pop1.id = 2;
    let mut pop2 = place.pops[0].clone();
    pop2.id = 3;
    place.pops.push(pop1);
    place.pops.push(pop2);
    for building in &mut place.buildings {
        building
            .employment
            .resize(place.pops.len(), crate::Employment::default());
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts
                .pops
                .resize(place.pops.len(), vec![0; rules.goods.len()]);
        }
    }
    crate::swap_tests::own(&mut place, farm, 1, 1);
    crate::swap_tests::own(&mut place, farm, 2, 1);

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

    let mut state = crate::EconomyState {
        places: vec![place],
        ..Default::default()
    };
    let mut cold = state.clone();
    cold.places[0].supply_cache = Cache::default();
    cold.places[0].supply_cache.0.lock().unwrap().disabled = true;

    let date = ck_sim::Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    let actual = crate::run_daily_consumption(&rules, &mut state, date).unwrap();
    let (_, protected_builds) = crate::daily_consumption::last_meal_cache_builds();
    let expected = crate::run_daily_consumption(&rules, &mut cold, date).unwrap();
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

#[test]
fn single_price_condition_change_drops_milk_wants_to_match_cold_plan() {
    use crate::swap_tests::good;
    let (mut rules, mut place, farm, prices_a) = cheese_plan_fixture();
    let cow = good(&rules, "cow_milk");
    rules.goods[cow].spoil_ppm = 500_000;
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .spoil_pm
        .classes
        .insert("milk".into(), 500);

    let disabled_plan = |p: &crate::PlaceState, pr: &[u64]| {
        let mut cold = p.clone();
        cold.supply_cache = Cache::default();
        cold.supply_cache.0.lock().unwrap().disabled = true;
        cached_plan(&rules, &cold, farm, pr, "fixture").unwrap()
    };

    place.buildings[farm].condition.value = 120_000;
    let full_a = cached_plan(&rules, &place, farm, &prices_a, "fixture").unwrap();
    assert_eq!(full_a, disabled_plan(&place, &prices_a));
    assert_eq!(full_a.wants[cow], 30);
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 1);

    place.buildings[farm].condition.value = 60_000;
    let damaged_a = cached_plan(&rules, &place, farm, &prices_a, "fixture").unwrap();
    assert_eq!(damaged_a, disabled_plan(&place, &prices_a));
    assert_eq!(damaged_a.wants[cow], 20);
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 2);
}

#[test]
fn repair_carry_change_alone_recomputes_targets_and_matches_cold_plan() {
    let (rules, mut place, farm, _) = survival_draw_fixture();
    let prices_a = place.prices_milli.clone();
    let disabled_plan = |p: &crate::PlaceState, pr: &[u64]| {
        let mut cold = p.clone();
        cold.supply_cache = Cache::default();
        cold.supply_cache.0.lock().unwrap().disabled = true;
        cached_plan(&rules, &cold, farm, pr, "fixture").unwrap()
    };

    place.buildings[farm].condition.value = 100_000;
    place.buildings[farm].condition.recovery_carry = ExactRatio::ZERO;
    place.buildings[farm].condition.repair_intent = Some(crate::building_condition::RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::from([(
            "straw".into(),
            crate::building_condition::RepairAmount(ExactRatio::from(20)),
        )]),
        plan: None,
    });

    let before = cached_plan(&rules, &place, farm, &prices_a, "fixture").unwrap();
    let expected_before = disabled_plan(&place, &prices_a);
    assert_eq!(before.wants, expected_before.wants);
    assert_eq!(before.protected, expected_before.protected);
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 1);

    place.buildings[farm].condition.recovery_carry = ExactRatio::new(1.into(), 2.into());
    let after = cached_plan(&rules, &place, farm, &prices_a, "fixture").unwrap();
    let expected_after = disabled_plan(&place, &prices_a);
    assert_eq!(after.wants, expected_after.wants);
    assert_eq!(after.protected, expected_after.protected);
    assert_eq!(place.supply_cache.0.lock().unwrap().target_computations, 2);
}

fn milk_only_farm_fixture() -> (Rules, crate::PlaceState, usize) {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let milk_method =
        def.methods
            .iter()
            .position(|m| {
                m.recipes.iter().any(
                    |r| matches!(&r.input, crate::RecipeInput::Milk(animal) if animal == "cattle"),
                ) && m.recipes.iter().all(|r| {
                    !matches!(
                        r.input,
                        crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
                    ) && r.extra_inputs.is_empty()
                })
            })
            .expect("shipped farm has a pure cattle milking method");
    let herd_method = def
        .methods
        .iter()
        .position(|m| m.herding.as_deref() == Some("cattle"))
        .expect("shipped farm has a cattle herding method");
    let cow_species = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    let make_record = |number: u32, method: usize| crate::LevelRecord {
        ore_claim: None,
        ore_factor_pm: 1000,
        weight_pm: 1000,
        boat: None,
        boat_wear: crate::boat_wear::BoatWear::default(),
        paused: false,
        number,
        method: u32::try_from(method).unwrap(),
        ground: Some("pasture".into()),
        paydays: crate::MATURE_PAYDAYS,
        paydays_at_pause: None,
        paused_month: None,
        unpaid_work: BTreeMap::new(),
        unpaid_month: BTreeMap::new(),
        upkeep_year: BTreeMap::new(),
        shear_month: crate::upkeep::ShearMonth::default(),
        last_switch: None,
        byproduct_carries: BTreeMap::new(),
    };
    place.buildings[farm].units = 2;
    place.buildings[farm].levels = 2;
    place.buildings[farm].method_levels = vec![0; def.methods.len()];
    place.buildings[farm].method_levels[herd_method] += 1;
    place.buildings[farm].method_levels[milk_method] += 1;
    place.buildings[farm].level_records =
        vec![make_record(0, herd_method), make_record(1, milk_method)].into();
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.buildings[farm].herds[cow_species] = 20;
    place.buildings[farm].herd_grazing_sums = vec![0; rules.herd_species.len()];
    place.buildings[farm].herd_grazing_sums[cow_species] = 1000;
    place.buildings[farm].recipe_state.culture = Some("connachta".into());
    (rules, place, farm)
}

#[test]
fn projected_milk_food_cache_validates_bounds_stock_overflow_and_spoilage() {
    let (rules, place, farm) = milk_only_farm_fixture();
    // Empty place and out-of-range index return DataError instead of panicking.
    let empty_place = crate::fixtures::place(&rules, 1);
    assert!(recipe::projected_milk_food_cached(&rules, &empty_place, 0, 768, 5).is_err());
    assert!(recipe::projected_milk_food_cached(&rules, &place, farm + 1, 768, 5).is_err());

    let cold = recipe::projected_milk_food(&rules, &place.buildings[farm], 768, 5).unwrap();
    let warm = recipe::projected_milk_food_cached(&rules, &place, farm, 768, 5).unwrap();
    assert!(warm > 0);
    assert_eq!(warm, cold);

    // Raising the milk output good's stock to u64::MAX must invalidate the warm cache and match cold Err.
    let cow_milk = crate::fixtures::good(&rules, "cow_milk");
    let mut overflow_place = place.clone();
    assert_eq!(
        recipe::projected_milk_food_cached(&rules, &overflow_place, farm, 768, 5).unwrap(),
        cold
    );
    overflow_place.buildings[farm].stock[cow_milk] = u64::MAX;
    assert!(recipe::projected_milk_food(&rules, &overflow_place.buildings[farm], 768, 5).is_err());
    assert!(recipe::projected_milk_food_cached(&rules, &overflow_place, farm, 768, 5).is_err());

    // Truncated stock vector must return DataError (never panic) on both cold and warm cache lookups.
    let mut short_cold = place.clone();
    short_cold.buildings[farm].stock.truncate(1);
    assert!(recipe::projected_milk_food(&rules, &short_cold.buildings[farm], 768, 5).is_err());
    assert!(recipe::projected_milk_food_cached(&rules, &short_cold, farm, 768, 5).is_err());
    let mut short_warm = place.clone();
    assert_eq!(
        recipe::projected_milk_food_cached(&rules, &short_warm, farm, 768, 5).unwrap(),
        cold
    );
    short_warm.buildings[farm].stock.truncate(1);
    assert!(recipe::projected_milk_food_cached(&rules, &short_warm, farm, 768, 5).is_err());
}

#[test]
fn projected_milk_food_cache_isolates_spoiled_milli_and_fraction_invalidation() {
    let (rules, place, farm) = milk_only_farm_fixture();
    let cold = recipe::projected_milk_food(&rules, &place.buildings[farm], 768, 5).unwrap();
    assert!(cold > 0);
    // Milk that stands alone never looks at what is spoiled. This is the one figure that differs from the forecast before CK-805: where
    // a farm's other work cannot be reckoned at all, the picture shows the farm's milk and no longer nought.
    let mut alone = place.clone();
    let state = &mut alone.buildings[farm].recipe_state;
    state.pantry_milli.insert("oats".into(), 1);
    state.spoiled_milli.insert("oats".into(), u64::MAX);
    assert_eq!(
        recipe::projected_milk_food_cached(&rules, &alone, farm, 768, 5).unwrap(),
        cold
    );

    // The rest is for a milking method that does other work too.
    let mut rules = rules.clone();
    let milking = place.buildings[farm].level_records[1].method as usize;
    let definition = rules.buildings.iter_mut().find(|def| def.id == "farm");
    let method = &mut definition.unwrap().methods[milking];
    let mut other = method.recipes[0].clone();
    other.input = crate::RecipeInput::Good("cow_cheese".into());
    other.season = None;
    method.recipes.push(other);
    assert_eq!(
        recipe::projected_milk_food(&rules, &place.buildings[farm], 768, 5).unwrap(),
        cold
    );

    // Warm with unused pantry entry already present and non-overflowing spoiled_milli,
    // then mutate ONLY spoiled_milli so spoiled_inputs alone must invalidate the cache.
    let mut spoil_overflow = place.clone();
    spoil_overflow.buildings[farm]
        .recipe_state
        .pantry_milli
        .insert("oats".into(), 1);
    spoil_overflow.buildings[farm]
        .recipe_state
        .spoiled_milli
        .insert("oats".into(), 0);
    assert_eq!(
        recipe::projected_milk_food_cached(&rules, &spoil_overflow, farm, 768, 5).unwrap(),
        cold
    );
    spoil_overflow.buildings[farm]
        .recipe_state
        .spoiled_milli
        .insert("oats".into(), u64::MAX);
    assert!(recipe::projected_milk_food(&rules, &spoil_overflow.buildings[farm], 768, 5).is_err());
    assert!(recipe::projected_milk_food_cached(&rules, &spoil_overflow, farm, 768, 5).is_err());

    // Warm with pantry_fractions = 1/2 and spoiled_milli = u64::MAX (succeeds: no whole carry),
    // then mutate ONLY spoiled_fractions = 1/2 so spoiled_fractions alone must invalidate the cache.
    let mut frac_place = place;
    frac_place.buildings[farm]
        .recipe_state
        .pantry_fractions
        .insert(
            "oats".into(),
            crate::RecipeFraction {
                numerator: vec![1],
                denominator: vec![2],
            },
        );
    frac_place.buildings[farm]
        .recipe_state
        .spoiled_milli
        .insert("oats".into(), u64::MAX);
    assert_eq!(
        recipe::projected_milk_food_cached(&rules, &frac_place, farm, 768, 5).unwrap(),
        cold
    );
    frac_place.buildings[farm]
        .recipe_state
        .spoiled_fractions
        .insert(
            "oats".into(),
            crate::RecipeFraction {
                numerator: vec![1],
                denominator: vec![2],
            },
        );
    assert!(recipe::projected_milk_food(&rules, &frac_place.buildings[farm], 768, 5).is_err());
    assert!(recipe::projected_milk_food_cached(&rules, &frac_place, farm, 768, 5).is_err());
}

/// The milk of a building whose levels do all kinds of work is that of the whole building's year.
#[test]
fn milk_alone_is_the_milk_of_the_whole_farms_year() {
    let (rules, place, farm) = milk_only_farm_fixture();
    let definition = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let method = |id: &str| {
        let at = definition.methods.iter().position(|method| method.id == id);
        u32::try_from(at.unwrap()).unwrap()
    };
    let species = |animal: &str| {
        let mut all = rules.herd_species.iter();
        all.position(|species| species.animal == animal).unwrap()
    };
    let mut building = place.buildings[farm].clone();
    let milking = building.level_records[1].clone();
    for id in ["milking", "butter_making", "cheese_making", "butchering"] {
        let mut record = milking.clone();
        record.number = u32::try_from(building.level_records.len()).unwrap();
        record.method = method(id);
        building.method_levels[record.method as usize] += 1;
        building.level_records.push(record);
        building.levels += 1;
        building.units += 1;
    }
    // One level stands still today. The forecast counts it.
    building.level_records[2].paused = true;
    building.herds[species("sheep")] = 90;
    building.stock.fill(5_000);
    let mut seen = BTreeSet::new();
    for (cattle, sheep) in [(0, 0), (1, 0), (20, 90), (400, 0), (0, 3_000), (300, 2_000)] {
        building.herds[species("cattle")] = cattle;
        building.herds[species("sheep")] = sheep;
        for (year, month) in [(767, 3), (768, 1), (768, 12)] {
            let mut place = place.clone();
            place.buildings[farm] = building.clone();
            let alone = recipe::projected_milk_food(&rules, &building, year, month).unwrap();
            let whole = recipe::milk_food_of_the_whole_year(&rules, &building, year, month);
            assert_eq!(alone, whole.unwrap(), "{cattle} {sheep} {year} {month}");
            let cached = |place: &crate::PlaceState| {
                recipe::projected_milk_food_cached(&rules, place, farm, year, month).unwrap()
            };
            assert_eq!(cached(&place), alone);
            // Neither the store nor the pantry nor the hands change it.
            place.buildings[farm].stock.fill(7);
            let state = &mut place.buildings[farm].recipe_state;
            state.pantry_milli.insert("cow_milk".into(), 900);
            place.buildings[farm].employment.clear();
            assert_eq!(cached(&place), alone);
            let whole =
                recipe::milk_food_of_the_whole_year(&rules, &place.buildings[farm], year, month);
            assert_eq!(whole.unwrap(), alone);
            seen.insert(alone);
        }
    }
    assert!(seen.len() > 6 && seen.contains(&0));
}
