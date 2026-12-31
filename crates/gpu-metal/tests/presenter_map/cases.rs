//! The GPU-written map image (milestone 6, slices 1 and 6), tested as cases of the presenter test target (see `tests/presenter.rs` for
//! how a case runs: in a worker, under Metal validation and the Main Thread Checker, twice, once with the owner typing).
//!
//! The `readback_map_*` cases open no window: they draw through the presenter's own map pass and composition into off-screen textures
//! and read both the map target and the window back. The `map_*` cases start a presenter with a quad slot on a real layer and watch it
//! through the observer's counters and its captured frames.
//!
//! The fixture is `ck-map`'s slice 6 fixture (`crates/map/tests/fixture/mod.rs`, included below): a 24 x 16 crop that exercises every
//! rule of `docs/map-design.md` section 9.4 (rules 1 to 6 and 8). Every expected pixel is `ck_map::reference_colour`'s, the
//! reference the map pass must match byte for byte; slice 1's minimal rule is gone.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use ck_gpu_metal::{
    DestinationRect, MapRefusalSink, MetalFilter, MetalMap, MetalMapError, MetalMapInput,
    MetalMapRules, MetalQuad, MetalQuadSlot, MetalScene, MetalTerrainKind, MetalTerrainRule,
    PixelSource, SourceRect, readback_clear, readback_map, readback_quad,
};
use ck_map::{
    FIXED_PER_CELL, ModeInputs, PreparedLocations, PreparedRiverNetwork, PreparedRivers,
    RiverCoverage, RiverLine, STEP_SIZE, ViewSize, WorldPixel, fixture,
    reference_colour_with_locations, reference_colour_with_river_network, stockpile_value,
    yield_values,
};

use super::{BOUND, CleanupResult, Duration, Probes, Rig, TestHooks, await_presented, end};

#[path = "live_frames.rs"]
mod live_frames;
#[path = "modes.rs"]
mod modes;
#[path = "readback_core.rs"]
mod readback_core;
#[path = "readback_zoom_and_refusals.rs"]
mod readback_zoom_and_refusals;

pub(crate) use self::live_frames::{
    map_a_refused_allocation_is_told_retried_and_cleared,
    map_a_refused_resize_draws_without_the_map_and_recovers, map_a_withdrawn_map_ends_the_retry,
    map_absent_then_present, map_in_the_first_frame,
    map_overlay_palette_refusal_retries_without_replacing_the_old_generation,
    map_resize_retires_after_the_proof, map_retired_target_waits_for_its_token,
};
use self::modes::readback_map_fertility_mode;
pub(crate) use self::modes::{
    map_modes_replace_the_resident_table_and_off_draws_the_plain_map, readback_map_elevation_mode,
    readback_map_mode_refusals, readback_map_mode_with_no_places, readback_map_modes,
    readback_map_patterns_stay_pinned_to_the_world_after_a_pan,
};
pub(crate) use self::readback_core::{
    readback_map_full_rules, readback_map_location_overlays, readback_map_river_network_overlays,
    readback_map_rivers_overlay,
};
pub(crate) use self::readback_zoom_and_refusals::{
    readback_map_below_the_legacy_quad, readback_map_camera_refusals, readback_map_enlarged,
    readback_map_ireland_rivers_after_zoom, readback_map_negative_control,
    readback_map_none_is_the_frame_without_a_map, readback_map_refusals, readback_map_view_sizes,
};

// ---------------------------------------------------------------------------------------------
// The fixture
// ---------------------------------------------------------------------------------------------

const ORIGIN: [i32; 2] = fixture::ORIGIN;
const CROP: [u32; 2] = fixture::SIZE;

/// The step of the cases that do not choose one: a tenth of a cell per map pixel, so the cases see all three octaves of the sub-cell
/// detail and about ten map pixels to a cell.
const STEP: u8 = 60;

fn the_fixture() -> &'static fixture::Fixture {
    static FIXTURE: OnceLock<fixture::Fixture> = OnceLock::new();
    FIXTURE.get_or_init(fixture::fixture)
}

/// The world pixel of the crop's top-left corner at [`STEP`].
fn corner() -> [i32; 2] {
    let pixel = fixture::Fixture::crop_top_left(STEP);
    [pixel.x, pixel.y]
}

/// The world pixel `(dx, dy)` map pixels from the crop's top-left corner at [`STEP`].
fn at(dx: i32, dy: i32) -> [i32; 2] {
    let [x, y] = corner();
    [x + dx, y + dy]
}

fn kind_of(kind: fixture::Kind) -> MetalTerrainKind {
    match kind {
        fixture::Kind::Land => MetalTerrainKind::Land,
        fixture::Kind::Sea => MetalTerrainKind::Sea,
        fixture::Kind::Lake => MetalTerrainKind::Lake,
        fixture::Kind::Mountain => MetalTerrainKind::Mountain,
    }
}

/// The fixture's rule table as the presenter takes it.
fn rules_of(fixture: &fixture::Fixture) -> MetalMapRules {
    MetalMapRules {
        terrains: fixture
            .terrains
            .iter()
            .map(|terrain| {
                let shades = ck_map::look::TerrainShades::of(&terrain.style);
                MetalTerrainRule {
                    kind: kind_of(terrain.kind),
                    tone: shades.tone.map(|tone| tone.0),
                    shadow: shades.shadow.map(|tone| tone.0),
                    lit: shades.lit.map(|tone| tone.0),
                }
            })
            .collect(),
        sea: fixture.data.sea.0,
        shallow_sea: fixture.data.shallow_sea.0,
        lake: fixture.data.lake.0,
        river: fixture.data.river.0,
        ice: fixture.data.ice.0,
        ice_second: fixture.data.ice_second.0,
        overlay_palette: Vec::new(),
        shallow_threshold: fixture.data.shallow_threshold,
        steps: STEP_SIZE,
    }
}

fn input_of(fixture: &fixture::Fixture, generation: u64) -> Arc<MetalMapInput> {
    Arc::new(
        MetalMapInput::new(
            generation,
            ORIGIN,
            CROP,
            fixture.grid_a.clone().into(),
            fixture.grid_b.clone().into(),
            &rules_of(fixture),
        )
        .expect("a valid input"),
    )
}

fn input_with(generation: u64) -> Arc<MetalMapInput> {
    input_of(the_fixture(), generation)
}

fn input_with_palette(generation: u64, colour: [u8; 4]) -> Arc<MetalMapInput> {
    let fixture = the_fixture();
    let mut rules = rules_of(fixture);
    rules.overlay_palette = vec![colour];
    Arc::new(
        MetalMapInput::new(
            generation,
            ORIGIN,
            CROP,
            fixture.grid_a.clone().into(),
            fixture.grid_b.clone().into(),
            &rules,
        )
        .expect("a valid one-colour overlay input"),
    )
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> DestinationRect {
    DestinationRect {
        left,
        top,
        right,
        bottom,
    }
}

fn source(left: f32, top: f32, right: f32, bottom: f32) -> SourceRect {
    SourceRect {
        left,
        top,
        right,
        bottom,
    }
}

/// A value from 0 to 255, rounded, as a byte (the clear colour as the 8-bit values the target holds).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 and rounded just before"
)]
fn byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

fn float(value: u32) -> f32 {
    f32::from(u16::try_from(value).expect("a small number"))
}

fn signed(value: u32) -> i32 {
    i32::try_from(value).expect("a small number")
}

/// The map of `input` seen from `top_left` through a `view`, enlarged by `scale` into the top-left of the drawable: the whole
/// `view x 4 x scale` rectangle.
fn map_of(input: &Arc<MetalMapInput>, top_left: [i32; 2], view: [u32; 2], scale: u32) -> MetalMap {
    map_at(input, STEP, top_left, view, scale)
}

fn map_with_palette(input: &Arc<MetalMapInput>, top_left: [i32; 2], view: [u32; 2]) -> MetalMap {
    MetalMap::new_with_overlays(
        Arc::clone(input),
        STEP,
        top_left,
        view,
        rect(0, 0, signed(view[0] * 4), signed(view[1] * 4)),
        source(0.0, 0.0, float(view[0]), float(view[1])),
        Vec::new(),
        vec![[0, 0, 0]],
    )
    .expect("a valid map with one visible palette pixel")
}

/// [`map_of`] at a chosen zoom step.
fn map_at(
    input: &Arc<MetalMapInput>,
    step: u8,
    top_left: [i32; 2],
    view: [u32; 2],
    scale: u32,
) -> MetalMap {
    let (width, height) = (view[0] * 4 * scale, view[1] * 4 * scale);
    MetalMap::new(
        Arc::clone(input),
        step,
        top_left,
        view,
        rect(0, 0, signed(width), signed(height)),
        source(0.0, 0.0, float(view[0]), float(view[1])),
    )
    .expect("a valid map")
}

/// The reference's RGBA colour of map pixel `(x, y)` of a view at `top_left`, at [`STEP`].
fn expected_pixel(top_left: [i32; 2], x: u32, y: u32) -> [u8; 4] {
    the_fixture().reference(
        STEP,
        WorldPixel {
            x: top_left[0] + signed(x),
            y: top_left[1] + signed(y),
        },
    )
}

fn fixture_rivers(step: u8, top_left: [i32; 2], view: [u32; 2]) -> Vec<[u32; 2]> {
    let point = |x: i32, y: i32| ck_map::FixedPoint {
        x: i32::try_from((i64::from(ORIGIN[0]) + i64::from(x)) * FIXED_PER_CELL)
            .expect("fixture x fits"),
        y: i32::try_from((i64::from(ORIGIN[1]) + i64::from(y)) * FIXED_PER_CELL)
            .expect("fixture y fits"),
    };
    let lines = vec![
        RiverLine {
            points: vec![point(-2, 5), point(12, 5)],
        },
        RiverLine {
            points: vec![point(3, 1), point(20, 14)],
        },
        RiverLine {
            points: vec![point(17, 1), point(18, 15)],
        },
    ];
    for (name, line) in ["horizontal", "diagonal", "steep"].into_iter().zip(&lines) {
        assert!(
            !PreparedRivers::new(vec![line.clone()])
                .select_view(
                    step,
                    WorldPixel {
                        x: top_left[0],
                        y: top_left[1],
                    },
                    ViewSize {
                        width: view[0],
                        height: view[1],
                    },
                )
                .expect("fixture step has river coverage")
                .is_empty(),
            "the {name} fixture river is visible at step {step}"
        );
    }
    PreparedRivers::new(lines)
        .select_view(
            step,
            WorldPixel {
                x: top_left[0],
                y: top_left[1],
            },
            ViewSize {
                width: view[0],
                height: view[1],
            },
        )
        .expect("fixture step has river coverage")
}

/// The map target the reference gives, RGBA8 rows top first.
fn expected_target(top_left: [i32; 2], view: [u32; 2]) -> Vec<u8> {
    the_fixture().reference_image(STEP, top_left, view)
}

/// The pixel at (x, y) of a BGRA8 readback, as RGBA.
fn bgra_at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let offset = usize::try_from((y * width + x) * 4).expect("small");
    [
        pixels[offset + 2],
        pixels[offset + 1],
        pixels[offset],
        pixels[offset + 3],
    ]
}

const CLEAR: [f32; 3] = [0.25, 0.5, 0.75];

/// The clear colour the presenter of these cases draws (the rig starts it at (0.1, 0.2, 0.3)) as the 8-bit RGBA the drawable holds.
const PRESENTER_CLEAR: [u8; 4] = [26, 51, 77, 255];

// ---------------------------------------------------------------------------------------------

fn fixture_pixel_inside_crop(step: u8, top_left: [i32; 2], pixel: [u32; 2]) -> bool {
    let crop = the_fixture().data.crop;
    let size = i64::from(STEP_SIZE[usize::from(step)]);
    let centre = |world: i32| i64::from(world) * size + size / 2;
    let left = i64::from(crop.origin.x) * FIXED_PER_CELL;
    let top = i64::from(crop.origin.y) * FIXED_PER_CELL;
    let right = (i64::from(crop.origin.x) + i64::from(crop.width)) * FIXED_PER_CELL;
    let bottom = (i64::from(crop.origin.y) + i64::from(crop.height)) * FIXED_PER_CELL;
    let x = centre(top_left[0] + signed(pixel[0]));
    let y = centre(top_left[1] + signed(pixel[1]));
    x >= left && x < right && y >= top && y < bottom
}

/// A slot, and the hooks of a presenter started with it that keeps the frames it draws.
fn hooks_with(probes: &Probes, slot: &Arc<MetalQuadSlot>) -> TestHooks {
    TestHooks {
        quads: Some(Arc::clone(slot)),
        capture_frames: true,
        ..probes.hooks()
    }
}

fn publish(slot: &MetalQuadSlot, generation: u64, map: MetalMap) {
    slot.publish(MetalScene::new(generation, None).with_map(Some(map)));
}

pub(crate) const CASES: [(&str, fn()); 26] = [
    ("readback_map_fertility_mode", readback_map_fertility_mode),
    ("readback_map_full_rules", readback_map_full_rules),
    ("readback_map_rivers_overlay", readback_map_rivers_overlay),
    (
        "readback_map_river_network_overlays",
        readback_map_river_network_overlays,
    ),
    (
        "readback_map_location_overlays",
        readback_map_location_overlays,
    ),
    (
        "readback_map_ireland_rivers_after_zoom",
        readback_map_ireland_rivers_after_zoom,
    ),
    (
        "readback_map_negative_control",
        readback_map_negative_control,
    ),
    ("readback_map_camera_refusals", readback_map_camera_refusals),
    ("readback_map_view_sizes", readback_map_view_sizes),
    ("readback_map_enlarged", readback_map_enlarged),
    (
        "readback_map_below_the_legacy_quad",
        readback_map_below_the_legacy_quad,
    ),
    (
        "readback_map_none_is_the_frame_without_a_map",
        readback_map_none_is_the_frame_without_a_map,
    ),
    ("readback_map_refusals", readback_map_refusals),
    ("readback_map_modes", readback_map_modes),
    ("readback_map_mode_refusals", readback_map_mode_refusals),
    ("readback_map_elevation_mode", readback_map_elevation_mode),
    (
        "readback_map_patterns_stay_pinned_to_the_world_after_a_pan",
        readback_map_patterns_stay_pinned_to_the_world_after_a_pan,
    ),
    (
        "readback_map_mode_with_no_places",
        readback_map_mode_with_no_places,
    ),
    (
        "map_modes_replace_the_resident_table_and_off_draws_the_plain_map",
        map_modes_replace_the_resident_table_and_off_draws_the_plain_map,
    ),
    ("map_in_the_first_frame", map_in_the_first_frame),
    ("map_absent_then_present", map_absent_then_present),
    (
        "map_resize_retires_after_the_proof",
        map_resize_retires_after_the_proof,
    ),
    (
        "map_a_refused_allocation_is_told_retried_and_cleared",
        map_a_refused_allocation_is_told_retried_and_cleared,
    ),
    (
        "map_overlay_palette_refusal_retries_without_replacing_the_old_generation",
        map_overlay_palette_refusal_retries_without_replacing_the_old_generation,
    ),
    (
        "map_a_refused_resize_draws_without_the_map_and_recovers",
        map_a_refused_resize_draws_without_the_map_and_recovers,
    ),
    (
        "map_a_withdrawn_map_ends_the_retry",
        map_a_withdrawn_map_ends_the_retry,
    ),
];

pub(crate) const MORE: [(&str, fn()); 1] = [(
    "map_retired_target_waits_for_its_token",
    map_retired_target_waits_for_its_token,
)];
