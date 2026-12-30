use super::*;

mod network_colours;
mod network_views;
mod projection_and_look;
mod river_geometry;
mod rivers_and_locations;

fn fixture(cells: Vec<Surface>) -> MapData {
    MapData {
        crop: Crop {
            origin: Cell { x: 10, y: 20 },
            width: 3,
            height: 3,
        },
        cells,
        elevations: vec![11_004; 9],
        fertility: vec![500; 9],
        materials: BTreeMap::new(),
        climate_temperature_tenths: vec![100; 9],
        climate_half_range: vec![40; 9],
        climate_sea_nearness: vec![500; 9],
        climate_phase: 650,
        climate_gdd: vec![1000; 9],
        climate_rainfall_mm: vec![1000; 9],
        glacier: vec![false; 9],
        hillside: vec![0; 9],
        ice: Rgba8::opaque(200, 200, 200),
        ice_second: Rgba8::opaque(150, 150, 150),
        terrains: vec![TerrainStyle {
            solid: Rgba8::opaque(1, 2, 3),
            second: Rgba8::opaque(4, 5, 6),
            dark: Rgba8::opaque(7, 8, 9),
            dark_lit: Rgba8::opaque(10, 11, 12),
        }],
        sea: Rgba8::opaque(20, 21, 22),
        shallow_sea: Rgba8::opaque(23, 24, 25),
        lake: Rgba8::opaque(26, 27, 28),
        river: Rgba8::opaque(29, 30, 31),
        shallow_threshold: 100,
    }
}

fn wide_river_map() -> MapData {
    let mut map = fixture(vec![
        Surface::Land {
            terrain: 0,
            usable: true,
        };
        9
    ]);
    let crop = Crop {
        origin: Cell { x: 0, y: 0 },
        width: 300,
        height: 300,
    };
    let cells = usize::try_from(crop.width * crop.height).unwrap();
    map.crop = crop;
    map.cells = vec![
        Surface::Land {
            terrain: 0,
            usable: true,
        };
        cells
    ];
    map.elevations = vec![11_004; cells];
    map.fertility = vec![500; cells];
    map.climate_temperature_tenths = vec![100; cells];
    map.climate_gdd = vec![1000; cells];
    map.climate_rainfall_mm = vec![1000; cells];
    map.glacier = vec![false; cells];
    map.hillside = vec![0; cells];
    map
}

fn cross_tile_river() -> RiverNetwork {
    let pixel_size = STEP_SIZE[53];
    let point = |x: i32, y: i32| FixedPoint {
        x: i32::try_from(i64::from(x) * i64::from(pixel_size)).unwrap(),
        y: i32::try_from(i64::from(y) * i64::from(pixel_size)).unwrap(),
    };
    RiverNetwork {
        show_from_step: [0; 3],
        rivers: vec![RiverRiver {
            id: "cross-tile".into(),
            name: "Cross tile".into(),
            tier: 1,
        }],
        stretches: vec![
            RiverStretch {
                id: "wide-course".into(),
                river: 0,
                kind: RiverStretchKind::River,
                points: vec![point(110, 129), point(146, 129)],
                width_first: 12_000,
                width_last: 12_000,
                ends: None,
                drawn_first: 12_000,
                drawn_last: 12_000,
            },
            RiverStretch {
                id: "narrow-course".into(),
                river: 0,
                kind: RiverStretchKind::River,
                points: vec![point(110, 64), point(146, 64)],
                width_first: 100,
                width_last: 100,
                ends: None,
                drawn_first: 100,
                drawn_last: 100,
            },
        ],
    }
}

fn encoded_elevation_map() -> MapData {
    let mut map = fixture(vec![
        Surface::Land {
            terrain: 0,
            usable: true,
        };
        4
    ]);
    map.crop = Crop {
        origin: Cell { x: 0, y: 0 },
        width: 2,
        height: 2,
    };
    map.elevations = vec![11_000, 11_100, 11_400, 12_000];
    map.fertility = vec![500; 4];
    map.climate_temperature_tenths = vec![100; 4];
    map.climate_gdd = vec![1000; 4];
    map.climate_rainfall_mm = vec![1000; 4];
    map.glacier = vec![false; 4];
    map.hillside = vec![0; 4];
    map
}

fn all_land() -> Vec<Surface> {
    vec![
        Surface::Land {
            terrain: 0,
            usable: true
        };
        9
    ]
}

fn pixels_for_cell(cell: Cell, step: u8) -> Vec<WorldPixel> {
    let p = i64::from(STEP_SIZE[usize::from(step)]);
    let approximate_x = i64::from(cell.x) * FIXED_PER_CELL / p;
    let approximate_y = i64::from(cell.y) * FIXED_PER_CELL / p;
    let mut pixels = Vec::new();
    for y in (approximate_y - 8)..=(approximate_y + 8) {
        for x in (approximate_x - 8)..=(approximate_x + 8) {
            let Ok(x) = i32::try_from(x) else { continue };
            let Ok(y) = i32::try_from(y) else { continue };
            let pixel = WorldPixel { x, y };
            if sample_point(pixel, step).is_some_and(|unmoved| {
                inside_crop(
                    Crop {
                        origin: Cell { x: 10, y: 20 },
                        width: 3,
                        height: 3,
                    },
                    unmoved,
                ) && jittered_point(unmoved, step).is_some_and(|moved| cell_of(moved) == cell)
            }) {
                pixels.push(pixel);
            }
        }
    }
    pixels
}

fn fp_pixel(x: i32, y: i32, step: u8) -> FixedPoint {
    let p = STEP_SIZE[usize::from(step)];
    FixedPoint { x: x * p, y: y * p }
}
