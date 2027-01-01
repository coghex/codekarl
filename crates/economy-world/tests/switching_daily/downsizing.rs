//! Downsize decisions, saved orders and invalidated plans.

use super::*;

#[test]
fn a_building_that_loses_and_could_not_do_better_plans_a_downsize() {
    let (rules, mut state, land) = winter_march(|rules| {
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        for method in &mut def.methods {
            for output in method.annual_output.values_mut() {
                *output = 0;
            }
        }
    });
    let place = &mut state.places[0];
    assert!(look_on_day(LookCadence::Winter, "place19", 0, decision_day()).unwrap());
    plan_place_switches(
        &rules,
        place,
        &land,
        decision_day(),
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let plan = place.buildings[0].planned_move.clone().expect("a plan");
    assert_eq!(plan.downsize, Some(vec![0]));
    assert!(plan.sources.is_empty() && plan.grounds.is_empty());
    // The 1st applies it: the only level and all five units go, and the farm is a ruin.
    apply_plans(&rules, &mut state, &land, on(12, YEAR), 1);
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.units, 0);
    assert!(farm.level_records.is_empty());
    assert!(farm.condition.ruins_only);
    assert!(farm.planned_move.is_none());
}

#[test]
fn the_saved_order_survives_a_reload_and_a_pause_to_the_first() {
    let (mut rules, mut state, land) = winter_march(|rules| {
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        for method in &mut def.methods {
            for output in method.annual_output.values_mut() {
                *output = 0;
            }
        }
        def.methods[3].size_units = 1;
    });
    // Six one-unit levels of one method, tagged by their last switch, and three unused units.
    let records = (0..6)
        .map(|number| level(number, 3, Some("pasture"), 13))
        .collect::<Vec<_>>();
    farm_with(&rules, &mut state, records);
    let farm = &mut state.places[0].buildings[0];
    farm.units = 9;
    for (index, record) in farm.level_records.iter_mut().enumerate() {
        record.last_switch = Some((700 + u16::try_from(index).unwrap(), 1));
    }
    let _ = &mut rules;
    let place = &mut state.places[0];
    plan_place_switches(
        &rules,
        place,
        &land,
        decision_day(),
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let plan = place.buildings[0].planned_move.clone().expect("a plan");
    // Equal earners go highest-numbered first: the 3 unused units, then records 5 and 4.
    assert_eq!(plan.downsize, Some(vec![5, 4]));
    // Save the whole economy state that owns the plan and load it back, then pause record 0 before the 1st (the version is
    // unchanged). The 1st is then applied to the decoded state.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = ck_sim::Reader::new(&bytes);
    let mut loaded = EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(
        loaded.places[0].buildings[0].planned_move.as_ref(),
        Some(&plan)
    );
    loaded.places[0].buildings[0].level_records[0].paused = true;
    apply_plans(&rules, &mut loaded, &land, on(12, YEAR), 1);
    let farm = &loaded.places[0].buildings[0];
    let tags = farm
        .level_records
        .iter()
        .map(|record| record.last_switch.unwrap().0)
        .collect::<Vec<_>>();
    // A fresh ranking would take the paused record first; the saved order removes 5 and 4 and keeps record 0.
    assert_eq!(tags, [700, 701, 702, 703]);
    assert_eq!(farm.units, 4);
    assert!(farm.planned_move.is_none());
}

#[test]
fn a_planned_downsize_is_dropped_when_the_building_is_abandoned() {
    let (rules, mut state, land) = winter_march(|rules| {
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        for method in &mut def.methods {
            for output in method.annual_output.values_mut() {
                *output = 0;
            }
        }
    });
    let place = &mut state.places[0];
    plan_place_switches(
        &rules,
        place,
        &land,
        decision_day(),
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    assert!(place.buildings[0].planned_move.is_some());
    place.buildings[0].abandoned = true;
    apply_plans(&rules, &mut state, &land, on(12, YEAR), 1);
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.units, 5);
    assert_eq!(farm.level_records.len(), 1);
    assert!(farm.planned_move.is_none());
}

#[test]
fn a_planned_downsize_is_dropped_when_the_records_changed() {
    let (rules, mut state, land) = winter_march(|rules| {
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        for method in &mut def.methods {
            for output in method.annual_output.values_mut() {
                *output = 0;
            }
        }
    });
    let place = &mut state.places[0];
    plan_place_switches(
        &rules,
        place,
        &land,
        decision_day(),
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    assert!(place.buildings[0].planned_move.is_some());
    place.buildings[0].records_version += 1;
    apply_plans(&rules, &mut state, &land, on(12, YEAR), 1);
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.units, 5);
    assert_eq!(farm.level_records.len(), 1);
    assert!(farm.planned_move.is_none());
}
