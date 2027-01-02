//! Tallow boiled out of old bones, on fuel the homes can spare (CK-809).

use super::*;
use crate::fixtures::bone_boiling::method;
use std::collections::BTreeMap;

#[test]
fn ck809_a_claim_is_used_before_the_spare_fuel() {
    let mut spare = BTreeMap::from([(
        3,
        state_records::fuel::Spare {
            claimed: 700,
            left: 500,
            ..state_records::fuel::Spare::default()
        },
    )]);
    ledger_ops::spend(&mut spare, 3, 600, false);
    assert_eq!(
        spare[&3],
        state_records::fuel::Spare {
            claimed: 100,
            left: 500,
            ..state_records::fuel::Spare::default()
        }
    );
    ledger_ops::spend(&mut spare, 3, 200, false);
    assert_eq!(
        spare[&3],
        state_records::fuel::Spare {
            claimed: 0,
            left: 400,
            ..state_records::fuel::Spare::default()
        }
    );
    ledger_ops::spend(&mut spare, 3, 150, true);
    assert_eq!(
        spare[&3],
        state_records::fuel::Spare {
            claimed: 0,
            left: 250,
            ..state_records::fuel::Spare::default()
        }
    );
}

#[test]
fn ck809_the_rules_take_the_mark_only_beside_a_fuel() {
    let shipped = shipped_rules();
    let marked = shipped.buildings.iter().flat_map(|kind| {
        let methods = kind.methods.iter().filter(|method| method.fuel_after_homes);
        methods.map(|method| (kind.id.as_str(), method.id.as_str()))
    });
    let four = ["farm", "monastery", "nunnery", "demesne"].map(|kind| (kind, "bone_boiling"));
    assert_eq!(marked.collect::<Vec<_>>(), four);

    let refused = |change: &dyn Fn(&mut Method)| {
        let mut rules = shipped_rules();
        let boiler = method(&rules, "bone_boiling");
        let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
        change(&mut farm.unwrap().methods[boiler]);
        let error = rules.validate("economy rules").unwrap_err();
        assert!(
            error.problem.contains("fuel_after_homes"),
            "{}",
            error.problem
        );
    };
    refused(&|method| method.recipes[0].extra_inputs.clear());
    refused(&|method| method.recipes[0].input = RecipeInput::Good("hardwood".into()));
    refused(&|method| {
        let twice = method.recipes[0].extra_inputs[0].clone();
        method.recipes[0].extra_inputs.push(twice);
    });
}

#[test]
fn ck820_fuel_after_homes_allows_non_home_fuel_good_and_refuses_home_fuel() {
    let mut rules = shipped_rules();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let boiler = farm
        .methods
        .iter()
        .find(|method| method.id == "bone_boiling")
        .unwrap();
    assert!(boiler.fuel_after_homes);
    assert_eq!(boiler.recipes.len(), 2);

    // Non-home-fuel good (tallow) as primary input passes validation.
    rules.validate("economy rules").unwrap();

    // Home-fuel good (peat) as primary input is refused.
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let boiler = farm
        .methods
        .iter_mut()
        .find(|method| method.id == "bone_boiling")
        .unwrap();
    boiler.recipes[1].input = RecipeInput::Good("peat".into());
    let error = rules.validate("economy rules").unwrap_err();
    assert!(
        error.problem.contains("fuel_after_homes"),
        "{}",
        error.problem
    );
}
