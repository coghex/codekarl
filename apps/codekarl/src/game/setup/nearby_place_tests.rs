//! Tests for place names, recruit/marriage reach and nearby-place lookups.

use super::{
    ground_distance_m, marriage_reach, max_recruit_range_m, nearby_places,
    nearby_places_for_locations, sea_neighbours_for_positions,
};
use ck_map::Cell;
use std::{collections::BTreeMap, path::Path};

#[test]
fn named_place_index_matches_first_linear_match() {
    let rules = ck_economy::fixtures::shipped();
    let mut first = ck_economy::fixtures::place(&rules, 0);
    first.id = "duplicate".into();
    let mut second = ck_economy::fixtures::place(&rules, 1);
    second.id = "duplicate".into();
    let mut third = ck_economy::fixtures::place(&rules, 0);
    third.id = "other".into();
    let places = [first, second, third];
    let index = super::first_places_by_id(&places);
    for key in ["duplicate", "other", "missing"] {
        let expected = places.iter().find(|place| place.id == key);
        let actual = index.get(key).copied();
        assert_eq!(actual, expected);
        if let (Some(actual), Some(expected)) = (actual, expected) {
            assert!(std::ptr::eq(actual, expected));
        }
    }
}

#[test]
fn sea_neighbours_use_exact_authored_positions_and_an_inclusive_limit() {
    // At 53.4 degrees north 100 cells (83,900 m on the projected map) are 50,023 m on the ground and 60 cells are 30,014 m.
    let source = ck_map::project(53.4, -6.0).expect("a real position");
    let east = |fixed: i32| ck_map::FixedPoint {
        x: source.x + fixed,
        y: source.y,
    };
    let positions = vec![
        ("source".to_owned(), source),
        // A metre past "east", in the same cell.
        ("beyond".to_owned(), east(100 * 32_768 + 66)),
        ("east".to_owned(), east(100 * 32_768)),
        ("west".to_owned(), east(-100 * 32_768)),
        ("near".to_owned(), east(60 * 32_768)),
    ];
    assert_eq!(
        ck_map::cell_of(positions[1].1),
        ck_map::cell_of(positions[2].1)
    );
    let sea = sea_neighbours_for_positions(&positions, 50_023);
    assert_eq!(
        sea["source"]
            .iter()
            .map(|p| (p.id.as_str(), p.distance_m))
            .collect::<Vec<_>>(),
        [("near", 30_014), ("east", 50_023), ("west", 50_023)],
        "nearest first, a tie in scenario order"
    );
}

#[test]
fn the_scenarios_place_names_reach_the_character_passes_by_id() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
    let names = super::place_names(&scenario);
    assert_eq!(names["armagh"], "Ard Mhacha");
    assert_eq!(names.len(), scenario.locations.len());
}

/// The shipped Ireland scenario's English names (CK-423): the four places the hand check could not find, the fallback for a place with
/// none, and the local names the character log prose is written with.
#[test]
fn ireland_has_english_names_where_one_is_established_and_the_log_names_stay_local() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
    let english = |id: &str| {
        scenario
            .locations
            .iter()
            .find(|location| location.id == id)
            .unwrap_or_else(|| panic!("{id} is shipped"))
            .name_en
            .as_deref()
    };
    for (id, name) in [
        ("armagh", "Armagh"),
        ("bangor", "Bangor"),
        ("birr", "Birr"),
        ("cork", "Cork"),
        ("skellig_michael", "Skellig Michael"),
        // From the CK-423 review: sites a first pass missed or named for another monument.
        ("rathmore", "Rathmore"),
        ("aidne_seat", "Rath Durlais"),
        ("dun_ailinne", "Dun Aillinne"),
        ("ui_maine_seat", "Dunamon"),
    ] {
        assert_eq!(english(id), Some(name), "{id}");
    }
    // A people's seat has no established English place name, and gets none: nothing is invented.
    assert_eq!(english("cairpre_seat"), None);
    let without: Vec<&str> = scenario
        .locations
        .iter()
        .filter(|location| location.name_en.is_none())
        .map(|location| location.id.as_str())
        .collect();
    assert_eq!(
        without,
        [
            "carraig_aille",
            "tir_amalgaid",
            "corco_modruad",
            "tethbae_seat",
            "cairpre_seat",
            "loegaire_seat",
            "uliathain_seat",
            "ciarraige_seat",
        ]
    );
    // Both maps are by id over every place: the English-first one falls back to the local name, and the one the log prose uses
    // is the local name whatever the English name is.
    let local = super::place_names(&scenario);
    let first = super::english_place_names(&scenario);
    assert_eq!(local["birr"], "Biorra");
    assert_eq!(first["birr"], "Birr");
    assert_eq!(local["cairpre_seat"], first["cairpre_seat"]);
    assert_eq!(first.len(), scenario.locations.len());
    for location in &scenario.locations {
        assert_eq!(local[&location.id], location.name);
        assert_eq!(
            first[&location.id],
            location.name_en.as_ref().unwrap_or(&location.name).as_str()
        );
    }
}

#[test]
fn trade_neighbours_are_symmetric_pairs_strictly_inside_four_kilometres() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
    let neighbours = super::trade_neighbours(&scenario, 2_000);
    let count: usize = neighbours.values().map(Vec::len).sum();
    assert_eq!(count, 20, "ten pairs");
    for (id, adjacent) in &neighbours {
        for other in adjacent {
            assert!(other.distance_m < 4_000);
            assert!(
                neighbours[&other.id]
                    .iter()
                    .any(|back| back.id == *id && back.distance_m == other.distance_m)
            );
        }
    }
}

/// CK-492: of the eleven shipped pairs under 4 km apart, the ten joined by land stay neighbours; Inisfallen, an island place across
/// water from the Loch Léin seat, is a neighbour of no place.
#[test]
fn of_the_eleven_shipped_pairs_only_inisfallen_and_the_loch_lein_seat_are_no_longer_neighbours() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
    let straight = marriage_reach(&scenario, 3_999);
    let joined = super::trade_neighbours(&scenario, 2_000);
    let pairs = |table: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>| {
        table
            .iter()
            .flat_map(|(id, near)| near.iter().map(move |other| (id.clone(), other.id.clone())))
            .collect::<std::collections::BTreeSet<_>>()
    };
    let (before, after) = (pairs(&straight), pairs(&joined));
    assert_eq!(before.len(), 22, "eleven pairs under 4 km");
    let lost: Vec<_> = before.difference(&after).cloned().collect();
    assert_eq!(
        lost,
        [
            ("inisfallen".to_owned(), "locha_lein".to_owned()),
            ("locha_lein".to_owned(), "inisfallen".to_owned()),
        ]
    );
    assert!(after.is_subset(&before));
    for place in ["inisfallen", "locha_lein"] {
        let distances = |table: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>| {
            table[place]
                .iter()
                .filter(|other| !matches!(other.id.as_str(), "inisfallen" | "locha_lein"))
                .map(|other| (other.id.clone(), other.distance_m))
                .collect::<Vec<_>>()
        };
        assert_eq!(distances(&joined), distances(&straight), "{place}");
    }
}
#[test]
fn ireland_island_monasteries_reach_their_ground_distance_neighbours() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
    let nearby = nearby_places(&scenario, 100_000);

    let skellig = &nearby["skellig_michael"];
    assert_eq!(
        skellig
            .iter()
            .take(2)
            .map(|place| place.id.as_str())
            .collect::<Vec<_>>(),
        ["illaunloughan", "church_island_valentia"]
    );
    for id in ["inisfallen", "ardfert"] {
        let place = skellig.iter().find(|place| place.id == id).unwrap();
        assert!(place.distance_m <= 100_000);
        assert!(place.distance_m > 30_000);
    }

    let inishmurray = &nearby["inishmurray"];
    let drumcliff = inishmurray
        .iter()
        .find(|place| place.id == "drumcliff")
        .expect("Drumcliff is inside the 100 km list");
    assert!(drumcliff.distance_m <= 30_000);

    // The sea links the disease pass reads, measured on the ground too.
    let seas = super::JointMaps::new(&scenario).seas;
    for (from, to) in [("bangor", "lusk"), ("lusk", "bangor")] {
        let link = seas[from].iter().find(|place| place.id == to);
        let metres = link.expect("within 200 km on the ground").distance_m;
        assert!((129_900..=129_950).contains(&metres), "{metres}");
    }
    assert!(seas.values().flatten().all(|p| p.distance_m <= 200_000));
}

#[test]
fn ground_neighbour_table_covers_contract_range_beyond_hiring() {
    let mut rules = ck_economy::fixtures::shipped();
    let hiring = max_recruit_range_m(&rules);
    let contract_range = hiring.checked_add(10_000).unwrap();
    rules.contract_kinds[0].range_m = Some(u64::from(contract_range));
    assert_eq!(max_recruit_range_m(&rules), contract_range);
}

#[test]
fn nearby_distances_use_ground_scale_and_inclusive_range() {
    let source = Cell { x: 0, y: 15_777 };
    let locations = vec![
        ("source".to_owned(), source),
        ("farm-in".to_owned(), Cell { x: 58, y: 15_777 }),
        ("farm-out".to_owned(), Cell { x: 59, y: 15_777 }),
        ("house-in".to_owned(), Cell { x: 193, y: 15_777 }),
        ("house-out".to_owned(), Cell { x: 194, y: 15_777 }),
        ("middle".to_owned(), Cell { x: 145, y: 15_777 }),
    ];
    assert_eq!(ground_distance_m(source, locations[1].1), Some(29_959));
    assert_eq!(ground_distance_m(source, locations[2].1), Some(30_475));
    assert_eq!(ground_distance_m(source, locations[3].1), Some(99_692));
    assert_eq!(ground_distance_m(source, locations[4].1), Some(100_208));
    assert_eq!(ground_distance_m(source, locations[5].1), Some(74_898));

    let farm_range = nearby_places_for_locations(&locations, 30_000);
    let farm_ids = farm_range["source"]
        .iter()
        .map(|place| place.id.as_str())
        .collect::<Vec<_>>();
    assert!(farm_ids.contains(&"farm-in"));
    assert!(!farm_ids.contains(&"farm-out"));
    assert!(!farm_ids.contains(&"house-in"));

    let monastery_range = nearby_places_for_locations(&locations, 100_000);
    let monastery_ids = monastery_range["source"]
        .iter()
        .map(|place| place.id.as_str())
        .collect::<Vec<_>>();
    assert!(monastery_ids.contains(&"house-in"));
    assert!(!monastery_ids.contains(&"house-out"));
    assert_eq!(monastery_ids.first(), Some(&"farm-in"));
}

#[test]
fn ground_nearest_order_wins_over_cell_distance_and_ties_use_file_order() {
    let source = Cell { x: 0, y: 15_777 };
    let south = Cell { x: 0, y: 15_875 };
    let north = Cell { x: 0, y: 15_678 };
    assert_eq!(ground_distance_m(source, north), Some(50_872));
    assert_eq!(ground_distance_m(source, south), Some(50_878));
    let locations = vec![
        ("source".to_owned(), source),
        ("south-first".to_owned(), south),
        ("north-second".to_owned(), north),
        ("tie-first".to_owned(), Cell { x: 2, y: 15_777 }),
        ("tie-second".to_owned(), Cell { x: -2, y: 15_777 }),
    ];
    let nearby = nearby_places_for_locations(&locations, 100_000);
    let ids = nearby["source"]
        .iter()
        .map(|place| place.id.as_str())
        .collect::<Vec<_>>();
    let north_index = ids.iter().position(|id| *id == "north-second").unwrap();
    let south_index = ids.iter().position(|id| *id == "south-first").unwrap();
    assert!(
        north_index < south_index,
        "ground distance sorts before file order"
    );
    let tie_first_index = ids.iter().position(|id| *id == "tie-first").unwrap();
    let tie_second_index = ids.iter().position(|id| *id == "tie-second").unwrap();
    assert!(
        tie_first_index < tie_second_index,
        "equal distances keep file order"
    );
}

#[test]
fn the_marriage_reach_is_the_great_circle_distance_between_the_authored_anchors() {
    let scenario = ck_map::load_scenario(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
    )
    .expect("shipped scenario");
    let between = |reach: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>, a: &str, b: &str| {
        reach[a]
            .iter()
            .find(|place| place.id == b)
            .map(|place| place.distance_m)
    };
    // Lorrha and Inisfallen are 150,704 m apart on the sphere between their authored points: out of a 150 km reach, though the
    // economy's approximate ground distance (a separate contract) puts them inside it.
    let near = marriage_reach(&scenario, 150_000);
    assert_eq!(between(&near, "lorrha", "inisfallen"), None);
    assert_eq!(between(&near, "inisfallen", "lorrha"), None);
    let wide = marriage_reach(&scenario, 200_000);
    let metres = between(&wide, "lorrha", "inisfallen").expect("within 200 km");
    assert!((150_600..=150_800).contains(&metres), "{metres}");
    assert_eq!(between(&wide, "inisfallen", "lorrha"), Some(metres));
    // Nearest first, every distance within the reach, and no place is near itself.
    for (place, others) in &wide {
        assert!(
            others
                .windows(2)
                .all(|pair| pair[0].distance_m <= pair[1].distance_m)
        );
        assert!(
            others
                .iter()
                .all(|other| other.distance_m <= 200_000 && other.id != *place)
        );
    }
}
