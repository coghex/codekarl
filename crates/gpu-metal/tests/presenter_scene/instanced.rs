//! The instanced scene on a real window (CK-116): the checker's startup contract, resolution and batching through the
//! frame's ticket, the instance buffer's reuse argument, the budget and the bounds, and the pixels of the frames the
//! presenter really draws (captured off screen by the presenter's own `capture_frames` hook, which encodes the same frame a
//! second time into a shared texture). The cases use the CK-114 test driver of the parent module. Each names its negative
//! control.

#[path = "instanced/batching.rs"]
mod batching;
#[path = "instanced/bindless.rs"]
mod bindless;
#[path = "instanced/checker.rs"]
mod checker;
#[path = "instanced/compositing.rs"]
mod compositing;

use std::sync::{Arc, Mutex};

use ck_gpu_metal::{
    CapturedFrame, DestinationRect, MetalFilter, MetalFrame, MetalInstance, MetalQuad,
    MetalSceneSource,
};

use super::{
    CleanupResult, Duration, PresenterReport, Probes, Rig, Scene, TestHooks, await_presented, end,
    limits, limits_adopting, lock, reports_until, scene_limits, until,
};

pub(crate) use batching::{
    scene_batches_and_pins_once, scene_budget_and_bounds, scene_draws_adopted_revisions,
    scene_instance_buffer_is_written_only_when_free, scene_movement_uploads_nothing,
    scene_places_with_its_own_metrics,
};
pub(crate) use bindless::{
    scene_bindless_draws_one_run_and_pins_no_revision,
    scene_bindless_epoch_pin_alone_keeps_replaced_textures_until_the_frame_completes,
    scene_bindless_gate_refusal_is_one_failed_report_and_no_fallback,
    scene_bindless_slot_count_is_the_configured_one,
};
pub(crate) use checker::{
    scene_bindless_checker_residency_lifecycle, scene_checker_gates_the_first_frame,
    scene_checker_is_a_baseline_charge, scene_checker_stop_while_uploading,
    scene_checker_upload_failure,
};
pub(crate) use compositing::{
    scene_checker_error_arriving_during_the_proof, scene_filter_reaches_the_frame,
    scene_keeps_the_legacy_quad_below, scene_scale_cost, scene_unwind_retains_a_pending_checker,
    scene_without_a_scene_updates_the_latest_counters,
};

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const MAGENTA: [u8; 4] = [255, 0, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
/// The clear colour of the rig's presenters, [0.1, 0.2, 0.3], as bytes.
const CLEAR: [u8; 4] = [26, 51, 77, 255];

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> DestinationRect {
    DestinationRect {
        left,
        top,
        right,
        bottom,
    }
}

fn instance(key: u32, destination: DestinationRect) -> MetalInstance<u32> {
    MetalInstance {
        key,
        destination,
        source: WHOLE,
        tint: [255; 4],
        role: ck_gpu_metal::InstanceRole::Scene,
    }
}

/// A source that emits a fixed list and records the size it was asked to place for.
struct Fixed {
    instances: Vec<MetalInstance<u32>>,
    asked: Arc<Mutex<Vec<(u32, u32)>>>,
}

impl MetalSceneSource<u32> for Fixed {
    fn place(&self, width: u32, height: u32, out: &mut dyn FnMut(MetalInstance<u32>)) {
        lock(&self.asked).push((width, height));
        for instance in &self.instances {
            out(*instance);
        }
    }
}

fn source(instances: Vec<MetalInstance<u32>>) -> Arc<Fixed> {
    Arc::new(Fixed {
        instances,
        asked: Arc::new(Mutex::new(Vec::new())),
    })
}

fn publish(
    scene: &Scene,
    generation: u64,
    quad: Option<MetalQuad>,
    instances: Vec<MetalInstance<u32>>,
) {
    scene.frames.publish(MetalFrame::new(
        generation,
        MetalFilter::Nearest,
        quad,
        Some(source(instances)),
    ));
}

/// A grid of `count` 1 x 1 instances of the keys `key(i)`.
fn grid(count: u32, key: impl Fn(u32) -> u32) -> Vec<MetalInstance<u32>> {
    (0..count)
        .map(|index| {
            let (x, y) = (
                i32::try_from(index % 40).expect("small"),
                i32::try_from(index / 40).expect("small"),
            );
            instance(key(index), rect(x, y, x + 1, y + 1))
        })
        .collect()
}

/// The RGBA pixel at (x, y) of a captured (BGRA) frame.
fn px(frame: &CapturedFrame, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * frame.width + x) * 4) as usize;
    [
        frame.pixels[offset + 2],
        frame.pixels[offset + 1],
        frame.pixels[offset],
        frame.pixels[offset + 3],
    ]
}

/// Waits (pumping) until the observer has `captures` completed captures and returns the latest.
fn captured(rig: &mut Rig, scene: &Scene, captures: i64) -> CapturedFrame {
    until(rig, "the captured frame", || {
        scene.probes.observer.captures() >= captures
    });
    scene
        .probes
        .observer
        .captured_frame()
        .expect("a captured frame")
}

/// Waits (pumping) for the `index`-th (0-based) captured frame and returns it.
fn captured_at(rig: &mut Rig, scene: &Scene, index: u64) -> CapturedFrame {
    let wanted = i64::try_from(index).expect("small") + 1;
    until(rig, "the captured frame", || {
        scene.probes.observer.captures() >= wanted
    });
    scene
        .probes
        .observer
        .captured_frame_at(u32::try_from(index).expect("small"))
        .expect("a kept capture")
}

fn capturing(hooks: &mut TestHooks) {
    hooks.capture_frames = true;
}

/// An 8 x 8 image of one colour for the driver to offer, adopted for `key` at `revision`.
fn offer(scene: &Scene, key: u32, revision: u64, color: [u8; 4]) {
    let mut state = scene.driver();
    state.offers.push_back((key, revision, 8, 8));
    state.colors.push((key, revision, color));
}

/// The scene cases of drawing through the bindless table (CK-128).
pub(crate) const BINDLESS: [(&str, fn()); 4] = [
    (
        "scene_bindless_draws_one_run_and_pins_no_revision",
        scene_bindless_draws_one_run_and_pins_no_revision,
    ),
    (
        "scene_bindless_epoch_pin_alone_keeps_replaced_textures_until_the_frame_completes",
        scene_bindless_epoch_pin_alone_keeps_replaced_textures_until_the_frame_completes,
    ),
    (
        "scene_bindless_gate_refusal_is_one_failed_report_and_no_fallback",
        scene_bindless_gate_refusal_is_one_failed_report_and_no_fallback,
    ),
    (
        "scene_bindless_slot_count_is_the_configured_one",
        scene_bindless_slot_count_is_the_configured_one,
    ),
];

pub(crate) const CASES: [(&str, fn()); 14] = [
    (
        "scene_bindless_checker_residency_lifecycle",
        scene_bindless_checker_residency_lifecycle,
    ),
    (
        "scene_checker_gates_the_first_frame",
        scene_checker_gates_the_first_frame,
    ),
    ("scene_checker_upload_failure", scene_checker_upload_failure),
    (
        "scene_checker_stop_while_uploading",
        scene_checker_stop_while_uploading,
    ),
    (
        "scene_checker_is_a_baseline_charge",
        scene_checker_is_a_baseline_charge,
    ),
    (
        "scene_draws_adopted_revisions",
        scene_draws_adopted_revisions,
    ),
    ("scene_batches_and_pins_once", scene_batches_and_pins_once),
    (
        "scene_movement_uploads_nothing",
        scene_movement_uploads_nothing,
    ),
    (
        "scene_places_with_its_own_metrics",
        scene_places_with_its_own_metrics,
    ),
    (
        "scene_instance_buffer_is_written_only_when_free",
        scene_instance_buffer_is_written_only_when_free,
    ),
    ("scene_budget_and_bounds", scene_budget_and_bounds),
    (
        "scene_checker_error_arriving_during_the_proof",
        scene_checker_error_arriving_during_the_proof,
    ),
    (
        "scene_unwind_retains_a_pending_checker",
        scene_unwind_retains_a_pending_checker,
    ),
    (
        "scene_without_a_scene_updates_the_latest_counters",
        scene_without_a_scene_updates_the_latest_counters,
    ),
];

pub(crate) const MORE: [(&str, fn()); 3] = [
    ("scene_scale_cost", scene_scale_cost),
    (
        "scene_keeps_the_legacy_quad_below",
        scene_keeps_the_legacy_quad_below,
    ),
    (
        "scene_filter_reaches_the_frame",
        scene_filter_reaches_the_frame,
    ),
];
