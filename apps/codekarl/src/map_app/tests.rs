use super::helpers::{initial_step, pointer_in_view, rgba};
use super::*;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use ck_lua::{ConfigValue, Extension};
use ck_map::look::TerrainShades;
use ck_map::{FixedPoint, Location, STEP_SIZE, TerrainKind};
use ck_render_2d::MapInput;
use ck_window::{
    ActionSnapshot, InputSnapshot, InputTick, PixelSize, ScrollUnit, WindowDesc, WindowMetrics,
};

#[derive(Default)]
pub(crate) struct CapturingSink(Mutex<Option<ck_render_2d::Snapshot>>);

impl ck_render_2d::QuadSink for CapturingSink {
    fn publish(&self, snapshot: ck_render_2d::Snapshot) -> Option<ck_render_2d::Snapshot> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(snapshot)
    }
}

impl CapturingSink {
    pub(crate) fn latest(&self) -> ck_render_2d::Snapshot {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .expect("bridge published a snapshot")
            .clone()
    }
}

pub(super) struct CountingRivers {
    prepared: PreparedRivers,
    prepared_steps: HashSet<u8>,
    preparations: usize,
}

impl CountingRivers {
    fn new(lines: Vec<ck_map::RiverLine>) -> Self {
        Self {
            prepared: PreparedRivers::new(lines),
            prepared_steps: HashSet::new(),
            preparations: 0,
        }
    }
}

impl RiverViewSelector for CountingRivers {
    fn select_view(
        &mut self,
        step: u8,
        top_left: WorldPixel,
        view: ViewSize,
    ) -> Option<Vec<[u32; 2]>> {
        if self.prepared_steps.insert(step) {
            self.preparations += 1;
        }
        self.prepared.select_view(step, top_left, view)
    }
}

pub(super) fn loaded_map() -> LoadedMap {
    let crop = Crop {
        origin: ck_map::Cell {
            x: 23_882,
            y: 23_882,
        },
        width: 2,
        height: 2,
    };
    let water = ck_map::Rgba8::opaque(5, 8, 14);
    LoadedMap {
        data: ck_map::MapData {
            crop,
            cells: vec![ck_map::Surface::Sea { depth: 0 }; 4],
            elevations: vec![11_000; 4],
            fertility: vec![0; 4],
            materials: std::collections::BTreeMap::new(),
            climate_temperature_tenths: vec![100; 4],
            climate_half_range: vec![40; 4],
            climate_sea_nearness: vec![500; 4],
            climate_phase: 650,
            climate_gdd: vec![1000; 4],
            climate_rainfall_mm: vec![1000; 4],
            glacier: vec![false; 4],
            hillside: vec![0; 4],
            ice: ck_map::Rgba8::opaque(232, 233, 237),
            ice_second: ck_map::Rgba8::opaque(185, 188, 198),
            terrains: Vec::new(),
            sea: water,
            shallow_sea: water,
            lake: water,
            river: water,
            shallow_threshold: 1,
        },
        terrain_types: vec![ck_map::LoadedTerrain {
            name: "sea".into(),
            key: [0, 0, 0],
            kind: TerrainKind::Sea,
            palette_colour: water,
            style_index: None,
        }],
        grid_a: ck_map::PackedGrid {
            width: crop.width,
            height: crop.height,
            pixels: vec![[0, 0, 128, 255]; 4],
        },
        grid_b: ck_map::PackedGrid {
            width: crop.width,
            height: crop.height,
            pixels: vec![[0x2a, 0xf8, 0, 255]; 4],
        },
        rivers: Vec::new(),
        river_network: None,
    }
}

pub(super) fn loaded_map_with_rivers(rivers: Vec<ck_map::RiverLine>) -> LoadedMap {
    let mut loaded = loaded_map();
    loaded.rivers = rivers;
    loaded
}

pub(super) fn expanded_map() -> LoadedMap {
    let mut loaded = loaded_map();
    let crop = Crop {
        width: 200,
        height: 160,
        ..loaded.data.crop
    };
    let length = usize::try_from(crop.width * crop.height).expect("fixture dimensions fit");
    loaded.data.crop = crop;
    loaded.data.cells = vec![ck_map::Surface::Sea { depth: 0 }; length];
    loaded.data.elevations = vec![11_000; length];
    loaded.grid_a.width = crop.width;
    loaded.grid_a.height = crop.height;
    loaded.grid_a.pixels = vec![[0, 0, 128, 255]; length];
    loaded.grid_b.width = crop.width;
    loaded.grid_b.height = crop.height;
    loaded.grid_b.pixels = vec![[0x2a, 0xf8, 0, 255]; length];
    loaded
}

pub(super) fn controller(pan: u32, zoom: u32) -> MapController {
    controller_with_controls(pan, zoom, 24)
}

pub(super) fn controller_with_controls(pan: u32, zoom: u32, scroll: u32) -> MapController {
    let loaded = loaded_map();
    let bridge = SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut controller =
        MapController::new(&loaded, bridge, pan, zoom, scroll).expect("map lane accepts fixture");
    controller
        .open(&WindowDesc {
            title: "map controller test".to_owned(),
            width: 400,
            height: 320,
            clear: [0.0; 3],
            ..WindowDesc::default()
        })
        .expect("initial view is valid");
    controller
}

pub(super) fn expanded_controller() -> MapController {
    expanded_controller_with(400, 320, 24)
}

pub(super) fn expanded_controller_with(
    width: u32,
    height: u32,
    scroll_points_per_step: u32,
) -> MapController {
    let loaded = expanded_map();
    let bridge = SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut controller = MapController::new(&loaded, bridge, 4, 20, scroll_points_per_step)
        .expect("map lane accepts expanded fixture");
    controller
        .open(&WindowDesc {
            title: "pointer controller test".to_owned(),
            width,
            height,
            clear: [0.0; 3],
            ..WindowDesc::default()
        })
        .expect("initial view is valid");
    controller
}

pub(crate) fn hover_controller() -> MapController {
    hover_controller_with_bridge(SceneBridge::new(ck_render_2d::Filter::Nearest))
}

pub(crate) fn hover_controller_with_bridge(bridge: Arc<SceneBridge>) -> MapController {
    hover_controller_with_glyph_and_bridge(vec![vec!['#', 'd'], vec!['d', '#']], bridge)
}

pub(super) fn hover_controller_with_glyph(glyph: Vec<Vec<char>>) -> MapController {
    hover_controller_with_glyph_and_bridge(glyph, SceneBridge::new(ck_render_2d::Filter::Nearest))
}

pub(super) fn hover_controller_with_glyph_and_bridge(
    glyph: Vec<Vec<char>>,
    bridge: Arc<SceneBridge>,
) -> MapController {
    let loaded = expanded_map();
    let crop = loaded.data.crop;
    let cell = ck_map::Cell {
        x: crop.origin.x + 100,
        y: crop.origin.y + 80,
    };
    let kind = ck_map::LocationKind {
        id: "test".to_owned(),
        min_size: 1,
        max_size: 1,
        catchment_m: vec![0],
        house_count: vec![0],
        house_radius_cells_x256: vec![0],
        glyph,
        light: ck_map::Rgba8::opaque(255, 0, 0),
        dark: ck_map::Rgba8::opaque(0, 0, 0),
    };
    let location = Location {
        id: "fixture-town".to_owned(),
        name: "Fixture Town".to_owned(),
        name_en: None,
        cell,
        latitude_e4: 530_000,
        longitude_e4: -80_000,
        position: FixedPoint::default(),
        kind_index: 0,
        size: 1,
        building_indices: Vec::new(),
        abandoned: false,
        catchment_m: None,
        source: "test".to_owned(),
        confidence: ck_map::Confidence::High,
    };
    let kinds = LocationKinds {
        kinds: vec![kind],
        ..LocationKinds::default()
    };
    let mut controller = MapController::with_scenario_parts(
        &loaded,
        bridge,
        MapControls {
            pan_pixels_per_frame: 1,
            zoom_steps_per_second: 20,
            scroll_points_per_step: 24,
        },
        PreparedRivers::new(Vec::new()),
        vec![location],
        kinds,
        &[],
    )
    .expect("map lane accepts hover fixture");
    let desc = WindowDesc {
        title: "hover test".to_owned(),
        width: 400,
        height: 320,
        clear: [0.0; 3],
        ..WindowDesc::default()
    };
    controller.open(&desc).expect("initial view is valid");
    let center = FixedPoint {
        x: i32::try_from(i64::from(cell.x) * ck_map::FIXED_PER_CELL + ck_map::FIXED_PER_CELL / 2)
            .expect("fixture center fits"),
        y: i32::try_from(i64::from(cell.y) * ck_map::FIXED_PER_CELL + ck_map::FIXED_PER_CELL / 2)
            .expect("fixture center fits"),
    };
    controller.camera = Some(
        Camera::new(46, center, ViewSize::from_points(400, 320), crop)
            .expect("fixture marker fits camera"),
    );
    controller
}

/// Mirrors the CK-198 window fixture: its 2 x 2 map, 400 x 240 view, one place at the
/// southeast cell, and the same one-point-per-zoom-step scroll control.
pub(crate) fn window_case_hover_controller() -> MapController {
    let loaded = loaded_map();
    let crop = loaded.data.crop;
    let kind = ck_map::LocationKind {
        id: "town".to_owned(),
        min_size: 1,
        max_size: 1,
        catchment_m: vec![839],
        house_count: vec![0],
        house_radius_cells_x256: vec![0],
        glyph: vec![vec!['#']],
        light: ck_map::Rgba8::opaque(255, 255, 255),
        dark: ck_map::Rgba8::opaque(0, 0, 0),
    };
    let location = Location {
        id: "fixture_town".to_owned(),
        name: "Fixture Town".to_owned(),
        name_en: None,
        cell: ck_map::Cell {
            x: crop.origin.x + 1,
            y: crop.origin.y + 1,
        },
        latitude_e4: 530_000,
        longitude_e4: -80_000,
        position: FixedPoint::default(),
        kind_index: 0,
        size: 1,
        building_indices: Vec::new(),
        abandoned: false,
        catchment_m: None,
        source: "fixture".to_owned(),
        confidence: ck_map::Confidence::High,
    };
    let bridge = SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut controller = MapController::with_scenario_parts(
        &loaded,
        bridge,
        MapControls {
            pan_pixels_per_frame: 1,
            zoom_steps_per_second: 20,
            scroll_points_per_step: 1,
        },
        PreparedRivers::new(Vec::new()),
        vec![location],
        LocationKinds {
            kinds: vec![kind],
            ..LocationKinds::default()
        },
        &[],
    )
    .expect("map lane accepts window-case hover fixture");
    controller
        .open(&WindowDesc {
            title: "window-case hover fixture".to_owned(),
            width: 400,
            height: 240,
            clear: [0.0; 3],
            ..WindowDesc::default()
        })
        .expect("window-case initial view is valid");
    controller
}

pub(crate) fn hover_pointer(controller: &mut MapController) -> PointerPosition {
    let camera = controller.camera.expect("opened camera");
    let bounds = controller
        .markers
        .hit_bounds(camera.step, 0)
        .expect("fixture marker bounds");
    let top_left = camera.top_left();
    let x = (i64::from(bounds.0.x) - i64::from(top_left.x)) * 4;
    let y = (i64::from(bounds.0.y) - i64::from(top_left.y)) * 4;
    PointerPosition {
        x: i32::try_from(x * 256).expect("pointer x fits"),
        y: i32::try_from(y * 256).expect("pointer y fits"),
    }
}

pub(crate) fn select_fixture(controller: &mut MapController) {
    controller
        .camera
        .as_mut()
        .expect("opened camera")
        .set_step(46);
    let pointer = hover_pointer(controller);
    controller
        .update(&pointer_update(
            vec![PointerEvent::Down(pointer), PointerEvent::Up(pointer)],
            Some(pointer),
            false,
            false,
        ))
        .expect("fixture marker click is valid");
}

pub(super) fn update(actions: &[(&str, bool, bool)], dt: Duration) -> InputTick {
    InputTick {
        dt,
        mode: ck_window::WindowMode::Windowed,
        metrics: WindowMetrics {
            points: (400, 320),
            pixels: PixelSize {
                width: 800,
                height: 640,
            },
        },
        input: InputSnapshot {
            sequence: 1,
            actions: actions
                .iter()
                .map(|(name, held, pressed)| ActionSnapshot {
                    name: (*name).to_owned(),
                    held: *held,
                    pressed: *pressed,
                    released: false,
                })
                .collect(),
            transitions: Vec::new(),
            overflow: false,
            reset: false,
            overflow_count: 0,
            pointer_events: Vec::new(),
            pointer_position: None,
            pointer_held: false,
            pointer_overflow: false,
            typed: Vec::new(),
            typed_lost: false,
            typed_epoch: 0,
            capture: None,
        },
    }
}

pub(super) fn pointer_update(
    events: Vec<PointerEvent>,
    position: Option<PointerPosition>,
    held: bool,
    overflow: bool,
) -> InputTick {
    let mut update = update(&[], Duration::ZERO);
    update.input.pointer_events = events;
    update.input.pointer_position = position;
    update.input.pointer_held = held;
    update.input.pointer_overflow = overflow;
    update
}

pub(super) fn pointer_update_in_view(
    width: u32,
    height: u32,
    events: Vec<PointerEvent>,
    position: Option<PointerPosition>,
    held: bool,
    overflow: bool,
) -> InputTick {
    let mut update = pointer_update(events, position, held, overflow);
    update.metrics.points = (width, height);
    update.metrics.pixels = PixelSize {
        width: width.saturating_mul(2),
        height: height.saturating_mul(2),
    };
    update
}

pub(super) fn world_pixel_under(camera: Camera, position: PointerPosition) -> (i64, i64) {
    let pixel = i64::from(STEP_SIZE[usize::from(camera.step)]);
    let cursor_x = i64::from(position.x).div_euclid(4 * 256);
    let cursor_y = i64::from(position.y).div_euclid(4 * 256);
    let top_left = camera.top_left();
    (
        (i64::from(top_left.x) + cursor_x) * pixel + pixel / 2,
        (i64::from(top_left.y) + cursor_y) * pixel + pixel / 2,
    )
}

pub(super) fn at_step<R: RiverViewSelector>(controller: &mut MapController<R>, step: u8) -> Camera {
    let current = controller.camera.expect("opened camera");
    let crop = controller.crop;
    let center = FixedPoint {
        x: i32::try_from(
            i64::from(crop.origin.x) * ck_map::FIXED_PER_CELL
                + i64::from(crop.width) * ck_map::FIXED_PER_CELL / 2,
        )
        .expect("fixture center fits"),
        y: i32::try_from(
            i64::from(crop.origin.y) * ck_map::FIXED_PER_CELL
                + i64::from(crop.height) * ck_map::FIXED_PER_CELL / 2,
        )
        .expect("fixture center fits"),
    };
    let camera = Camera::new(step, center, current.view, crop).expect("fixture camera");
    controller.camera = Some(camera);
    camera
}

pub(super) fn river_test_controller() -> (
    MapController<CountingRivers>,
    Arc<SceneBridge>,
    Arc<CapturingSink>,
) {
    let center = FixedPoint {
        x: i32::try_from(23_883 * ck_map::FIXED_PER_CELL).expect("fixture coordinate fits"),
        y: i32::try_from(23_883 * ck_map::FIXED_PER_CELL).expect("fixture coordinate fits"),
    };
    let loaded = loaded_map_with_rivers(vec![ck_map::RiverLine {
        points: vec![center],
    }]);
    let bridge = SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut controller = MapController::with_rivers(
        &loaded,
        Arc::clone(&bridge),
        1,
        20,
        24,
        CountingRivers::new(loaded.rivers.clone()),
    )
    .expect("map lane accepts fixture");
    controller.layers.rivers = true;
    let desc = WindowDesc {
        title: "river controller test".to_owned(),
        width: 400,
        height: 320,
        clear: [0.0; 3],
        ..WindowDesc::default()
    };
    controller.open(&desc).expect("initial view is valid");
    let sink = Arc::new(CapturingSink::default());
    bridge
        .attach(
            &desc,
            PixelSize {
                width: 800,
                height: 640,
            },
            sink.clone(),
        )
        .expect("test sink attaches");
    (controller, bridge, sink)
}

/// A real river controller and its published frames for the UI link's ordered snapshot test.
pub(crate) fn river_link_fixture() -> (MapController, Arc<CapturingSink>) {
    let center = FixedPoint {
        x: i32::try_from(23_883 * ck_map::FIXED_PER_CELL).unwrap(),
        y: i32::try_from(23_883 * ck_map::FIXED_PER_CELL).unwrap(),
    };
    let loaded = loaded_map_with_rivers(vec![ck_map::RiverLine {
        points: vec![center],
    }]);
    let bridge = SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut controller = MapController::new(&loaded, Arc::clone(&bridge), 1, 20, 24).unwrap();
    let desc = WindowDesc {
        title: "link layers".into(),
        width: 400,
        height: 320,
        clear: [0.0; 3],
        ..WindowDesc::default()
    };
    controller.open(&desc).unwrap();
    let sink = Arc::new(CapturingSink::default());
    bridge
        .attach(
            &desc,
            PixelSize {
                width: 800,
                height: 640,
            },
            sink.clone(),
        )
        .unwrap();
    (controller, sink)
}

pub(super) fn expected_center_river(camera: Camera) -> [u32; 2] {
    let top_left = camera.top_left();
    let pixel_size = i64::from(STEP_SIZE[usize::from(camera.step)]);
    let world = WorldPixel {
        x: i32::try_from((23_883 * ck_map::FIXED_PER_CELL) / pixel_size).expect("world x fits"),
        y: i32::try_from((23_883 * ck_map::FIXED_PER_CELL) / pixel_size).expect("world y fits"),
    };
    [
        u32::try_from(i64::from(world.x) - i64::from(top_left.x)).expect("river x in view"),
        u32::try_from(i64::from(world.y) - i64::from(top_left.y)).expect("river y in view"),
    ]
}

pub(super) fn assert_crop_clamped_drag_does_not_select(clamped: &mut MapController) {
    let initial = clamped.camera.expect("camera is open");
    let crop_right = i32::try_from(
        (i64::from(clamped.crop.origin.x) + i64::from(clamped.crop.width)) * ck_map::FIXED_PER_CELL,
    )
    .expect("crop edge fits");
    let pan_pixel = STEP_SIZE[46];
    clamped.camera = Some(
        Camera::new(
            46,
            FixedPoint {
                // Start inside the crop. The drag below requests a full pixel eastward,
                // crossing this short remainder so Camera::pan must clamp at the edge.
                x: crop_right - pan_pixel / 2,
                y: initial.center.y,
            },
            initial.view,
            clamped.crop,
        )
        .expect("camera clamps to crop edge"),
    );
    let before = clamped.camera.expect("camera before crop-clamped drag");
    assert!(
        before.center.x < crop_right,
        "the camera starts inside the crop"
    );
    let attempted_center = i64::from(before.center.x) + i64::from(pan_pixel);
    assert!(
        attempted_center > i64::from(crop_right),
        "the pan crosses the crop edge"
    );
    let mut edge_camera = before;
    edge_camera.pan(1, 0, clamped.crop);
    assert_eq!(
        edge_camera.center.x, crop_right,
        "the requested pan clamps at the edge"
    );
    clamped.camera = Some(edge_camera);
    let moved = hover_pointer(clamped);
    clamped.camera = Some(before);
    // The endpoint is a visible marker after the clamped pan. A gesture-as-click mutation
    // would select it, so this guards the distinction between a clamped drag and a click.
    assert_eq!(
        clamped.selected_at(
            edge_camera,
            moved,
            ck_window::WindowMode::Windowed,
            (400, 320),
        ),
        Some(Selection {
            seq: 1,
            id: "fixture-town".to_owned(),
            name: "Fixture Town".to_owned(),
            kind: "test".to_owned(),
            size: 1,
            abandoned: false,
        }),
        "the drag endpoint is on the marker after the clamped pan"
    );
    let anchor = PointerPosition {
        x: moved.x + 4 * 256,
        y: moved.y,
    };
    clamped
        .update(&pointer_update(
            vec![
                PointerEvent::Down(anchor),
                PointerEvent::Move(moved),
                PointerEvent::Up(moved),
            ],
            Some(moved),
            false,
            false,
        ))
        .expect("crop-clamped drag is valid");
    let after = clamped.camera.expect("camera after crop-clamped drag");
    assert_eq!(
        after.center.x, crop_right,
        "the pan is clamped at the crop edge"
    );
    assert_eq!(
        clamped.selection(),
        None,
        "crossing a pixel latches a drag even when clamped"
    );
}

pub(super) fn assert_empty_map_click_does_not_select() {
    let mut empty = hover_controller();
    let outside_marker = PointerPosition { x: 0, y: 0 };
    empty
        .update(&pointer_update(
            vec![
                PointerEvent::Down(outside_marker),
                PointerEvent::Up(outside_marker),
            ],
            Some(outside_marker),
            false,
            false,
        ))
        .expect("empty-map click is valid");
    assert_eq!(empty.selection(), None, "empty map has no place to select");
}

/// The point `cells` columns and `rows` rows from the expanded fixture's top-left cell, at the middle of that cell.
pub(super) fn expanded_point(cells: i32, rows: i32) -> FixedPoint {
    FixedPoint {
        x: (23_882 + cells) * 32_768 + 16_384,
        y: (23_882 + rows) * 32_768 + 16_384,
    }
}

mod camera_and_goto;
mod drag_and_hover;
mod input_and_pan;
mod projection_and_rivers;
