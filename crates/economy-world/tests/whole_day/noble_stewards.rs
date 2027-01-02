//! Demesne management, output and storehouse behaviour.

use crate::noble_daily::start;
use ck_economy::fixtures::nobles::{
    building_index, house, kind_index, ordinary_positions, pasture, rules, start_data,
};
use ck_economy_consumption::internal::testing::fill_local_hiring;

// ---------------------------------------------------------------- jobs, management and a monthly pass

#[test]
fn monthly_hiring_prefers_available_nobles_for_steward_places() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 80, 4)), 0, 0, 0);
    let (mut state, _) = start(&rules, &data, pasture(60, 600)).unwrap();
    let place = &mut state.places[0];
    let demesne_index = building_index(place, "demesne");
    let nobles = kind_index(place, "noble");
    let labourers = kind_index(place, "labourer");
    let steward_places = u64::from(place.buildings[demesne_index].method_levels[0]);
    let worker_places = ordinary_positions(&rules, &place.buildings[demesne_index]);
    assert_eq!(
        place.buildings[demesne_index].employment[nobles]
            .jobs
            .get("steward")
            .copied()
            .unwrap_or(0),
        steward_places
    );

    // Release the stewards; the monthly hiring cap fills from available nobles first.
    place.buildings[demesne_index].employment[nobles]
        .jobs
        .remove("steward");
    place.buildings[demesne_index].employment[nobles].workers = 0;
    place.pops[nobles].employment[demesne_index] =
        place.buildings[demesne_index].employment[nobles].clone();
    place.buildings[demesne_index]
        .wage_offers
        .insert("steward".into(), u64::MAX);
    fill_local_hiring(&rules, place).unwrap();
    assert_eq!(
        place.buildings[demesne_index].employment[nobles]
            .jobs
            .get("steward")
            .copied()
            .unwrap_or(0),
        1
    );
    assert_eq!(
        place.buildings[demesne_index].employment[labourers]
            .jobs
            .get("steward")
            .copied()
            .unwrap_or(0),
        0
    );
    assert_eq!(
        place.pops[labourers].employment[demesne_index]
            .jobs
            .get("steward")
            .copied()
            .unwrap_or(0),
        0
    );
    for _ in 0..40 {
        fill_local_hiring(&rules, place).unwrap();
    }
    assert_eq!(
        place.buildings[demesne_index].employment[nobles]
            .jobs
            .get("steward")
            .copied()
            .unwrap_or(0),
        steward_places,
        "one per managed farming level"
    );
    assert_eq!(
        place.buildings[demesne_index].employment[labourers].workers,
        worker_places
    );
}
