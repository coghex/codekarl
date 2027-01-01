//! Tests for construction.

use super::*;
use ck_sim::Canonical;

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
