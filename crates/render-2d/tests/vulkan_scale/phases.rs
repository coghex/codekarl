//! The phases of the milestone 5.5 scale run on Vulkan (CK-162, part C; CK-130's phases), each run by one worker on the scene thread of
//! `rig`. **Correctness passes or fails; timings are measured and reported, never gated** (owner, 2026-10-30): a figure is printed
//! beside the §11.3 reference and a reading short of its sample counts is reported as insufficient data.
//!
//! Every phase first loads what it draws (with a foreground quad moving at 60 Hz so that frames keep flowing and textures keep being
//! adopted), then does its work on a fixed 60 Hz deadline schedule, and its measurement window is the common one of CK-129 r3: opened
//! at `T0 + 5 s` (warm-up, never sampled) and ended at `start + 30 s`, adopted before `start`, read after `end` within 2 s.

use std::time::Duration;

use ck_render_2d::QuadKey;
use ck_resources::{CpuPixels, TextureKey};

use crate::layout;
use crate::rig::Scene;

#[path = "phases/caps.rs"]
mod caps;
#[path = "phases/loading_and_scene.rs"]
mod loading_and_scene;
#[path = "phases/verify.rs"]
mod verify;
#[path = "phases/workloads.rs"]
mod workloads;

pub(crate) use self::caps::{caps, caps_min, caps_min_verdict};
pub(crate) use self::loading_and_scene::{diagnostic_scene, k3_verdict};
pub(crate) use self::verify::{Window, coverage_problem, k2_verdict, verify};
pub(crate) use self::workloads::{churn, heterogeneous, loads, static_scene};

/// How long a worker may wait for a window to open.
const OPEN: Duration = Duration::from_secs(60);
/// K2's reloads: one more than the 64 extra revisions the backend may hold.
const K2_RELOADS: usize = 65;
/// The presenter counts a frame after its native step has committed and returned, so the count read at a fence can lag by the one
/// frame the (single, sequential) render thread has committed but not yet counted: a frame is taken as committed after a fence only
/// from this many frames above the count read.
const FENCE_MARGIN_FRAMES: u64 = 1;
/// K2 polls the statuses and takes the captures made since the last poll this many times per 60 Hz tick.
const K2_POLLS_PER_TICK: u32 = 4;
/// The bytes of one block of the Vulkan image pool (`crates/gpu-vulkan/src/memory.rs`, `BLOCK_SIZE`). `texture_bytes` is reserved in whole
/// blocks (and in dedicated allocations at their queried size), and the checker, uploaded when the presenter starts, holds a range of the
/// first block for the presenter's whole life, so one block is reserved from the start. Metal counts per image, which is why CK-130's
/// 64 MiB ceiling does not carry over (CK-162 part C, scale run 2).
pub(crate) const POOL_BLOCK_BYTES: u64 = 64 * 1024 * 1024;
/// Phase K's `texture_bytes`: the pool's first block plus room for four of K3's 16 MiB images. A recorded departure from CK-130's 64 MiB,
/// which is exactly one block and so leaves no room for any K3 image.
pub(crate) const CAPS_TEXTURE_BYTES: u64 = POOL_BLOCK_BYTES + 4 * K3_IMAGE_BYTES;
/// What `caps-min` runs with: CK-130's ceiling, one block.
pub(crate) const CAPS_MIN_TEXTURE_BYTES: u64 = POOL_BLOCK_BYTES;
/// K3's requests: the eight 2048 x 2048 images of set B.
pub(crate) const K3_IMAGES: u32 = 8;
/// One of them in bytes (RGBA8).
pub(crate) const K3_IMAGE_BYTES: u64 = 2048 * 2048 * 4;
/// How many decoded K2 frames are kept (their commit ordinals) for the coverage verdict: far more than the seconds K2 lasts at 60 Hz need; past
/// it the evidence is not retained and K2 fails by saying so.
const K2_MAX_FRAMES: usize = 4096;
/// How long a capture may wait for the presenter's record of its committed frame before it is called unidentified (the record is made by
/// another thread, so it can lag the capture a little).
const IDENTIFY_BOUND: Duration = Duration::from_secs(2);
/// How long all of a set may take to become ready.
const READY_BOUND: Duration = Duration::from_secs(300);
/// §11.3's reference for the warm load rate: 1,024 loads per second. Not a gate on Vulkan.
const LOAD_REFERENCE_PER_SECOND: f64 = 1024.0;
/// CK-130's accepted warm rate on Metal (`runtime-m5/ck130-worker-result.md`): 7,692 loads per second, the parity figure.
const METAL_WARM_LOADS_PER_SECOND: f64 = 7_692.0;
/// The read after a window's end waits at most this long (the recipe's `within: 2 s`).
const READ_WITHIN: Duration = Duration::from_secs(2);
/// Creations per update of the load phases.
const PER_UPDATE: usize = 128;
/// The points a drawable of `pixels` pixels is when the screen's backing scale is `scale`.
fn points(pixels: u32, scale: u32) -> u32 {
    pixels / scale
}

/// The window's size in points (960 x 540 at the scale 2 of the owner's M3 Max).
#[must_use]
pub(crate) fn window_points() -> (u32, u32) {
    (
        points(layout::DRAWABLE_WIDTH, 2),
        points(layout::DRAWABLE_HEIGHT, 2),
    )
}

/// Checks that the drawable is the recipe's 1920 x 1080 and returns the backing scale it implies.
fn check_drawable(scene: &Scene) -> Result<(u32, f64), String> {
    let (width, height) = scene.wait_open(OPEN)?;
    if (width, height) != (layout::DRAWABLE_WIDTH, layout::DRAWABLE_HEIGHT) {
        return Err(format!(
            "the drawable is {width} x {height}, not {} x {} (the recipe needs the screen's backing scale to be 2)",
            layout::DRAWABLE_WIDTH,
            layout::DRAWABLE_HEIGHT
        ));
    }
    let (points_width, _) = window_points();
    Ok((width, f64::from(width) / f64::from(points_width)))
}

/// The scale of drawable pixels to points of this run (the quads are placed in points).
#[derive(Clone, Copy)]
struct Units(f64);

impl Units {
    fn point(self, pixels: f64) -> f64 {
        pixels / self.0
    }
}

// ---------------------------------------------------------------------------------------------
// The foreground quad
// ---------------------------------------------------------------------------------------------

/// The textures the foreground quad adds to the store (one 8 x 8 image).
const FOREGROUND_TEXTURES: u64 = 1;

/// The images the store has created for uploads once set A is loaded under the foreground quad: set A's, the foreground's and, when it is
/// resident, the checker (the Vulkan presenter counts the checker in `textures_created`; the Metal presenter's count does not, so the
/// Metal harness's expectation without it does not hold here).
pub(crate) fn expected_textures_created(checker_resident: bool) -> u64 {
    u64::from(layout::SET_A) + FOREGROUND_TEXTURES + u64::from(checker_resident)
}

/// A small quad that moves along a scripted path (a Lissajous curve), published every tick: it keeps frames flowing while textures
/// load, so adoption never waits for a quad that does not exist.
struct Foreground {
    key: QuadKey,
    texture: TextureKey,
    units: Units,
    step: u64,
}

impl Foreground {
    fn new(scene: &mut Scene, units: Units) -> Result<Self, String> {
        let reservation = scene
            .service
            .reserve_pixels(8, 8)
            .map_err(|error| format!("the foreground pixels: {error:?}"))?;
        let pixels = CpuPixels::premultiplied(reservation, [20, 200, 20, 255].repeat(64))
            .map_err(|error| format!("the foreground pixels: {error:?}"))?;
        let texture = scene
            .service
            .create_from_pixels(pixels)
            .map_err(|_| "the foreground texture was refused".to_owned())?;
        Self::over(scene, units, texture)
    }

    /// A foreground over a texture the phase already loaded.
    fn over(scene: &mut Scene, units: Units, texture: TextureKey) -> Result<Self, String> {
        let reference = scene
            .service
            .retain(texture)
            .map_err(|error| format!("the foreground reference: {error:?}"))?;
        let key = scene
            .writer
            .create_quad(reference, 40.0, 40.0, 40.0, 40.0)
            .map_err(|error| format!("the foreground quad: {error:?}"))?;
        Ok(Self {
            key,
            texture,
            units,
            step: 0,
        })
    }

    /// One scripted move, published.
    fn tick(&mut self, scene: &mut Scene) {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a small step number becomes an angle"
        )]
        let angle = self.step as f64 * 0.05;
        self.step += 1;
        let (width, height) = (
            self.units.point(f64::from(layout::DRAWABLE_WIDTH)),
            self.units.point(f64::from(layout::DRAWABLE_HEIGHT)),
        );
        let x = width / 2.0 + (width / 2.0 - 60.0) * (angle * 1.0).sin();
        let y = height / 2.0 + (height / 2.0 - 60.0) * (angle * 1.3).cos();
        // A finite position of a live key: it cannot fail.
        let _ = scene.writer.set_position(self.key, x, y);
        let _ = scene.writer.publish();
    }

    /// Takes the quad out of the scene (its reference goes with it) and publishes.
    fn remove(self, scene: &mut Scene) {
        let _ = scene.writer.destroy_quad(self.key);
        let _ = scene.writer.publish();
        let _ = scene.service.release(self.texture);
    }
}
