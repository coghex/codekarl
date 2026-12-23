//! Tests for construction.

use super::*;

#[test]
fn ck499_authored_and_place_override_forms_survive_save() {
    let rules = tiny_rules();
    let mut data = tiny_start_data();
    data.building_forms.insert(
        "farm".into(),
        StartingBuildingForms {
            default: BuildingForm::Timber,
            stone_built: BuildingForm::Masonry,
        },
    );
    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            ..Default::default()
        },
    };
    let (state, _) = starting_state(&rules, &data, std::slice::from_ref(&location), 10).unwrap();
    assert_eq!(
        state.places[0]
            .buildings
            .iter()
            .find(|b| b.kind == "farm")
            .unwrap()
            .form,
        BuildingForm::Timber
    );
    data.places
        .get_mut("fort")
        .unwrap()
        .building_forms
        .insert("farm".into(), BuildingForm::Drystone);
    let (state, _) = starting_state(&rules, &data, &[location], 10).unwrap();
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(
        loaded.places[0]
            .buildings
            .iter()
            .find(|b| b.kind == "farm")
            .unwrap()
            .form,
        BuildingForm::Drystone
    );
}

#[test]
fn ck536_listed_islands_and_crannogs_use_the_table_and_overrides_survive_save() {
    let rules = tiny_rules();
    let mut data = tiny_start_data();
    data.defaults
        .insert("crannog".into(), data.defaults["ringfort"].clone());
    let ordinary = data.places["fort"].clone();
    for id in ["listed_island", "other_island", "listed_crannog"] {
        data.places.insert(id.into(), ordinary.clone());
    }
    data.stone_built = vec!["listed_island".into(), "listed_crannog".into()];
    data.building_forms.insert(
        "farm".into(),
        StartingBuildingForms {
            default: BuildingForm::WattleClay,
            stone_built: BuildingForm::Drystone,
        },
    );
    let location = |id: &str, kind: &str, marine_island| StartLocation {
        id: id.into(),
        kind: kind.into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            marine_island,
            ..Default::default()
        },
    };
    let locations = [
        location("listed_island", "ringfort", true),
        location("other_island", "ringfort", true),
        location("listed_crannog", "crannog", false),
    ];
    let form = |state: &EconomyState, id: &str| {
        state
            .places
            .iter()
            .find(|place| place.id == id)
            .unwrap()
            .buildings
            .iter()
            .find(|building| building.kind == "farm")
            .unwrap()
            .form
    };
    let (state, _) = starting_state(&rules, &data, &locations, 10).unwrap();
    assert_eq!(form(&state, "listed_island"), BuildingForm::Drystone);
    assert_eq!(form(&state, "other_island"), BuildingForm::WattleClay);
    assert_eq!(form(&state, "listed_crannog"), BuildingForm::Drystone);
    data.places
        .get_mut("listed_island")
        .unwrap()
        .building_forms
        .insert("farm".into(), BuildingForm::Masonry);
    let (state, _) = starting_state(&rules, &data, &locations, 10).unwrap();
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(form(&loaded, "listed_island"), BuildingForm::Masonry);
    assert_eq!(form(&loaded, "other_island"), BuildingForm::WattleClay);
    assert_eq!(form(&loaded, "listed_crannog"), BuildingForm::Drystone);
}

#[test]
fn ck499_storage_method_maps_to_saved_form_and_refuses_unknown() {
    for (method, form) in [
        ("timber_wattle", BuildingForm::WattleClay),
        ("wattle_clay", BuildingForm::WattleClay),
        ("raised_timber", BuildingForm::Timber),
        ("drystone", BuildingForm::Drystone),
        ("masonry", BuildingForm::Masonry),
    ] {
        assert_eq!(BuildingForm::from_storage_method(method), Some(form));
        let mut saved = Vec::new();
        form.encode(&mut saved).unwrap();
        assert_eq!(
            BuildingForm::decode(&mut Reader::new(&saved)).unwrap(),
            form
        );
        assert!(!form.key().is_empty());
    }
    assert_eq!(BuildingForm::from_storage_method("sod"), None);
    assert!(BuildingForm::decode(&mut Reader::new(&[4])).is_err());
}

#[test]
fn ck499_missing_construction_cost_is_refused_by_name() {
    let mut rules = shipped_rules();
    assert_eq!(
        rules
            .building_cost("farm", BuildingForm::WattleClay)
            .unwrap()
            .straw,
        284
    );
    rules
        .building_costs
        .get_mut("farm")
        .unwrap()
        .remove("wattle_clay");
    let error = rules
        .building_cost("farm", BuildingForm::WattleClay)
        .unwrap_err();
    assert_eq!(error.entry, "building_costs.farm.wattle_clay");
    assert_eq!(error.problem, "construction cost is missing");
    rules
        .building_costs
        .get_mut("farm")
        .unwrap()
        .get_mut("timber")
        .unwrap()
        .work_days = 0;
    let error = rules
        .building_cost("farm", BuildingForm::Timber)
        .unwrap_err();
    assert_eq!(error.entry, "building_costs.farm.timber");
    assert_eq!(error.problem, "construction work must be positive");
}

#[test]
fn ck536_fallback_forms_depend_only_on_building_kind() {
    use BuildingForm::{Timber, WattleClay};
    for kind in [
        "farm",
        "demesne",
        "monastery",
        "nunnery",
        "storehouse",
        "barn",
    ] {
        assert_eq!(BuildingForm::for_start(kind), Some(WattleClay), "{kind}");
    }
    for kind in [
        "granary",
        "wright",
        "charcoal_pile",
        "lumber_camp",
        "smithy",
        "bloomery",
        "masons_yard",
        "lime_kiln",
    ] {
        assert_eq!(BuildingForm::for_start(kind), Some(Timber), "{kind}");
    }
    assert_eq!(BuildingForm::for_start("unrecognized"), None);
}

#[test]
fn ck499_ruin_salvage_scales_exactly_with_lost_units() {
    let rules = shipped_rules();
    let masonry = rules.building_cost("farm", BuildingForm::Masonry).unwrap();
    let full = masonry.ruin_salvage(BuildingForm::Masonry, 5).unwrap();
    assert_eq!(full["stone"], ck_sim::exact_ratio::ExactRatio::from(1265));
    assert_eq!(full["cut_stone"], ck_sim::exact_ratio::ExactRatio::from(40));
    let partial = masonry.ruin_salvage(BuildingForm::Masonry, 1).unwrap();
    assert_eq!(partial["stone"], ck_sim::exact_ratio::ExactRatio::from(253));
    assert_eq!(
        partial["cut_stone"],
        ck_sim::exact_ratio::ExactRatio::from(8)
    );
    let timber = rules
        .building_cost("granary", BuildingForm::Timber)
        .unwrap();
    assert_eq!(
        timber.ruin_salvage(BuildingForm::Timber, 1).unwrap()["timber"],
        ck_sim::exact_ratio::ExactRatio::from_signed(43, 50)
    );
    assert!(
        timber
            .ruin_salvage(BuildingForm::WattleClay, 5)
            .unwrap()
            .is_empty()
    );
    assert!(timber.ruin_salvage(BuildingForm::Timber, 0).is_err());
    assert!(timber.ruin_salvage(BuildingForm::Timber, 6).is_err());
}

#[test]
fn ck499_structural_upkeep_is_exact_and_scales_by_capacity_units() {
    let rules = shipped_rules();
    let farm = &rules.building_costs["farm"]["wattle_clay"];
    let full = farm.monthly_upkeep("wattle_clay", 5).unwrap();
    assert_eq!(
        full["straw"],
        ck_sim::exact_ratio::ExactRatio::from_signed(142, 75)
    );
    assert_eq!(
        full["tools"],
        ck_sim::exact_ratio::ExactRatio::from_signed(1, 100)
    );
    let one = farm.monthly_upkeep("wattle_clay", 1).unwrap();
    for (class, amount) in &full {
        assert_eq!(
            &one[class] * num_bigint::BigInt::from(5),
            *amount,
            "{class}"
        );
    }
    assert!(farm.monthly_upkeep("wattle_clay", 0).unwrap().is_empty());
    assert!(farm.monthly_upkeep("unknown", 5).is_err());
    let stone = &rules.building_costs["farm"]["drystone"];
    assert_eq!(
        stone.monthly_upkeep("drystone", 5).unwrap()["timber"],
        ck_sim::exact_ratio::ExactRatio::from_signed(13, 60)
    );
}

#[test]
fn ck499_maintenance_cap_includes_upkeep_and_outstanding_repair() {
    let rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, 1);
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    let straw = fixtures::good(&rules, "straw");
    place.buildings[farm].units = 5;
    place.buildings[farm].condition.repair_intent = Some(building_condition::RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::from([(
            "straw".into(),
            building_condition::RepairAmount(ck_sim::exact_ratio::ExactRatio::from(12)),
        )]),
        plan: None,
    });
    assert_eq!(
        building_good_cap(&rules, &place.buildings[farm], straw).unwrap(),
        35
    );
    assert_eq!(
        receive_building(&rules, &mut place.buildings[farm], straw, 36).unwrap(),
        1
    );
    assert_eq!(place.buildings[farm].stock[straw], 35);
}

#[test]
fn ck499_storehouse_maintenance_receipts_use_communal_account_without_group_volume() {
    let rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, 1);
    let house = swap_tests::storehouse(&rules, &mut place);
    swap_tests::own(&mut place, house, 0, 1);
    let iron = fixtures::good(&rules, "iron_tools");
    let straw = fixtures::good(&rules, "straw");
    let oats = fixtures::good(&rules, "oats");
    swap_tests::account(&mut place, house, 0, oats, 4);
    let before = place.buildings[house]
        .storehouse_accounts
        .as_ref()
        .unwrap()
        .pops
        .clone();
    assert_eq!(
        receive_building(&rules, &mut place.buildings[house], iron, 1).unwrap(),
        0
    );
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops, before);
    assert_eq!(accounts.communal[iron], 1);
    assert_eq!(place.buildings[house].stock[iron], 1);
    assert_eq!(
        receive_building(&rules, &mut place.buildings[house], straw, 10).unwrap(),
        0
    );
    let prices = place.prices_milli.clone();
    let upkeep = building_condition::prepare_place_structural_upkeep(
        &rules,
        &mut place,
        &contracts::ContractBook::default(),
        &prices,
    )
    .unwrap();
    assert!(upkeep.opened[iron] > 0);
    assert!(upkeep.opened[straw] > 0);
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops, before);
    let saved = fixtures::world(vec![place]);
    let restored = EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    assert_eq!(
        restored.places[0].buildings[house].storehouse_accounts,
        saved.places[0].buildings[house].storehouse_accounts
    );
}

#[test]
fn ck499_shipped_construction_costs_cover_every_building_and_form() {
    let rules = shipped_rules();
    let forms = ["wattle_clay", "timber", "drystone", "masonry"];
    assert_eq!(rules.building_costs.len(), rules.buildings.len());
    for building in &rules.buildings {
        let costs = &rules.building_costs[&building.id];
        assert_eq!(costs.len(), forms.len(), "{}", building.id);
        for form in forms {
            assert!(costs[form].work_days > 0, "{}: {form}", building.id);
        }
    }
    let farm = &rules.building_costs["farm"]["wattle_clay"];
    assert_eq!(
        (
            farm.timber,
            farm.wood,
            farm.clay,
            farm.straw,
            farm.work_days
        ),
        (170, 60, 180, 284, 460)
    );
    let stone = &rules.building_costs["farm"]["masonry"];
    assert_eq!(
        (
            stone.timber,
            stone.straw,
            stone.stone,
            stone.cut_stone,
            stone.lime,
            stone.work_days
        ),
        (83, 224, 2530, 200, 220, 800)
    );
    assert_eq!(
        rules.building_costs["nunnery"],
        rules.building_costs["monastery"]
    );
    for kind in [
        "charcoal_pile",
        "lumber_camp",
        "smithy",
        "bloomery",
        "masons_yard",
        "lime_kiln",
    ] {
        assert_eq!(
            rules.building_costs[kind], rules.building_costs["wright"],
            "{kind}"
        );
    }
}
