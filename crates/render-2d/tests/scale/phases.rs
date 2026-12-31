//! The phases of the milestone 5 scale acceptance (CK-130), each run by one worker on the scene thread of `rig`.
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
#[path = "phases/loading_and_measurement.rs"]
mod loading_and_measurement;
#[path = "phases/verify_and_workloads.rs"]
mod verify_and_workloads;

pub(crate) use self::caps::caps;
pub(crate) use self::verify_and_workloads::{churn, heterogeneous, loads, static_scene, verify};

/// How long a worker may wait for a window to open.
const OPEN: Duration = Duration::from_secs(60);
/// K2's reloads: one more than the 64 extra revisions the backend may hold.
const K2_RELOADS: usize = 65;
/// The presenter counts a frame after its native step has committed and returned, so the count read at a fence can lag by the one
/// frame the (single, sequential) render thread has committed but not yet counted: a frame is taken as committed after a fence only
/// from this many frames above the count read.
const FENCE_MARGIN_FRAMES: u64 = 1;
/// K2 polls the statuses and the latest capture this many times per 60 Hz tick.
const K2_POLLS_PER_TICK: u32 = 4;
/// How long all of a set may take to become ready.
const READY_BOUND: Duration = Duration::from_secs(300);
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
