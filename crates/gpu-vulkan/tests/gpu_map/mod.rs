//! The GPU-written map image (milestone 6, slices 1 and 6), off screen: the presenter's own map pass and composition, read back under
//! the validation layer (with synchronization validation) with no window. A submodule of `gpu.rs`, so the group that runs that target
//! runs these.
//!
//! The fixture is `ck-map`'s slice 6 fixture (`crates/map/tests/fixture/mod.rs`, included below): a 24 x 16 crop that exercises every
//! rule of `docs/map-design.md` section 9.4 (rules 1 to 6 and 8). Every expected pixel is `ck_map::reference_colour`'s, the reference
//! the map pass must match byte for byte; slice 1's minimal rule is gone. Any validation message fails a case, hazards between the map
//! pass and the window pass included.
//!
//! The window readback is `B8G8R8A8_UNORM` (a texel `(r, g, b, a)` reads back as `[b, g, r, a]`); the map target is `R8G8B8A8_UNORM`.

use std::sync::{Arc, OnceLock};

use ck_gpu_vulkan::{
    DestinationRect, PixelSource, SourceRect, VulkanMap, VulkanMapInput, VulkanMapRules,
    VulkanTerrainKind, VulkanTerrainRule,
};
use ck_map::{FIXED_PER_CELL, PreparedRivers, RiverLine, STEP_SIZE, ViewSize, WorldPixel, fixture};

use super::{assert_log_clean, destroy, validated_with};

const ORIGIN: [i32; 2] = fixture::ORIGIN;
const CROP: [u32; 2] = fixture::SIZE;

/// The step of the cases that do not choose one: a tenth of a cell per map pixel, so the cases see all three octaves of the sub-cell
/// detail and about ten map pixels to a cell.
const STEP: u8 = 60;

struct Bytes(Vec<u8>);

impl PixelSource for Bytes {
    fn pixels(&self) -> &[u8] {
        &self.0
    }
}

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

fn kind_of(kind: fixture::Kind) -> VulkanTerrainKind {
    match kind {
        fixture::Kind::Land => VulkanTerrainKind::Land,
        fixture::Kind::Sea => VulkanTerrainKind::Sea,
        fixture::Kind::Lake => VulkanTerrainKind::Lake,
        fixture::Kind::Mountain => VulkanTerrainKind::Mountain,
    }
}

/// The fixture's rule table as the presenter takes it.
fn rules_of(fixture: &fixture::Fixture) -> VulkanMapRules {
    VulkanMapRules {
        terrains: fixture
            .terrains
            .iter()
            .map(|terrain| VulkanTerrainRule {
                kind: kind_of(terrain.kind),
                solid: terrain.style.solid.0,
                second: terrain.style.second.0,
                dark: terrain.style.dark.0,
                // Vulkan is compile-only until the milestone's catch-up (CK-239): its map pass still has the earlier look's rule fields,
                // filled from the new tones just so that this builds. These cases are not run, and their fixtures are regenerated then.
                dark_second: terrain.style.dark_lit.0,
                cap: terrain.style.solid.0,
                high_ground: terrain.style.dark.0,
                relief: [0, 1],
                mix_percent: 0,
                cap_heights: [0, 1],
            })
            .collect(),
        sea: fixture.data.sea.0,
        shallow_sea: fixture.data.shallow_sea.0,
        lake: fixture.data.lake.0,
        river: fixture.data.river.0,
        overlay_palette: Vec::new(),
        shallow_threshold: fixture.data.shallow_threshold,
        steps: STEP_SIZE,
    }
}

fn input_of(fixture: &fixture::Fixture, generation: u64) -> Arc<VulkanMapInput> {
    Arc::new(
        VulkanMapInput::new(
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

fn input_with(generation: u64) -> Arc<VulkanMapInput> {
    input_of(the_fixture(), generation)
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

fn float(value: u32) -> f32 {
    f32::from(u16::try_from(value).expect("a small number"))
}

fn signed(value: u32) -> i32 {
    i32::try_from(value).expect("a small number")
}

/// The map of `input` seen from `top_left` through a `view`, enlarged by `scale` into the top-left of the window.
fn map_of(
    input: &Arc<VulkanMapInput>,
    top_left: [i32; 2],
    view: [u32; 2],
    scale: u32,
) -> VulkanMap {
    map_at(input, STEP, top_left, view, scale)
}

/// [`map_of`] at a chosen zoom step.
fn map_at(
    input: &Arc<VulkanMapInput>,
    step: u8,
    top_left: [i32; 2],
    view: [u32; 2],
    scale: u32,
) -> VulkanMap {
    let (width, height) = (view[0] * 4 * scale, view[1] * 4 * scale);
    VulkanMap::new(
        Arc::clone(input),
        step,
        top_left,
        view,
        rect(0, 0, signed(width), signed(height)),
        source(0.0, 0.0, float(view[0]), float(view[1])),
    )
    .expect("a valid map")
}

/// The map target the reference gives, RGBA8 rows top first.
fn expected_target(top_left: [i32; 2], view: [u32; 2]) -> Vec<u8> {
    the_fixture().reference_image(STEP, top_left, view)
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

/// A clear colour as the bytes a `B8G8R8A8_UNORM` target stores, as RGBA.
fn clear_rgba(rgb: [f32; 3]) -> [u8; 4] {
    let byte = |value: f32| -> u8 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a value in 0..=1 times 255 and rounded is in 0..=255"
        )]
        let rounded = (value * 255.0).round() as u8;
        rounded
    };
    [byte(rgb[0]), byte(rgb[1]), byte(rgb[2]), 255]
}

/// The Vulkan loader, an instance with validation **and synchronization validation**, and the log: every case starts here.
macro_rules! rig {
    () => {{
        let loader = load_loader().expect("the Vulkan loader loads");
        let instance = validated_with(&loader, true);
        let log = instance.validation_log();
        (loader, instance, log)
    }};
}

mod composition;
mod modes;
mod overlays;
