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
    let mut book = ck_economy::contracts::ContractBook::default();
    let mut hold = ck_economy::contracts::EstateHold {
        pop: place.pops[0].id,
        place: place.id.clone(),
        ..Default::default()
    };
    hold.buildings.insert(
        u32::try_from(farm).unwrap(),
        BTreeMap::from([
            (
                ck_economy::contracts::Resource::Good(u32::try_from(sheep).unwrap()),
                1825,
            ),
            (
                ck_economy::contracts::Resource::Good(u32::try_from(salt).unwrap()),
                58,
            ),
        ]),
    );
    book.estates.insert(42, hold);
    let locks = ck_economy::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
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
            .push(crate::fixtures::level(0, 0, None, 13));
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
    let mut book = ck_economy::contracts::ContractBook::default();
    let mut hold = ck_economy::contracts::EstateHold {
        pop: place.pops[0].id,
        place: place.id.clone(),
        ..Default::default()
    };
    hold.buildings.insert(
        1,
        BTreeMap::from([(
            ck_economy::contracts::Resource::Good(u32::try_from(wood).unwrap()),
            1,
        )]),
    );
    book.estates.insert(42, hold);
    let locks = ck_economy::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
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
        .push(crate::fixtures::level(1, 0, None, 13));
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
        .push(crate::fixtures::level(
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
        .push(crate::fixtures::level(0, 0, None, 13));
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
        .push(crate::fixtures::level(0, 0, None, 13));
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
        boat_wear: ck_economy::internal::production_tests::state_records::BoatWear::default(),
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
        shear_month: ck_economy::upkeep::ShearMonth::default(),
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
