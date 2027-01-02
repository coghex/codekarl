//! Soap and the washing comfort class (CK-820, Part A tests 1–3).

use super::*;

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
fn ck820_start_has_no_boiling_and_no_soap() {
    let rules = shipped_rules();
    let soap = good_at(&rules, "soap");
    let mut place = fixtures::place(&rules, 1);
    let farm_idx = swap_tests::add_building(&rules, &mut place, "farm", 1);
    assert_eq!(place.buildings[farm_idx].stock[soap], 0);
}
