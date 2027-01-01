//! CK-497: authored stone and iron crafts and their work risks.

use super::*;
use std::path::Path;

#[test]
fn opening_reads_edited_craft_workshops_without_reapplying_placement_rules() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    let mut data =
        ScenarioEconomy::load(assets.join("scenarios/ireland-768/economy.toml")).unwrap();
    data.horses_always.clear();
    data.stone_built.clear(); // This fixture supplies Armagh alone.
    data.opening_contracts.clear();
    let authored = &mut data.places.get_mut("armagh").unwrap().craft_workshops;
    *authored = BTreeMap::from([("masons_yard".to_owned(), 1), ("smithy".to_owned(), 1)]);
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 100), ("forest".to_owned(), 100)]),
        fertility_pm: BTreeMap::from([
            ("pasture".to_owned(), 100_000),
            ("forest".to_owned(), 100_000),
        ]),
        fertile_cells: 200,
        fertile_cells_by_terrain: BTreeMap::from([
            ("pasture".to_owned(), 100),
            ("forest".to_owned(), 100),
        ]),
        ..LandCounts::default()
    };
    let locations = [StartLocation {
        id: "armagh".to_owned(),
        kind: "monastery".to_owned(),
        size: 4,
        latitude_e4: 530_000,
        land,
    }];
    let (state, _) = build_structural_state(
        &rules,
        &data,
        &locations,
        Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 0,
        },
        0,
        &BTreeMap::new(),
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(
        place
            .buildings
            .iter()
            .filter(|b| b.kind == "masons_yard")
            .count(),
        1
    );
    assert!(place.buildings.iter().all(|b| b.kind != "bloomery"));
    assert!(
        place
            .buildings
            .iter()
            .any(|building| building.kind == "smithy")
    );
    data.places
        .get_mut("armagh")
        .unwrap()
        .craft_workshops
        .clear();
    let (edited, _) = build_structural_state(
        &rules,
        &data,
        &locations,
        Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 0,
        },
        0,
        &BTreeMap::new(),
    )
    .unwrap();
    assert!(
        edited.places[0]
            .buildings
            .iter()
            .all(|b| b.kind != "masons_yard")
    );
}
