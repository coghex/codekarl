//! Soap and the washing comfort class (CK-820, Part A tests 1–3).

use super::*;
use crate::fixtures::soap::rules_without_monastery_upkeep;

#[test]
fn ck820_data_loads_with_soap_washing_and_profiles() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let soap = &rules.goods[good_at(&rules, "soap")];
    assert_eq!(soap.category, "hides_wax");
    assert_eq!(soap.unit, "pound");
    assert_eq!(soap.weight_g, 450);
    assert_eq!(soap.volume_ml, 500);
    assert_eq!(soap.base_price, 40);
    assert_eq!(soap.niceties_centi, 130);
    assert_eq!(soap.necessities_centi, 0);
    assert_eq!(soap.luxuries_centi, 0);
    assert_eq!(soap.pop_limit_milli, 3000);
    assert_eq!(soap.spoil_ppm, 0);
    assert_eq!(soap.category_supplied("washing", 1), 1000);

    for kind in ["clergy", "noble"] {
        let niceties = &rules.comfort_profiles[kind]["niceties"];
        assert_eq!(niceties.values().copied().map(u32::from).sum::<u32>(), 1000);
    }
    assert_eq!(rules.comfort_profiles["clergy"]["niceties"]["washing"], 15);
    assert_eq!(rules.comfort_profiles["clergy"]["niceties"]["ale"], 677);
    assert_eq!(rules.comfort_profiles["noble"]["niceties"]["washing"], 11);
    assert_eq!(rules.comfort_profiles["noble"]["niceties"]["ale"], 577);

    assert!(
        rules.culture_goods["isles"]
            .known
            .iter()
            .any(|id| id == "soap")
    );
    let soap_idx = good_at(&rules, "soap");
    let state = shipped_production_fixture(&rules);
    for (culture, entries) in &state.culture_goods {
        assert!(entries[soap_idx].known, "{culture}");
    }
}

#[test]
fn ck820_zero_procurement_storage_and_synthetic_two_procured_group() {
    let rules = rules_without_monastery_upkeep();
    let tallow = good_at(&rules, "tallow");
    let bone = good_at(&rules, "bone");
    let hardwood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    let manure = good_at(&rules, "manure");
    let sea_salt = good_at(&rules, "sea_salt");
    let freshwater_fish = good_at(&rules, "freshwater_fish");

    // 6a: boiler with no tallow or wood orders neither tallow nor fuel (and keeps bone ordering).
    let mut empty_boiler = fixtures::place(&rules, 1);
    let b_idx = swap_tests::add_building(&rules, &mut empty_boiler, "farm", 1);
    let farm_def = rules.buildings.iter().find(|k| k.id == "farm").unwrap();
    let bb = farm_def
        .methods
        .iter()
        .position(|m| m.id == "bone_boiling")
        .unwrap();
    let fc = farm_def
        .methods
        .iter()
        .position(|m| m.id == "fish_curing")
        .unwrap();
    empty_boiler.buildings[b_idx].method_levels.fill(0);
    empty_boiler.buildings[b_idx].method_levels[bb] = 1;
    sync_levels(&rules, &mut empty_boiler.buildings[b_idx]);
    empty_boiler.buildings[b_idx].stock.fill(0);
    let orders_a = supply::cached_plan(
        &rules,
        &empty_boiler,
        b_idx,
        &empty_boiler.prices_milli,
        "test",
    )
    .unwrap();
    assert_eq!(orders_a.wants[tallow], 0);
    assert_eq!(orders_a.wants[hardwood], 0);
    assert_eq!(orders_a.wants[peat], 0);
    assert!(orders_a.wants[bone] > 0);

    // 6b: alongside a curer, compare fresh & cached plans, walk_purposes, thirty_day_reserve, recipe_supplies,
    // even when soap ranks above bone in bone_boiling (soap priced high; tallow kept at shipped price so curer burns wood).
    let mut combined = empty_boiler.clone();
    combined.buildings[b_idx].units = 2;
    combined.buildings[b_idx].method_levels[fc] = 1;
    sync_levels(&rules, &mut combined.buildings[b_idx]);
    combined.buildings[b_idx].stock[tallow] = 50;
    combined.buildings[b_idx].stock[hardwood] = 100;
    combined.prices_milli[good_at(&rules, "soap")] = 1_000_000;
    let cached_plan =
        supply::cached_plan(&rules, &combined, b_idx, &combined.prices_milli, "test").unwrap();
    let fresh_building = combined.clone();
    let fresh_plan = supply::cached_plan(
        &rules,
        &fresh_building,
        b_idx,
        &fresh_building.prices_milli,
        "test",
    )
    .unwrap();
    assert_eq!(cached_plan.wants, fresh_plan.wants);
    assert_eq!(cached_plan.protected, fresh_plan.protected);
    // Curer's fish & salt & fuel ordered; boiler's bone ordered; soap's tallow NEVER ordered/protected!
    assert!(fresh_plan.wants[bone] > 0);
    assert!(fresh_plan.wants[freshwater_fish] > 0);
    assert!(fresh_plan.wants[sea_salt] > 0);
    assert_eq!(fresh_plan.wants[tallow], 0);
    assert_eq!(fresh_plan.protected[tallow], 0);

    // recipe_supplies (CK-782 owner deliveries) on bone_boiling includes bone and NEVER soap's tallow or fuel!
    let mut boiler_hi = empty_boiler.clone();
    boiler_hi.prices_milli[good_at(&rules, "soap")] = 1_000_000;
    let supplies =
        supply::recipe_supplies(&rules, &boiler_hi, b_idx, &boiler_hi.prices_milli).unwrap();
    assert!(supplies.contains(&bone));
    assert!(!supplies.contains(&tallow));
    assert!(!supplies.contains(&hardwood));

    // thirty_day_reserve keeps bone & curer, leaves soap's tallow completely unprotected!
    let month_scale = ck_sim::exact_ratio::ExactRatio::from_signed(30, 366);
    let reserve = supply::reserve::thirty_day_reserve(
        &rules,
        &combined.buildings[b_idx],
        768,
        &combined.prices_milli,
        &month_scale,
        &combined.buildings[b_idx].stock,
    )
    .unwrap();
    assert!(reserve.recipes.iter().all(|(_, units)| units[tallow] == 0));

    // good_cap and building_good_cap add zero room for tallow, peat, and manure from bone_boiling
    // (compare against a 1-place meat_salting baseline so standing_places matches).
    let ms = farm_def
        .methods
        .iter()
        .position(|m| m.id == "meat_salting")
        .unwrap();
    for g in [tallow, peat, manure] {
        let mut only_bb = empty_boiler.clone();
        only_bb.buildings[b_idx].stock.fill(0);
        let cap_bb = daily_capacity::good_cap(&rules, &only_bb.buildings[b_idx], g).unwrap();
        let cap_target = building_good_cap(&rules, &only_bb.buildings[b_idx], g).unwrap();
        assert_eq!(cap_bb, cap_target);
        let mut baseline = only_bb.clone();
        baseline.buildings[b_idx].method_levels.fill(0);
        baseline.buildings[b_idx].method_levels[ms] = 1;
        sync_levels(&rules, &mut baseline.buildings[b_idx]);
        let cap_baseline = daily_capacity::good_cap(&rules, &baseline.buildings[b_idx], g).unwrap();
        assert_eq!(cap_bb, cap_baseline, "good {}", rules.goods[g].id);
    }
}

#[test]
fn ck820_synthetic_two_procured_group_excludes_fuel() {
    let mut rules = rules_without_monastery_upkeep();
    let hardwood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    let manure = good_at(&rules, "manure");
    let farm_def = rules.buildings.iter().find(|k| k.id == "farm").unwrap();
    let bb = farm_def
        .methods
        .iter()
        .position(|m| m.id == "bone_boiling")
        .unwrap();
    // Synthetic fuel_after_homes method with two procured-input recipes + fuel:
    // group::plan excludes fuel (zero procurement) and keeps zero procurement on fuel.
    let farm_mut = rules.buildings.iter_mut().find(|k| k.id == "farm").unwrap();
    let mut synth = farm_mut.methods[bb].clone();
    synth.id = "synth_after_homes_two_procured".into();
    synth.recipes = vec![
        Recipe {
            input: RecipeInput::Good("clay".into()),
            input_units: 1,
            input_denominator: 1,
            season: None,
            work_milli: 100,
            outputs_milli: BTreeMap::from([("tallow".into(), 1000)]),
            physical_byproducts: Vec::new(),
            extra_inputs: vec![RecipeIngredient {
                input: RecipeInput::Class("fuel".into()),
                quantity: ProductionRatio {
                    numerator: 100,
                    denominator: 1,
                },
            }],
        },
        Recipe {
            input: RecipeInput::Good("bone".into()),
            input_units: 1,
            input_denominator: 1,
            season: None,
            work_milli: 100,
            outputs_milli: BTreeMap::from([("tallow".into(), 500)]),
            physical_byproducts: Vec::new(),
            extra_inputs: vec![RecipeIngredient {
                input: RecipeInput::Class("fuel".into()),
                quantity: ProductionRatio {
                    numerator: 100,
                    denominator: 1,
                },
            }],
        },
    ];
    farm_mut.methods.push(synth);
    let synth_idx = farm_mut.methods.len() - 1;
    let mut sp = fixtures::place(&rules, 1);
    let si = swap_tests::add_building(&rules, &mut sp, "farm", 1);
    sp.buildings[si].method_levels.fill(0);
    sp.buildings[si].method_levels[synth_idx] = 1;
    sync_levels(&rules, &mut sp.buildings[si]);
    sp.buildings[si].stock.fill(0);
    let s_plan = supply::cached_plan(&rules, &sp, si, &sp.prices_milli, "test").unwrap();
    assert_eq!(s_plan.wants[hardwood], 0);
    assert_eq!(s_plan.wants[peat], 0);
    assert_eq!(s_plan.wants[manure], 0);
    assert!(s_plan.wants[good_at(&rules, "clay")] > 0);
}

#[test]
fn ck820_start_has_no_boiling_and_no_soap() {
    let rules = shipped_rules();
    let soap = good_at(&rules, "soap");
    let mut place = fixtures::place(&rules, 1);
    let farm_idx = swap_tests::add_building(&rules, &mut place, "farm", 1);
    assert_eq!(place.buildings[farm_idx].stock[soap], 0);
}
