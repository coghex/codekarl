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
        cache.buildings[index]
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
    let cached_target = place.supply_cache.0.lock().unwrap().buildings[index]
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
