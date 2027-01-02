//! The food history of an estate beside the forecast of its records.

use ck_economy::internal::market::owner_shares_readonly;
use ck_economy::{FarmlandQuality, mean_fertility};
use ck_economy_consumption::food_energy::FoodHistory;
use ck_economy_consumption::internal::opening::opening_output_for_records;
use ck_economy_opening::{StartLocation, build_structural_state};
use ck_economy_world::fixtures::nobles::{
    building, building_index, good, house, kind_index, pasture, rules, start_data,
};
use ck_sim::Date;
use std::collections::BTreeMap;

#[test]
fn each_estate_forecast_seeds_the_food_history_of_its_own_buildings_owner() {
    let rules = rules();
    let land = pasture(80, 600);
    let mut data = start_data(Some(house("ulaid", 40, 3)), 0, 1, 4);
    data.places.get_mut("fort").unwrap().clergy = Some(20);
    let start = Date {
        year: 1,
        month: 9,
        day: 1,
        hour: 0,
    };
    let locations = [StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: land.clone(),
    }];
    let (state, _) =
        build_structural_state(&rules, &data, &locations, start, 0, &BTreeMap::new()).unwrap();
    let place = &state.places[0];

    // The records a building keeps give its forecast again, whatever its position in any list.
    let forecast = |kind: &str| {
        let state = &place.buildings[building_index(place, kind)];
        opening_output_for_records(
            &rules,
            building(&rules, kind),
            &state.level_records,
            Some("ulaid"),
            // The payday of 1 September settles August.
            (1, 8),
            &FarmlandQuality::uniform(mean_fertility(&land).unwrap()),
        )
        .unwrap()
        .iter()
        .map(|(id, units)| units * rules.goods[good(&rules, id)].kcal)
        .sum::<u64>()
    };
    let owners = [
        ("demesne", "noble"),
        ("monastery", "clergy"),
        ("farm", "peasant"),
    ];
    // One pop owns each building whole, so its history is its building's forecast undivided.
    for (kind, owner) in owners {
        let (shares, _) = owner_shares_readonly(place, building_index(place, kind)).unwrap();
        assert_eq!(
            shares[kind_index(place, owner)],
            1000,
            "{owner} owns {kind}"
        );
    }
    assert_ne!(forecast("demesne"), forecast("monastery"));
    assert_eq!(
        owners.map(|(_, owner)| {
            let pop = &place.pops[kind_index(place, owner)];
            (owner, pop.consumption.food_history.clone())
        }),
        owners.map(|(kind, owner)| (owner, FoodHistory::seeded(forecast(kind)))),
    );
}
