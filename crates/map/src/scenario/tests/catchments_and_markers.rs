//! Catchment ownership, ground scale, marker hit bounds, and zoom placement tests.

use super::*;

fn map_data(origin: Cell, width: u32, height: u32) -> MapData {
    let count = usize::try_from(width * height).expect("small test crop");
    MapData {
        crop: Crop {
            origin,
            width,
            height,
        },
        cells: vec![
            Surface::Land {
                terrain: 0,
                usable: true
            };
            count
        ],
        elevations: vec![11_000; count],
        fertility: vec![500; count],
        materials: std::collections::BTreeMap::new(),
        climate_temperature_tenths: vec![100; count],
        climate_half_range: vec![40; count],
        climate_sea_nearness: vec![500; count],
        climate_phase: 650,
        climate_gdd: vec![1000; count],
        climate_rainfall_mm: vec![1000; count],
        glacier: vec![false; count],
        hillside: vec![0; count],
        ice: Rgba8::opaque(200, 200, 200),
        ice_second: Rgba8::opaque(150, 150, 150),
        terrains: vec![TerrainStyle {
            solid: Rgba8::opaque(1, 2, 3),
            second: Rgba8::opaque(1, 2, 3),
            dark: Rgba8::opaque(1, 2, 3),
            dark_lit: Rgba8::opaque(1, 2, 3),
        }],
        sea: Rgba8::opaque(0, 0, 0),
        shallow_sea: Rgba8::opaque(0, 0, 0),
        lake: Rgba8::opaque(0, 0, 0),
        river: Rgba8::opaque(0, 0, 0),
        shallow_threshold: 1,
    }
}

pub(super) fn location(id: &str, cell: Cell, radius: Option<u32>) -> Location {
    Location {
        id: id.to_owned(),
        name: id.to_owned(),
        name_en: None,
        cell,
        latitude_e4: 530_000,
        longitude_e4: -80_000,
        position: crate::FixedPoint {
            x: cell.x * 32_768,
            y: cell.y * 32_768,
        },
        kind_index: 0,
        size: 1,
        building_indices: vec![],
        abandoned: false,
        catchment_m: radius,
        source: "test".to_owned(),
        confidence: Confidence::High,
    }
}

pub(super) fn kind(radius: u32) -> LocationKinds {
    LocationKinds {
        kinds: vec![LocationKind {
            id: "town".into(),
            min_size: 1,
            max_size: 1,
            catchment_m: vec![radius],
            house_count: vec![2],
            house_radius_cells_x256: vec![256],
            glyph: vec![vec!['#']],
            light: Rgba8::opaque(255, 0, 0),
            dark: Rgba8::opaque(0, 0, 255),
        }],
        buildings: vec![BuildingKind {
            id: "church".into(),
            glyph: vec![vec!['#']],
            light: Rgba8::opaque(255, 255, 255),
            dark: Rgba8::opaque(0, 0, 0),
        }],
        house: HouseStyle::default(),
    }
}

#[test]
fn catchments_match_independent_brute_force_and_include_exact_radius_boundary() {
    let mut data = map_data(
        Cell {
            x: 23_881,
            y: 23_881,
        },
        5,
        5,
    );
    data.cells[11] = Surface::Sea { depth: 1 };
    data.cells[13] = Surface::Lake;
    let place = location(
        "center",
        Cell {
            x: 23_883,
            y: 23_883,
        },
        Some(839),
    );
    let kinds = kind(1);
    let actual = compute_catchments(&data, std::slice::from_ref(&place), &kinds)
        .expect("catchment computes");
    let s = i128::from(ground_scales(data.crop)[2]);
    assert_eq!(s, 65_536);
    let mut expected = vec![None; 25];
    for y in 0..5_i64 {
        for x in 0..5_i64 {
            let di = i128::from(x - 2);
            let dj = i128::from(y - 2);
            let dx = 839_i128 * di;
            let dy = 839_i128 * dj;
            let q = (dx * dx + dy * dy) * s * s;
            if q <= 839_i128 * 839 * (1_i128 << 32) {
                expected[usize::try_from(y * 5 + x).unwrap()] = Some(0);
            }
        }
    }
    assert_eq!(actual, expected);
    assert_eq!(
        actual[2 * 5 + 3],
        Some(0),
        "east cell is exactly on the inclusive radius"
    );
    assert_eq!(actual[3 * 5 + 3], None, "diagonal is beyond the radius");
    assert_eq!(actual[2 * 5 + 1], Some(0), "sea is included in catchments");
    assert_eq!(
        actual[2 * 5 + 3],
        Some(0),
        "lakes are included in catchments"
    );
}

#[test]
fn unequal_row_overlap_uses_each_locations_scale_and_file_order_breaks_exact_ties() {
    let crop = Crop {
        origin: Cell { x: 100, y: 14_979 },
        width: 3,
        height: 3,
    };
    let data = map_data(crop.origin, crop.width, crop.height);
    let scales = ground_scales(crop);
    assert_eq!(scales, [37_071, 37_075, 37_079]);
    let north = location("north", Cell { x: 100, y: 14_979 }, Some(50_000));
    let south = location("south", Cell { x: 102, y: 14_981 }, Some(50_000));
    let north_q = (839_i128 * 839 + 839_i128 * 839) * 37_071_i128 * 37_071;
    let south_q = (839_i128 * 839 + 839_i128 * 839) * 37_079_i128 * 37_079;
    assert_eq!(north_q, 1_934_739_596_799_522_i128);
    assert_eq!(south_q, 1_935_574_728_673_922_i128);
    assert!(
        north_q < south_q,
        "each location's row scale changes the winner"
    );
    let owners = compute_catchments(&data, &[south, north], &kind(50_000))
        .expect("overlap computes with south first in file order");
    assert_eq!(
        owners[4],
        Some(1),
        "north has lower q at its own row scale, despite being later in file order"
    );

    let tie_crop = Crop {
        origin: Cell { x: 100, y: 14_980 },
        width: 3,
        height: 1,
    };
    let tie_data = map_data(tie_crop.origin, tie_crop.width, tie_crop.height);
    let first = location("first", Cell { x: 100, y: 14_980 }, Some(50_000));
    let second = location("second", Cell { x: 102, y: 14_980 }, Some(50_000));
    let tied =
        compute_catchments(&tie_data, &[first, second], &kind(50_000)).expect("tie computes");
    assert_eq!(tied[1], Some(0), "equal q stays with the first file entry");
}

#[test]
fn largest_radius_is_bounded_without_overflow() {
    let data = map_data(Cell { x: 0, y: 14_979 }, 4, 4);
    assert_eq!(ground_scales(data.crop)[0], 37_071);
    let location = location("polar", Cell { x: 1, y: 14_980 }, Some(50_000));
    let owners =
        compute_catchments(&data, &[location], &kind(50_000)).expect("maximum radius fits i128");
    assert!(owners.iter().any(Option::is_some));
}

#[test]
fn public_single_row_ground_scale_matches_every_crop_row() {
    let crop = Crop {
        origin: Cell { x: 12, y: 15_775 },
        width: 4,
        height: 5,
    };
    for (offset, scale) in ground_scales(crop).into_iter().enumerate() {
        let row = i64::from(crop.origin.y) + i64::try_from(offset).unwrap();
        assert_eq!(crate::ground_scale_for_row(row), scale);
    }
    assert_eq!(crate::ground_scale_for_row(15_777), 40_348);
}

#[test]
fn markers_obey_zoom_center_outline_overlap_and_view_selection() {
    let glyph = |rows: &[&str]| rows.iter().map(|row| row.chars().collect()).collect();
    let kinds = LocationKinds {
        kinds: vec![
            LocationKind {
                id: "town".into(),
                min_size: 1,
                max_size: 1,
                catchment_m: vec![1],
                house_count: vec![0],
                house_radius_cells_x256: vec![0],
                glyph: glyph(&[".#.", "#d#", ".#."]),
                light: Rgba8::opaque(255, 0, 0),
                dark: Rgba8::opaque(0, 0, 255),
            },
            LocationKind {
                id: "later_town".into(),
                min_size: 1,
                max_size: 1,
                catchment_m: vec![1],
                house_count: vec![0],
                house_radius_cells_x256: vec![0],
                glyph: glyph(&[".#.", "#d#", ".#."]),
                light: Rgba8::opaque(0, 255, 0),
                dark: Rgba8::opaque(255, 255, 0),
            },
        ],
        buildings: vec![],
        house: HouseStyle::default(),
    };
    let place = location("town", Cell { x: 10, y: 10 }, None);
    assert!(prepare_markers(std::slice::from_ref(&place), &kinds, 14).is_empty());
    let step = prepare_markers(std::slice::from_ref(&place), &kinds, 15);
    let size = i64::from(STEP_SIZE[15]);
    let center = WorldPixel {
        x: i32::try_from(
            (10_i64 * crate::FIXED_PER_CELL + crate::FIXED_PER_CELL / 2).div_euclid(size),
        )
        .unwrap(),
        y: i32::try_from(
            (10_i64 * crate::FIXED_PER_CELL + crate::FIXED_PER_CELL / 2).div_euclid(size),
        )
        .unwrap(),
    };
    let at = |x, y| {
        step.iter()
            .find(|pixel| pixel.pixel == WorldPixel { x, y })
            .map(|pixel| pixel.colour)
    };
    assert_eq!(at(center.x, center.y), Some(Rgba8::opaque(0, 0, 255)));
    assert_eq!(
        at(center.x - 1, center.y - 1),
        Some(Rgba8::opaque(0, 0, 255)),
        "outline sits on four-neighbours of # pixels"
    );
    assert!(at(center.x - 1, center.y).is_some());
    let overlapping = Location {
        id: "later".into(),
        kind_index: 1,
        ..place.clone()
    };
    let overlap = prepare_markers(&[place.clone(), overlapping.clone()], &kinds, 15);
    assert_eq!(
        overlap
            .iter()
            .find(|pixel| pixel.pixel == center)
            .map(|pixel| pixel.colour),
        Some(Rgba8::opaque(255, 255, 0)),
        "the overlapping center uses the later marker's distinct dark colour"
    );
    let selected = super::super::PreparedMarkers::new(
        vec![location("town", Cell { x: 10, y: 10 }, None)],
        kinds,
    )
    .select_view(
        15,
        WorldPixel {
            x: center.x - 2,
            y: center.y - 2,
        },
        crate::ViewSize {
            width: 5,
            height: 5,
        },
    )
    .expect("valid step");
    assert_eq!(selected.len(), step.len());
    assert!(
        super::super::PreparedMarkers::default()
            .select_view(76, WorldPixel::default(), crate::ViewSize::default())
            .is_none()
    );
}

#[test]
fn prepared_marker_hit_uses_outline_bounds_and_later_overlap_once_per_call() {
    let glyph = |rows: &[&str]| rows.iter().map(|row| row.chars().collect()).collect();
    let mut kinds = kind(1);
    kinds.kinds[0].glyph = glyph(&[".#.", "#d#", ".#."]);
    let mut later_kind = kinds.kinds[0].clone();
    later_kind.id = "later".into();
    kinds.kinds.push(later_kind);
    let cell = Cell { x: 10, y: 10 };
    let first = location("first", cell, None);
    let later = Location {
        kind_index: 1,
        ..location("later", cell, None)
    };
    let center_at = |step: usize| {
        let size = i64::from(STEP_SIZE[step]);
        let coordinate =
            (10_i64 * crate::FIXED_PER_CELL + crate::FIXED_PER_CELL / 2).div_euclid(size);
        WorldPixel {
            x: i32::try_from(coordinate).unwrap(),
            y: i32::try_from(coordinate).unwrap(),
        }
    };
    let center = center_at(15);
    let mut prepared = super::super::PreparedMarkers::new(vec![first, later], kinds);
    assert_eq!(prepared.hit(14, center), None);
    assert_eq!(prepared.hit(15, center), Some(1));
    assert_eq!(
        prepared.hit(
            15,
            WorldPixel {
                x: center.x - 2,
                y: center.y - 2,
            }
        ),
        Some(1),
        "the glyph's one-pixel outline margin includes the outer corner"
    );
    assert_eq!(
        prepared.hit(
            15,
            WorldPixel {
                x: center.x - 3,
                y: center.y,
            }
        ),
        None,
        "the first pixel beyond the hit box is not included"
    );
    assert_eq!(prepared.hit(46, center_at(46)), Some(1));

    let mut searches = 0;
    let result = prepared.hit_with_search(15, center, |rectangles, pixel| {
        searches += 1;
        rectangles
            .iter()
            .rfind(|rectangle| rectangle.contains(pixel))
            .map(|rectangle| rectangle.location_index)
    });
    assert_eq!(result, Some(1));
    assert_eq!(searches, 1, "one prepared-data search is made per hit call");
}

#[test]
fn even_sized_marker_places_its_lower_right_cell_on_the_location_pixel() {
    let kinds = LocationKinds {
        kinds: vec![LocationKind {
            id: "town".into(),
            min_size: 1,
            max_size: 1,
            catchment_m: vec![1],
            house_count: vec![0],
            house_radius_cells_x256: vec![0],
            glyph: vec![vec!['#', '.'], vec!['.', '#']],
            light: Rgba8::opaque(200, 100, 20),
            dark: Rgba8::opaque(10, 20, 30),
        }],
        buildings: vec![],
        house: HouseStyle::default(),
    };
    let center = location("town", Cell { x: 10, y: 20 }, None);
    let size = i64::from(STEP_SIZE[15]);
    let center_pixel = WorldPixel {
        x: i32::try_from(
            (10_i64 * crate::FIXED_PER_CELL + crate::FIXED_PER_CELL / 2).div_euclid(size),
        )
        .unwrap(),
        y: i32::try_from(
            (20_i64 * crate::FIXED_PER_CELL + crate::FIXED_PER_CELL / 2).div_euclid(size),
        )
        .unwrap(),
    };
    let pixels = prepare_markers(std::slice::from_ref(&center), &kinds, 15);
    assert!(
        pixels
            .iter()
            .any(|pixel| pixel.pixel == center_pixel && pixel.colour == kinds.kinds[0].light)
    );
    let mut prepared = super::super::PreparedMarkers::new(vec![center], kinds);
    assert_eq!(prepared.hit(15, center_pixel), Some(0));
    assert_eq!(
        prepared.hit(
            15,
            WorldPixel {
                x: center_pixel.x - 2,
                y: center_pixel.y - 2,
            }
        ),
        Some(0),
        "the even glyph keeps prepare_markers' lower-right centring before its outline margin"
    );
    assert_eq!(
        prepared.hit(
            15,
            WorldPixel {
                x: center_pixel.x + 2,
                y: center_pixel.y,
            }
        ),
        None,
        "the even glyph's first pixel beyond its right outline edge is not a hit"
    );
    let step_46_center = WorldPixel {
        x: i32::try_from(
            (10_i64 * crate::FIXED_PER_CELL + crate::FIXED_PER_CELL / 2)
                .div_euclid(i64::from(STEP_SIZE[46])),
        )
        .unwrap(),
        y: i32::try_from(
            (20_i64 * crate::FIXED_PER_CELL + crate::FIXED_PER_CELL / 2)
                .div_euclid(i64::from(STEP_SIZE[46])),
        )
        .unwrap(),
    };
    assert_eq!(prepared.hit(46, step_46_center), Some(0));
}

#[test]
fn prepared_marker_hit_does_not_make_houses_or_buildings_targets() {
    let mut kinds = kind(1);
    kinds.kinds[0].house_count = vec![1];
    kinds.kinds[0].house_radius_cells_x256 = vec![2560];
    let mut place = location("town_a", Cell { x: 10, y: 20 }, None);
    place.building_indices = vec![0];
    let mut locations = PreparedLocations::new(vec![place.clone()], kinds.clone(), crop());
    let pixels = locations.pixels(46).expect("valid step").to_vec();
    let mut markers = super::super::PreparedMarkers::new(vec![place], kinds);
    let house_pixel = pixels
        .iter()
        .find(|pixel| pixel.palette_index >= 4 && markers.hit(46, pixel.pixel).is_none())
        .expect("fixture has a house pixel outside the marker hit rectangle");
    assert_eq!(markers.hit(46, house_pixel.pixel), None);
    let building_pixel = pixels
        .iter()
        .find(|pixel| {
            (2..4).contains(&pixel.palette_index) && markers.hit(46, pixel.pixel).is_none()
        })
        .expect("fixture has a building pixel outside the marker hit rectangle");
    assert_eq!(markers.hit(46, building_pixel.pixel), None);
}

#[test]
fn location_placement_vectors_and_zoom_thresholds_are_frozen() {
    let cell = Cell { x: 10, y: 20 };
    let place = location("town_a", cell, None);
    let kinds = kind(1);
    let offsets = [
        (-13_395, 17_278),
        (-13_155, 17_329),
        (-28_615, -12_419),
        (14_123, 17_126),
    ];
    for (index, expected) in offsets.into_iter().enumerate() {
        assert_eq!(
            super::super::accepted_offset(
                place.id.as_bytes(),
                u32::try_from(index).unwrap(),
                32_768,
                0x484f_5553,
                0x484f_5554,
            ),
            Some(expected),
            "house {index} frozen fixed-point offset"
        );
    }
    assert_eq!(
        super::super::accepted_offset(place.id.as_bytes(), 0, 32_768, 0x424c_4447, 0x424c_4448,),
        Some((22_452, 13_771)),
        "building 0 frozen offset"
    );
    assert_eq!(
        offsets.map(|(x, y)| super::super::location_pixel(cell, x, y, i64::from(STEP_SIZE[46]))),
        [
            WorldPixel { x: 40, y: 84 },
            WorldPixel { x: 40, y: 84 },
            WorldPixel { x: 38, y: 81 },
            WorldPixel { x: 44, y: 84 },
        ],
        "house anchors are the world pixels containing their fixed-point positions"
    );

    let mut marker_only = kinds.clone();
    marker_only.kinds[0].house_count = vec![1];
    marker_only.kinds[0].house_radius_cells_x256 = vec![0];
    marker_only.kinds[0].glyph = vec![vec!['#']];
    marker_only.buildings.clear();
    let at_14 = prepare_locations(std::slice::from_ref(&place), &marker_only, crop(), 14);
    let at_15 = prepare_locations(std::slice::from_ref(&place), &marker_only, crop(), 15);
    let at_45 = prepare_locations(std::slice::from_ref(&place), &marker_only, crop(), 45);
    assert!(at_14.is_empty());
    assert_eq!(
        at_15.len(),
        5,
        "the marker and outline first appear at step 15"
    );
    assert_eq!(at_45.len(), 5, "houses remain hidden through step 45");
    assert!(
        at_45.iter().all(|pixel| pixel.palette_index < 2),
        "nonzero house counts still produce markers only at step 45"
    );
    let at_46 = prepare_locations(std::slice::from_ref(&place), &marker_only, crop(), 46);
    assert_eq!(
        at_46.len(),
        6,
        "the 2x2 house appears at step 46 below the marker outline"
    );
    assert!(
        at_46.iter().any(|pixel| pixel.palette_index >= 2),
        "step 46 includes a house pixel"
    );
}
