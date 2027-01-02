//! Annual targets, perishable supply, and alternative recipes.

use super::*;

#[test]
fn ck518_structural_and_repair_rows_share_each_members_keep_limit() {
    let mut rules = crate::fixtures::shipped();
    let straw = crate::fixtures::good(&rules, "straw");
    let brush = crate::fixtures::good(&rules, "brushwood");
    rules.goods[straw].spoil_ppm = 70_000;
    rules.goods[brush].spoil_ppm = 289;
    rules
        .building_class_values
        .entry("straw".into())
        .or_default()
        .insert("brushwood".into(), 1_000);
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let mut prices = place.prices_milli.clone();
    prices[straw] = 1_000;
    prices[brush] = 2_000;
    let mut purposes = vec![
        Purpose {
            input: Input::BuildingClass("straw".into()),
            target: q(568, 25),
            daily_use: None,
            backed: BTreeMap::new(),
            makes: Vec::new(),
        },
        Purpose {
            input: Input::BuildingClass("straw".into()),
            target: q(142, 1),
            daily_use: Some(q(71, 150)),
            backed: BTreeMap::new(),
            makes: Vec::new(),
        },
    ];
    let building = &place.buildings[farm];
    let plan = plan_stock(&rules, building, &prices, &purposes).unwrap();
    assert_eq!((plan.wants[straw], plan.wants[brush]), (6, 159));
    assert_eq!(
        target_cap_bounded(&rules, building, &prices, straw, &purposes).unwrap(),
        6
    );
    assert_eq!(
        target_cap_bounded(&rules, building, &prices, brush, &purposes).unwrap(),
        159
    );
    // An unlocked view excludes four already-backed repair units; they still consume its cap.
    place.buildings[farm].stock[straw] = 1;
    purposes[1].target = q(138, 1);
    purposes[1].backed.insert(straw, q(4, 1));
    let with_reserve = plan_stock(&rules, &place.buildings[farm], &prices, &purposes).unwrap();
    assert_eq!(
        (with_reserve.wants[straw], with_reserve.wants[brush]),
        (1, 159)
    );
    rules
        .building_class_values
        .entry("wood".into())
        .or_default()
        .insert("brushwood".into(), 0);
    let physical = &mut place.buildings[farm];
    physical.units = 5;
    physical.condition.value = 60_000;
    physical.stock[straw] = 5;
    physical.condition.repair_intent = Some(ck_economy::building_condition::RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::from([(
            "straw".into(),
            ck_economy::building_condition::RepairAmount(q(142, 1)),
        )]),
        plan: None,
    });
    physical.condition.repair_reserve.insert(
        ck_economy::building_condition::RepairSource::Building,
        BTreeMap::from([(
            u32::try_from(straw).unwrap(),
            ck_economy::building_condition::RepairReserveLot {
                pantry_milli: 0,
                earmarked_units: 4,
                reserved_milli: 4_000,
            },
        )]),
    );
    let physical = physical.clone();
    let mut view = physical.clone();
    view.stock[straw] = 1;
    view.condition.repair_reserve.clear();
    credit_repair_reserve(&rules, &mut view, &physical).unwrap();
    let orders = plan_order_view_with_reserve(&rules, &view, &physical, 768, &prices).unwrap();
    assert_eq!((orders.wants[straw], orders.wants[brush]), (1, 159));
}

#[test]
fn ck518_direct_building_input_orders_only_keep_days() {
    let mut rules = crate::fixtures::rules();
    let good = crate::fixtures::good(&rules, "oats");
    rules.goods[good].spoil_ppm = 500_000;
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let purpose = Purpose {
        input: Input::Good(good),
        target: q(73, 1),
        daily_use: None,
        backed: BTreeMap::new(),
        makes: Vec::new(),
    };
    let building = &mut place.buildings[farm];
    building.stock[good] = 0;
    let empty = plan_stock(
        &rules,
        building,
        &place.prices_milli,
        std::slice::from_ref(&purpose),
    )
    .unwrap();
    assert_eq!(empty.wants[good], 1);
    building.stock[good] = 2;
    let held = plan_stock(&rules, building, &place.prices_milli, &[purpose]).unwrap();
    assert_eq!(held.wants[good], 0);
    assert_eq!(building.stock[good], 2);
}

#[test]
fn ck518_class_input_passes_the_rest_to_a_preserved_member() {
    let mut rules = crate::fixtures::rules();
    let fresh = crate::fixtures::good(&rules, "oats");
    let preserved = crate::fixtures::good(&rules, "barley");
    for index in [fresh, preserved] {
        rules.goods[index].tags.push("fixture_class".into());
        rules.goods[index]
            .supplies
            .insert("fixture_class".into(), 1000);
    }
    rules.goods[fresh].spoil_ppm = 70_000;
    rules.goods[preserved].spoil_ppm = 0;
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.prices_milli[fresh] = 1000;
    place.prices_milli[preserved] = 2000;
    let purpose = class("fixture_class", q(3650, 1));
    let building = &mut place.buildings[farm];
    building.stock[fresh] = 0;
    building.stock[preserved] = 0;
    let plan = plan_stock(
        &rules,
        building,
        &place.prices_milli,
        std::slice::from_ref(&purpose),
    )
    .unwrap();
    assert_eq!((plan.wants[fresh], plan.wants[preserved]), (100, 3550));
    building.stock[fresh] = 120;
    let plan = plan_stock(&rules, building, &place.prices_milli, &[purpose]).unwrap();
    assert_eq!((plan.wants[fresh], plan.wants[preserved]), (0, 3530));
    assert_eq!(building.stock[fresh], 120);
}

#[test]
fn ck499_annual_structural_target_tracks_capacity_even_when_paused() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    place.buildings[farm].units = 5;
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    crate::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].level_records[0].paused = true;
    let prices = rules
        .goods
        .iter()
        .map(|item| item.base_price * 1000)
        .collect::<Vec<_>>();
    let targets = annual_targets(&rules, definition, &place.buildings[farm], 768, &prices).unwrap();
    let straw = targets
        .iter()
        .find(|purpose| matches!(&purpose.input, Input::BuildingClass(id) if id == "straw"))
        .unwrap();
    assert_eq!(straw.target, ExactRatio::from_signed(568, 25));
    place.buildings[farm].units = 1;
    place.buildings[farm].level_records.clear();
    place.buildings[farm].method_levels[method] = 0;
    let reduced = annual_targets(&rules, definition, &place.buildings[farm], 768, &prices).unwrap();
    let straw = reduced
        .iter()
        .find(|purpose| matches!(&purpose.input, Input::BuildingClass(id) if id == "straw"))
        .unwrap();
    assert_eq!(straw.target, ExactRatio::from_signed(568, 125));
}

#[test]
fn alternatives_share_one_year_through_the_cached_plan() {
    use crate::swap_tests::good;
    let (rules, mut place, farm, prices) = cheese_plan_fixture();
    let cow = good(&rules, "cow_milk");
    let sheep = good(&rules, "sheep_milk");
    let salt = good(&rules, "sea_salt");
    let plan =
        |place: &crate::PlaceState| cached_plan(&rules, place, farm, &prices, "fixture").unwrap();
    let empty = plan(&place);
    assert_eq!(
        (empty.wants[cow], empty.wants[sheep], empty.wants[salt]),
        (3650, 0, 115)
    );
    place.buildings[farm].stock[sheep] = 1825;
    place.buildings[farm].stock[salt] = 58;
    let half = plan(&place);
    assert_eq!(
        (half.wants[cow], half.wants[sheep], half.wants[salt]),
        (1825, 0, 57)
    );
    assert_eq!((half.protected[sheep], half.protected[salt]), (1825, 58));
    place.buildings[farm].stock[sheep] = 1;
    place.buildings[farm].stock[salt] = 1;
    let pound = plan(&place);
    assert_eq!(
        (pound.wants[cow], pound.wants[sheep], pound.wants[salt]),
        (3649, 0, 114)
    );
    assert_eq!(pound.protected[salt], 1);
    place.buildings[farm].stock[sheep] = 1825;
    place.buildings[farm].stock[salt] = 0;
    let no_salt = plan(&place);
    assert_eq!(
        (
            no_salt.wants[cow],
            no_salt.wants[sheep],
            no_salt.wants[salt]
        ),
        (3650, 0, 115)
    );
    assert_eq!(no_salt.protected[sheep], 0);
}

#[test]
fn containers_follow_the_actual_shared_recipe_year() {
    use crate::swap_tests::good;
    let (rules, place, farm, prices) = cheese_plan_fixture();
    let building = &place.buildings[farm];
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let groups = group::groups(&rules, def, building, place.supply_year, &prices).unwrap();
    for (milk, salt) in [(0, 0), (1825, 58), (1, 1)] {
        let mut stock = building.stock.clone();
        stock[good(&rules, "sheep_milk")] = milk;
        stock[good(&rules, "sea_salt")] = salt;
        let mut pantry = vec![q(0, 1); rules.goods.len()];
        let plan = group::plan(
            &rules,
            building,
            &prices,
            &mut stock,
            &mut pantry,
            &groups[0],
        )
        .unwrap();
        assert_eq!(&groups[0].full_containers + plan.container_delta, q(73, 40));
    }
}

#[test]
fn alternative_recipes_share_opened_and_unopened_fractions() {
    use crate::swap_tests::good;
    let (rules, place, farm, prices) = cheese_plan_fixture();
    let building = &place.buildings[farm];
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let groups = group::groups(&rules, def, building, place.supply_year, &prices).unwrap();
    let sheep = good(&rules, "sheep_milk");
    let salt = good(&rules, "sea_salt");
    let mut stock = building.stock.clone();
    stock[sheep] = 1;
    stock[salt] = 1;
    let mut pantry = vec![q(0, 1); rules.goods.len()];
    pantry[salt] = q(1, 2);
    let plan = group::plan(
        &rules,
        building,
        &prices,
        &mut stock,
        &mut pantry,
        &groups[0],
    )
    .unwrap();
    let cheese = good(&rules, "cow_cheese");
    let lots = plan.lots.iter().filter(|lot| lot.good == salt);
    let lots: Vec<_> = lots.map(|lot| (lot.units, &lot.makes[..])).collect();
    assert_eq!(lots, [(113, &[cheese][..])]);
    assert_eq!(stock[salt], 0);
    assert_eq!(pantry[salt], q(0, 1));
}

#[test]
fn ck518_alternative_recipe_cap_uses_full_work_daily_need() {
    use crate::swap_tests::good;
    let (mut rules, mut place, farm, prices) = cheese_plan_fixture();
    let cow = good(&rules, "cow_milk");
    let sheep = good(&rules, "sheep_milk");
    let salt = good(&rules, "sea_salt");
    rules.goods[cow].spoil_ppm = 500_000;
    rules.goods[sheep].spoil_ppm = 0;
    place.buildings[farm].stock[sheep] = 1825;
    place.buildings[farm].stock[salt] = 58;
    let plan = cached_plan(&rules, &place, farm, &prices, "fixture").unwrap();
    assert_eq!(plan.protected[sheep], 1825);
    assert_eq!(plan.wants[cow], 10);
}

#[test]
fn single_recipe_methods_keep_the_accepted_targets_and_plans() {
    use crate::swap_tests::add_building;
    let rules = rules();
    let methods: Vec<_> = rules
        .buildings
        .iter()
        .flat_map(|def| {
            def.methods
                .iter()
                .filter(|method| method.recipes.len() == 1 && method.producer.is_some())
                .map(move |method| (def.id.as_str(), method.id.as_str()))
        })
        .collect();
    assert!(methods.len() >= 5);
    for (kind, method_id) in methods {
        let mut place = crate::swap_tests::place(&rules, 1);
        let index = add_building(&rules, &mut place, kind, 1);
        let def = rules.buildings.iter().find(|def| def.id == kind).unwrap();
        let method = def.methods.iter().position(|m| m.id == method_id).unwrap();
        place.buildings[index].method_levels[method] = 1;
        place.buildings[index]
            .level_records
            .push(crate::fixtures::level(
                0,
                u32::try_from(method).unwrap(),
                None,
                13,
            ));
        let prices = &place.prices_milli;
        let targets = annual_targets(
            &rules,
            def,
            &place.buildings[index],
            place.supply_year,
            prices,
        )
        .unwrap();
        assert!(
            group::groups(
                &rules,
                def,
                &place.buildings[index],
                place.supply_year,
                prices
            )
            .unwrap()
            .is_empty()
        );
        assert_eq!(
            cached_plan(&rules, &place, index, prices, "test").unwrap(),
            plan_stock(&rules, &place.buildings[index], prices, &targets).unwrap(),
            "{kind}/{method_id}"
        );
    }
}

#[test]
fn cheese_caps_stay_full_year_and_other_methods_keep_their_own_year() {
    use crate::swap_tests::good;
    let (rules, mut place, farm, prices) = cheese_plan_fixture();
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let targets = annual_targets(
        &rules,
        def,
        &place.buildings[farm],
        place.supply_year,
        &prices,
    )
    .unwrap();
    for (id, expected) in [("cow_milk", 3650), ("sheep_milk", 3650), ("sea_salt", 230)] {
        assert_eq!(
            target_cap(&rules, good(&rules, id), &targets).unwrap(),
            expected,
            "{id}"
        );
    }
    let cheese = cached_plan(&rules, &place, farm, &prices, "test").unwrap();
    let butter = def
        .methods
        .iter()
        .position(|m| m.id == "butter_making")
        .unwrap();
    place.buildings[farm].method_levels[butter] = 1;
    place.buildings[farm]
        .level_records
        .push(crate::fixtures::level(
            1,
            u32::try_from(butter).unwrap(),
            None,
            13,
        ));
    let combined = cached_plan(&rules, &place, farm, &prices, "test").unwrap();
    let cheese_method = def
        .methods
        .iter()
        .position(|m| m.id == "cheese_making")
        .unwrap();
    place.buildings[farm].method_levels[cheese_method] = 0;
    place.buildings[farm]
        .level_records
        .retain(|level| level.method != u32::try_from(cheese_method).unwrap());
    let butter_only = cached_plan(&rules, &place, farm, &prices, "test").unwrap();
    for id in ["cow_milk", "sheep_milk", "sea_salt"] {
        let index = good(&rules, id);
        assert_eq!(
            combined.wants[index],
            cheese.wants[index] + butter_only.wants[index],
            "{id}"
        );
    }
}

#[test]
fn repairs_first_matches_filtered_annual_targets() {
    let (rules, place, farm, prices) = cheese_plan_fixture();
    let building = &place.buildings[farm];
    let definition = rules
        .buildings
        .iter()
        .find(|def| def.id == building.kind)
        .unwrap();
    let fast = repairs_first(&rules, building, building, 768, &prices).unwrap();
    let mut full = annual_targets(&rules, definition, building, 768, &prices).unwrap();
    full.retain(|purpose| matches!(purpose.input, Input::BuildingClass(_)));
    let reference = plan_stock(&rules, building, &prices, &full).unwrap();
    assert_eq!(fast, reference);
}

#[test]
fn repairs_first_preserves_order_purposes_validation_errors() {
    let (rules, place, farm, prices) = cheese_plan_fixture();
    let building = &place.buildings[farm];
    // 1. Malformed price dimensions.
    let short_prices = &prices[..prices.len() - 1];
    assert_eq!(
        repairs_first(&rules, building, building, 768, short_prices).unwrap_err(),
        missing_data("supply.targets".into(), "price dimensions differ")
    );
    // 2. Out-of-range level method index.
    let mut bad_method = building.clone();
    bad_method.level_records[0].method = 999;
    assert_eq!(
        repairs_first(&rules, &bad_method, &bad_method, 768, &prices).unwrap_err(),
        missing_data("supply.targets".into(), "unknown method")
    );
    // 3. Invalid boat vehicle reference when under_way > 0.
    let mut bad_boat = building.clone();
    bad_boat.level_records[0].boat = Some(999);
    bad_boat.level_records[0].boat_wear.way = Some(
        ck_economy::internal::production_tests::state_records::BoatWay {
            under_way: 1,
            cycle: 10,
        },
    );
    assert_eq!(
        repairs_first(&rules, &bad_boat, &bad_boat, 768, &prices).unwrap_err(),
        missing_data("supply.boats".into(), "unknown vehicle")
    );
}

#[test]
fn repairs_first_matches_full_purposes_error_precedence_for_competing_malformed_recipes() {
    let (base_rules, place, farm, base_prices) = cheese_plan_fixture();
    let building = &place.buildings[farm];
    let method_idx = usize::try_from(building.level_records[0].method).unwrap();
    let oats_idx = crate::fixtures::good(&base_rules, "oats");
    let barley_idx = crate::fixtures::good(&base_rules, "barley");
    let template = base_rules
        .buildings
        .iter()
        .find(|def| def.id == building.kind)
        .unwrap()
        .methods[method_idx]
        .recipes[0]
        .clone();

    let run_case = |r0: crate::Recipe, r1: crate::Recipe, prices: &[u64]| {
        let mut rules = base_rules.clone();
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == building.kind)
            .unwrap();
        def.methods[method_idx].recipes = vec![r0, r1];
        let def_ref = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .unwrap();
        let full_err = annual_targets(&rules, def_ref, building, 768, prices).unwrap_err();
        let fast_err = repairs_first(&rules, building, building, 768, prices).unwrap_err();
        assert_eq!(fast_err, full_err);
        fast_err
    };

    let mut bad_season = template.clone();
    bad_season.season = Some("no_such_season".into());
    bad_season.work_milli = 1_000;
    bad_season.outputs_milli = BTreeMap::from([("oats".into(), 1_000)]);

    let mut bad_input = template;
    bad_input.season = None;
    bad_input.input = crate::RecipeInput::Good("no_such_input_good".into());
    bad_input.work_milli = 1_000;
    bad_input.outputs_milli = BTreeMap::from([("oats".into(), 5_000)]);

    // 1. Reversed u128 ranking: recipe 1 has higher value/work than recipe 0, so recipe 1's error wins.
    let mut prices = base_prices.clone();
    prices[oats_idx] = 1_000;
    prices[barley_idx] = 1_000;
    let err_reversed = run_case(bad_season.clone(), bad_input.clone(), &prices);
    assert_ne!(
        err_reversed,
        missing_data("supply.targets".into(), "unknown season")
    );

    // 2. Equal u128 ranking: tie breaks by declaration order, so recipe 0's unknown season wins.
    let mut eq_r1 = bad_input.clone();
    eq_r1.outputs_milli = BTreeMap::from([("oats".into(), 2_000)]);
    eq_r1.work_milli = 2_000;
    let err_equal = run_case(bad_season.clone(), eq_r1, &prices);
    assert_eq!(
        err_equal,
        missing_data("supply.targets".into(), "unknown season")
    );

    // 3. BigInt cross-multiply fallback: each recipe value fits in u128, but value * work_milli overflows u128.
    let mut huge_prices = base_prices;
    huge_prices[oats_idx] = u64::MAX;
    huge_prices[barley_idx] = u64::MAX;
    let mut big_cross_r0 = bad_season.clone();
    big_cross_r0.outputs_milli = BTreeMap::from([("oats".into(), u64::MAX)]);
    big_cross_r0.work_milli = 10;
    let mut big_cross_r1 = bad_input.clone();
    big_cross_r1.outputs_milli = BTreeMap::from([("oats".into(), u64::MAX)]);
    big_cross_r1.work_milli = 5;
    let err_big_cross = run_case(big_cross_r0, big_cross_r1, &huge_prices);
    assert_eq!(err_big_cross, err_reversed);

    // 4. BigInt value-overflow (`any_overflow`) branch: summing two max outputs overflows u128.
    let mut big_val_r0 = bad_season;
    big_val_r0.outputs_milli = BTreeMap::from([("oats".into(), u64::MAX)]);
    big_val_r0.work_milli = 10;
    let mut big_val_r1 = bad_input;
    big_val_r1.outputs_milli =
        BTreeMap::from([("oats".into(), u64::MAX), ("barley".into(), u64::MAX)]);
    big_val_r1.work_milli = 10;
    let err_big_val = run_case(big_val_r0, big_val_r1, &huge_prices);
    assert_eq!(err_big_val, err_reversed);
}
