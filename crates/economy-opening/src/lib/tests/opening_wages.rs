//! Tests for opening wages.

use super::*;

#[test]
fn opening_wage_is_per_weighted_share() {
    let mut rules = tiny_rules();
    rules.goods[0].base_price = 12;
    rules.buildings[0].methods[0].grows = true;
    rules.buildings[0].methods[0]
        .annual_output
        .insert("food".into(), 1200);
    rules.buildings[0].methods[0].jobs = vec![
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "manager".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1500,
            manager: true,
        },
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "worker".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        },
    ];
    let data = tiny_start_data();
    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (state, _) = starting_state(&rules, &data, &[location], 11).unwrap();
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.employment[0].jobs.get("manager"), Some(&1));
    assert_eq!(farm.employment[0].jobs.get("worker"), Some(&1));
    let manager = farm.wage_offers["manager"];
    let worker = farm.wage_offers["worker"];
    assert!(worker > 0);
    assert!((i128::from(manager) * 2 - i128::from(worker) * 3).abs() <= 2);
}

#[test]
fn opening_offers_do_not_depend_on_starting_stock() {
    let mut rules = tiny_rules();
    rules.buildings[0].methods[0].grows = true;
    rules.buildings[0].methods[0]
        .annual_output
        .insert("food".into(), 1200);
    let data = tiny_start_data();
    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (without, _) = starting_state(&rules, &data, std::slice::from_ref(&location), 10).unwrap();
    let mut with = without.clone();
    with.places[0].buildings[0].stock[0] = 11;
    opening_operations::finish_wages(&rules, &mut with.places[0], &location, 1, 10).unwrap();
    assert_eq!(
        without.places[0].buildings[0].wage_offers,
        with.places[0].buildings[0].wage_offers
    );
    assert!(with.places[0].buildings[0].wage_offers["peasant_labour"] > 0);
}
