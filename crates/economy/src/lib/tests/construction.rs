//! Tests for construction.

use super::*;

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
