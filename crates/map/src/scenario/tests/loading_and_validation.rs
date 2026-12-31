//! Scenario layout, date/map-name validation, location placement, and kind-table tests.

use super::*;

#[test]
fn offshore_access_does_not_permit_a_location_on_a_lake() {
    let fixture = Fixture::new();
    let root = fixture.root().join("network-case");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/network");
    for relative in ["map/fixture", "scenarios/fixture"] {
        let destination = root.join(relative);
        fs::create_dir_all(&destination).unwrap();
        for entry in fs::read_dir(source.join(relative)).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_file() {
                fs::copy(entry.path(), destination.join(entry.file_name())).unwrap();
            }
        }
    }
    let scenario = root.join("scenarios/fixture");
    assert!(load_scenario(&scenario).unwrap().network.is_some());
    let path = scenario.join("locations.toml");
    let source = fs::read_to_string(&path).unwrap();
    let (lat, lon) = lat_lon_for_cell(22436 + 3, 14979 + 5);
    let changed = source.replace(
        "lat = 55.521963845582405\nlon = -10.85390199127871",
        &format!("lat = {lat}\nlon = {lon}"),
    );
    assert_ne!(source, changed);
    fs::write(path, changed).unwrap();
    let message = load_scenario(&scenario).unwrap_err().to_string();
    assert!(
        message.contains("locations.toml") && message.contains("isle") && message.contains("lake"),
        "{message}"
    );
}

#[test]
fn scenario_loads_map_locations_styles_and_catchment_owners() {
    let fixture = Fixture::new();
    let scenario = load_scenario(fixture.path()).expect("scenario loads");
    assert_eq!(scenario.id, "test_768");
    assert_eq!(
        scenario.start,
        ScenarioStart {
            year: 768,
            month: 10,
            day: 9,
            hour: 0
        }
    );
    assert_eq!(scenario.locations.len(), 2);
    assert_eq!(scenario.location_kinds.kinds[0].id, "town");
    assert_eq!(scenario.locations[0].confidence, Confidence::High);
    assert_eq!(scenario.locations[0].building_indices, [0]);
    assert_eq!(scenario.catchment_owners.len(), 16);
    assert_eq!(scenario.catchment_owners[2], Some(0));
    assert_eq!(scenario.catchment_owners[3], Some(1));
}

#[test]
fn unknown_fields_and_invalid_scenario_dates_are_source_qualified() {
    let fixture = Fixture::new();
    let mut scenario = fixture.text("scenario.toml");
    scenario.push_str("\nunknown = 1\n");
    fixture.write("scenario.toml", &scenario);
    assert!(
        load_scenario(fixture.path())
            .expect_err("unknown scenario key refused")
            .to_string()
            .contains("scenario.toml")
    );

    let fixture = Fixture::new();
    let scenario = fixture
        .text("scenario.toml")
        .replace("month = 10", "month = 13");
    fixture.write("scenario.toml", &scenario);
    let error = load_scenario(fixture.path())
        .expect_err("bad month refused")
        .to_string();
    assert!(error.contains("scenario.toml start.month"), "{error}");

    for (field, value) in [("year", "10000"), ("day", "0"), ("hour", "24")] {
        let fixture = Fixture::new();
        let scenario = fixture.text("scenario.toml").replace(
            &format!(
                "{field} = {}",
                match field {
                    "year" => "768",
                    "day" => "9",
                    _ => "0",
                }
            ),
            &format!("{field} = {value}"),
        );
        fixture.write("scenario.toml", &scenario);
        let error = load_scenario(fixture.path())
            .expect_err("out-of-range start field refused")
            .to_string();
        assert!(
            error.contains(&format!("scenario.toml start.{field}")),
            "{error}"
        );
    }
}

#[test]
fn scenario_map_name_rule_rejects_invalid_names_and_accepts_48_characters() {
    for name in ["../map", "map/fixture", ".", "", "Fixture"] {
        let fixture = Fixture::new();
        fixture.write(
            "scenario.toml",
            &fixture
                .text("scenario.toml")
                .replace("map = \"fixture\"", &format!("map = {name:?}")),
        );
        let error = load_scenario(fixture.path())
            .expect_err("invalid map name refused")
            .to_string();
        assert_eq!(
            error,
            "scenario.toml scenario.map: must be a map name ([a-z0-9_]{1,48})"
        );
    }

    let fixture = Fixture::new();
    let too_long = "a".repeat(49);
    fixture.write(
        "scenario.toml",
        &fixture
            .text("scenario.toml")
            .replace("map = \"fixture\"", &format!("map = {too_long:?}")),
    );
    assert_eq!(
        load_scenario(fixture.path())
            .expect_err("49-character map name refused")
            .to_string(),
        "scenario.toml scenario.map: must be a map name ([a-z0-9_]{1,48})"
    );

    let fixture = Fixture::new();
    let maximum = "a".repeat(48);
    fixture.copy_map_as(&maximum);
    fixture.write(
        "scenario.toml",
        &fixture
            .text("scenario.toml")
            .replace("map = \"fixture\"", &format!("map = {maximum:?}")),
    );
    load_scenario(fixture.path()).expect("48-character map name is accepted");
}

#[test]
fn scenario_layout_and_missing_map_are_refused_before_loading() {
    let fixture = Fixture::new();
    let misplaced = fixture.root().join("not-scenarios/test_768");
    fs::create_dir_all(&misplaced).expect("create misplaced scenario directory");
    fs::copy(
        fixture.path().join("scenario.toml"),
        misplaced.join("scenario.toml"),
    )
    .expect("copy scenario file");
    fs::copy(
        fixture.path().join("locations.toml"),
        misplaced.join("locations.toml"),
    )
    .expect("copy locations file");
    let error = load_scenario(&misplaced)
        .expect_err("scenario outside the scenarios directory refused")
        .to_string();
    assert!(error.contains("scenario.toml scenario.map"), "{error}");
    assert!(error.contains("<root>/scenarios/<directory>"), "{error}");

    let fixture = Fixture::new();
    let missing = fixture.map_path("missing");
    fixture.write(
        "scenario.toml",
        &fixture
            .text("scenario.toml")
            .replace("map = \"fixture\"", "map = \"missing\""),
    );
    let error = load_scenario(fixture.path())
        .expect_err("missing map refused")
        .to_string();
    assert!(error.contains("scenario.toml scenario.map"), "{error}");
    assert!(error.contains("missing"), "{error}");
    assert!(error.contains(&missing.display().to_string()), "{error}");
    assert!(
        !error.contains("map.toml"),
        "load_map must not run: {error}"
    );
}

#[test]
fn scenarios_can_share_one_named_map() {
    let fixture = Fixture::new();
    let second = fixture.root().join("scenarios/another");
    fs::create_dir_all(&second).expect("create second scenario");
    fs::write(
        second.join("scenario.toml"),
        fixture
            .text("scenario.toml")
            .replace("test_768", "another_768"),
    )
    .expect("write second scenario");
    fs::copy(
        fixture.path().join("locations.toml"),
        second.join("locations.toml"),
    )
    .expect("copy second locations");

    let first_loaded = load_scenario(fixture.path()).expect("first scenario loads");
    let second_loaded = load_scenario(second).expect("second scenario loads");
    assert_eq!(first_loaded.id, "test_768");
    assert_eq!(second_loaded.id, "another_768");
    assert_eq!(first_loaded.map.data.crop, second_loaded.map.data.crop);
    assert_eq!(first_loaded.location_kinds, second_loaded.location_kinds);
}

#[cfg(unix)]
#[test]
fn scenario_symlinks_keep_the_lexical_assets_root() {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new();
    let target = fixture.root().join("external/scenario");
    fs::create_dir_all(&target).expect("create external scenario target");
    fs::copy(
        fixture.path().join("scenario.toml"),
        target.join("scenario.toml"),
    )
    .expect("copy scenario file");
    fs::copy(
        fixture.path().join("locations.toml"),
        target.join("locations.toml"),
    )
    .expect("copy locations file");
    let link = fixture.root().join("scenarios/linked");
    symlink(&target, &link).expect("link scenario under lexical scenarios directory");

    let scenario = load_scenario(link).expect("the lexical root supplies the shared map");
    assert_eq!(scenario.id, "test_768");
    assert_eq!(scenario.location_kinds.kinds[0].id, "town");
}

#[test]
fn location_refusals_name_the_file_and_entry() {
    let cases = [
        ("id = \"town_a\"", "id = \"Bad-ID\"", "id must match"),
        ("name = \"Test Place\"", "name = \" \"", "name"),
        (
            "name = \"Test Place\"",
            "name = \"Test Place\"\nname_en = \"\"",
            "name_en",
        ),
        (
            "name = \"Test Place\"",
            "name = \"Test Place\"\nname_en = \" Test Place\"",
            "name_en",
        ),
        (
            "name = \"Test Place\"",
            "name = \"Test Place\"\nname_en = \"Test Place \"",
            "name_en",
        ),
        ("kind = \"town\"", "kind = \"unknown\"", "unknown kind"),
        (
            "buildings = [\"church\"]",
            "buildings = [\"missing\"]",
            "unknown building",
        ),
        (
            "buildings = [\"church\"]",
            "buildings = [\"church\", \"church\"]",
            "repeated building",
        ),
        (
            "confidence = \"high\"",
            "confidence = \"certain\"",
            "confidence",
        ),
        ("size = 1", "size = 9", "size"),
        ("source = \"fixture\"", "source = \" \"", "source"),
    ];
    for (old, new, message) in cases {
        let fixture = Fixture::new();
        fixture.write(
            "locations.toml",
            &fixture.text("locations.toml").replacen(old, new, 1),
        );
        let error = load_scenario(fixture.path())
            .expect_err("invalid location refused")
            .to_string();
        assert!(error.contains("locations.toml location["), "{error}");
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn an_empty_or_untrimmed_english_name_is_refused_naming_its_location() {
    for bad in ["", "   ", " Test Place", "Test Place "] {
        let fixture = Fixture::new();
        fixture.write(
            "locations.toml",
            &fixture.text("locations.toml").replacen(
                "name = \"Test Place\"",
                &format!("name = \"Test Place\"\nname_en = {bad:?}"),
                1,
            ),
        );
        let error = load_scenario(fixture.path())
            .expect_err("bad english name refused")
            .to_string();
        assert!(
            error.contains("locations.toml location[town_a].name_en"),
            "{error}"
        );
    }
}

#[test]
fn the_english_name_is_optional_and_loaded_beside_the_local_name() {
    let fixture = Fixture::new();
    let plain = load_scenario(fixture.path()).expect("a scenario with no english name loads");
    assert!(
        plain
            .locations
            .iter()
            .all(|location| location.name_en.is_none())
    );
    fixture.write(
        "locations.toml",
        &fixture.text("locations.toml").replacen(
            "name = \"Test Place\"",
            "name = \"Test Place\"\nname_en = \"English Place\"",
            1,
        ),
    );
    let loaded = load_scenario(fixture.path()).expect("an english name loads");
    let first = &loaded.locations[0];
    assert_eq!(first.name, "Test Place");
    assert_eq!(first.name_en.as_deref(), Some("English Place"));
    assert!(
        loaded.locations[1..]
            .iter()
            .all(|location| location.name_en.is_none())
    );
}

#[test]
fn duplicate_unknown_key_and_bad_radius_locations_are_refused() {
    let fixture = Fixture::new();
    fixture.write(
        "locations.toml",
        &fixture
            .text("locations.toml")
            .replace("id = \"town_b\"", "id = \"town_a\""),
    );
    assert!(
        load_scenario(fixture.path())
            .expect_err("duplicate id refused")
            .to_string()
            .contains("duplicate location id")
    );
    let fixture = Fixture::new();
    fixture.write(
        "locations.toml",
        &fixture.text("locations.toml").replace(
            "confidence = \"high\"",
            "confidence = \"high\"\nunknown = 1",
        ),
    );
    assert!(
        load_scenario(fixture.path())
            .expect_err("unknown location field refused")
            .to_string()
            .contains("locations.toml")
    );
    let fixture = Fixture::new();
    fixture.write(
        "locations.toml",
        &fixture.text("locations.toml").replace(
            "source = \"fixture\"",
            "source = \"fixture\"\ncatchment_m = 50001",
        ),
    );
    assert!(
        load_scenario(fixture.path())
            .expect_err("large override refused")
            .to_string()
            .contains("catchment_m")
    );
}

#[test]
fn location_placement_refuses_crop_sea_lake_and_duplicate_cells() {
    let land = lat_lon_for_cell(23_884, 23_883);
    let sea = lat_lon_for_cell(23_882, 23_882);
    let fixture = Fixture::new();
    let mut locations = fixture.text("locations.toml");
    locations = locations.replace(
        &format!("lat = {}\nlon = {}", land.0, land.1),
        &format!("lat = {}\nlon = {}", sea.0, sea.1),
    );
    fixture.write("locations.toml", &locations);
    assert!(
        load_scenario(fixture.path())
            .expect_err("sea centre refused")
            .to_string()
            .contains("sea")
    );

    let fixture = Fixture::new();
    let lake = lat_lon_for_cell(23_883, 23_883);
    let mut locations = fixture.text("locations.toml");
    locations = locations.replace(
        &format!("lat = {}\nlon = {}", land.0, land.1),
        &format!("lat = {}\nlon = {}", lake.0, lake.1),
    );
    fixture.write("locations.toml", &locations);
    assert!(
        load_scenario(fixture.path())
            .expect_err("lake centre refused")
            .to_string()
            .contains("lake")
    );

    let fixture = Fixture::new();
    let second = lat_lon_for_cell(23_884, 23_883);
    let mut locations = fixture.text("locations.toml");
    let target = lat_lon_for_cell(23_884, 23_884);
    locations = locations.replace(
        &format!("lat = {}\nlon = {}", target.0, target.1),
        &format!("lat = {}\nlon = {}", second.0, second.1),
    );
    fixture.write("locations.toml", &locations);
    assert!(
        load_scenario(fixture.path())
            .expect_err("duplicate cell refused")
            .to_string()
            .contains("shares cell")
    );

    let fixture = Fixture::new();
    let outside = lat_lon_for_cell(23_881, 23_883);
    fixture.write(
        "locations.toml",
        &fixture.text("locations.toml").replace(
            &format!("lat = {}\nlon = {}", land.0, land.1),
            &format!("lat = {}\nlon = {}", outside.0, outside.1),
        ),
    );
    let error = load_scenario(fixture.path())
        .expect_err("a point one cell beyond the crop is refused")
        .to_string();
    assert!(error.contains("locations.toml location[town_a]"), "{error}");
    assert!(error.contains("outside crop"), "{error}");
}

#[test]
fn kind_table_validates_ids_sizes_radii_glyphs_colours_and_unknown_keys() {
    let cases = [
        ("sizes = [1, 2]", "sizes = [2, 1]", "sizes"),
        (
            "catchment_m = [839, 2000]",
            "catchment_m = [839]",
            "exactly 2",
        ),
        (
            "catchment_m = [839, 2000]",
            "catchment_m = [0, 2000]",
            "1..=50000",
        ),
        (
            "glyph = [\".#.\", \"#d#\", \".#.\"]",
            "glyph = [\".#.\", \"##\"]",
            "rectangular",
        ),
        (
            "glyph = [\".#.\", \"#d#\", \".#.\"]",
            "glyph = [\".d.\"]",
            "at least one #",
        ),
        ("light = \"#d7c89b\"", "light = \"d7c89b\"", "#rrggbb"),
        ("id = \"town\"", "id = \"bad-id\"", "id must match"),
    ];
    for (old, new, message) in cases {
        let fixture = Fixture::new();
        fixture.write_map(
            "location_kinds.toml",
            &fixture
                .map_text("location_kinds.toml")
                .replacen(old, new, 1),
        );
        let error = load_scenario(fixture.path())
            .expect_err("invalid kind table refused")
            .to_string();
        assert!(error.contains("location_kinds.toml"), "{error}");
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn kind_table_refuses_duplicate_ids_and_all_size_radius_and_glyph_limits() {
    let cases = [
        ("sizes = [1, 2]", "sizes = [-1, 2]", "sizes"),
        ("sizes = [1, 2]", "sizes = [0, 2]", "sizes"),
        ("sizes = [1, 2]", "sizes = [1, 17]", "sizes"),
        (
            "catchment_m = [839, 2000]",
            "catchment_m = [839, 2000, 3000]",
            "exactly 2",
        ),
        (
            "catchment_m = [839, 2000]",
            "catchment_m = [839, 50001]",
            "1..=50000",
        ),
        (
            "glyph = [\".#.\", \"#d#\", \".#.\"]",
            "glyph = []",
            "1..=9 rows",
        ),
        (
            "glyph = [\".#.\", \"#d#\", \".#.\"]",
            "glyph = [\"##########\"]",
            "1..=9 characters",
        ),
        (
            "glyph = [\".#.\", \"#d#\", \".#.\"]",
            "glyph = [\"xxx\"]",
            "characters must be #, d or .",
        ),
        ("dark = \"#66583c\"", "dark = \"#GG583c\"", "#rrggbb"),
    ];
    for (old, new, message) in cases {
        let fixture = Fixture::new();
        fixture.write_map(
            "location_kinds.toml",
            &fixture
                .map_text("location_kinds.toml")
                .replacen(old, new, 1),
        );
        let error = load_scenario(fixture.path())
            .expect_err("invalid table entry refused")
            .to_string();
        assert!(error.contains("location_kinds.toml"), "{error}");
        assert!(error.contains(message), "{error}");
    }

    let fixture = Fixture::new();
    fixture.write_map(
        "location_kinds.toml",
        &fixture.map_text("location_kinds.toml").replace(
            "[[building]]",
            "[[kind]]\nid = \"town\"\nsizes = [1, 1]\ncatchment_m = [839]\nhouses = { count = [0], radius_cells_x256 = [0] }\nglyph = [\"#\"]\nlight = \"#ffffff\"\ndark = \"#000000\"\n\n[[building]]",
        ),
    );
    assert!(
        load_scenario(fixture.path())
            .expect_err("duplicate kind id refused")
            .to_string()
            .contains("duplicate kind id")
    );

    let fixture = Fixture::new();
    fixture.write_map(
        "location_kinds.toml",
        &fixture.map_text("location_kinds.toml").replace(
            "light = \"#ffffff\"\ndark = \"#000000\"",
            "light = \"#ffffff\"\ndark = \"#000000\"\n\n[[building]]\nid = \"church\"\nglyph = [\"#\"]\nlight = \"#ffffff\"\ndark = \"#000000\"",
        ),
    );
    assert!(
        load_scenario(fixture.path())
            .expect_err("duplicate building id refused")
            .to_string()
            .contains("duplicate building id")
    );
}

#[test]
fn house_rules_validate_lengths_and_inclusive_limits() {
    for (old, new, message) in [
        ("count = [2, 3]", "count = [2]", "houses.count"),
        ("count = [2, 3]", "count = [-1, 3]", "houses.count[0]"),
        ("count = [2, 3]", "count = [2, 201]", "houses.count[1]"),
        (
            "radius_cells_x256 = [256, 512]",
            "radius_cells_x256 = [256]",
            "houses.radius_cells_x256",
        ),
        (
            "radius_cells_x256 = [256, 512]",
            "radius_cells_x256 = [-1, 512]",
            "houses.radius_cells_x256[0]",
        ),
        (
            "radius_cells_x256 = [256, 512]",
            "radius_cells_x256 = [256, 2561]",
            "houses.radius_cells_x256[1]",
        ),
    ] {
        let fixture = Fixture::new();
        fixture.write_map(
            "location_kinds.toml",
            &fixture.map_text("location_kinds.toml").replace(old, new),
        );
        let error = load_scenario(fixture.path())
            .expect_err("invalid house rule refused")
            .to_string();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn ten_row_glyph_refusal_names_its_table_entry() {
    let fixture = Fixture::new();
    let ten_rows = "glyph = [\"#\", \"#\", \"#\", \"#\", \"#\", \"#\", \"#\", \"#\", \"#\", \"#\"]";
    fixture.write_map(
        "location_kinds.toml",
        &fixture.map_text("location_kinds.toml").replacen(
            "glyph = [\".#.\", \"#d#\", \".#.\"]",
            ten_rows,
            1,
        ),
    );
    let error = load_scenario(fixture.path())
        .expect_err("ten glyph rows are refused")
        .to_string();
    assert!(
        error.contains("location_kinds.toml kind[town].glyph"),
        "{error}"
    );
    assert!(error.contains("1..=9 rows"), "{error}");
}

#[test]
fn locations_require_a_kinds_table() {
    let fixture = Fixture::new();
    fs::remove_file(fixture.map_path("fixture").join("location_kinds.toml")).expect("remove kinds");
    let error = load_scenario(fixture.path())
        .expect_err("locations without a kinds table refused")
        .to_string();
    assert!(error.contains("location_kinds.toml kind"), "{error}");
}
