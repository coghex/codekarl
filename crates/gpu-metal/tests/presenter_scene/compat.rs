//! The compatibility quad's first-frame gate and the held replacement image on a real window (CK-119, milestone 5, issue
//! 5d-2): the frame that would first show the legacy quad waits for its image (never the checker, never a busy retry), a
//! later replacement keeps the last image drawn on screen until the new one resolves, a failed compatibility upload is the
//! presenter's one `Failed`, and new asynchronous resources are never gated. The cases use the CK-114 test driver of the
//! parent module, whose "service verdicts" a case gives late (`defer_commit` and `commit_now`): a revision that is prepared
//! but not committed is a pending image. Each case names its negative control.

#[path = "compat/failure.rs"]
mod failure;
#[path = "compat/gate.rs"]
mod gate;
#[path = "compat/held.rs"]
mod held;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use ck_gpu_metal::{
    CapturedFrame, DestinationRect, InstanceRole, MetalFilter, MetalFrame, MetalInstance,
    MetalPresenter, MetalSceneSource, TicketEnding,
};

use super::{
    BINDLESS_DEFAULT, CleanupResult, Duration, PresenterReport, Rig, Scene, TestHooks,
    await_presented, end, limits, limits_adopting, lock, reports_until, until,
};

pub(crate) use failure::{
    scene_compat_failure_is_classified_before_any_frame_was_built,
    scene_compat_upload_failure_is_one_failed_and_never_a_hang,
};
pub(crate) use gate::{
    scene_compat_a_publication_before_the_wait_is_not_lost,
    scene_compat_blocked_state_waits_and_is_not_busy,
    scene_compat_committed_behind_older_commits_is_adopted_in_bounded_boundaries,
    scene_compat_gate_holds_the_first_frame_until_the_image_resolves,
    scene_compat_never_gates_new_asynchronous_resources,
    scene_compat_stop_while_the_gate_holds_ends_proven,
};
pub(crate) use held::{
    scene_compat_clear_releases_the_hold, scene_compat_clipped_replacement_keeps_the_hold,
    scene_compat_keeps_the_old_image_while_a_replacement_is_pending,
    scene_compat_never_goes_back_to_an_older_image,
};

const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const MAGENTA: [u8; 4] = [255, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
/// The clear colour of the rig's presenters, [0.1, 0.2, 0.3], as bytes.
const CLEAR: [u8; 4] = [26, 51, 77, 255];
/// An estimate no texture budget accepts: an upload forced to it fails as a per-item resource error.
const TOO_BIG: u64 = 1 << 50;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> DestinationRect {
    DestinationRect {
        left,
        top,
        right,
        bottom,
    }
}

fn scene_instance(key: u32, destination: DestinationRect) -> MetalInstance<u32> {
    MetalInstance {
        key,
        destination,
        source: WHOLE,
        tint: [255; 4],
        role: InstanceRole::Scene,
    }
}

fn compat_instance(key: u32, destination: DestinationRect) -> MetalInstance<u32> {
    MetalInstance {
        key,
        destination,
        source: WHOLE,
        tint: [255; 4],
        role: InstanceRole::Compat,
    }
}

/// A source that emits a fixed list (the compatibility instance first, when there is one).
struct Listed(Vec<MetalInstance<u32>>);

impl MetalSceneSource<u32> for Listed {
    fn place(&self, _width: u32, _height: u32, out: &mut dyn FnMut(MetalInstance<u32>)) {
        for instance in &self.0 {
            out(*instance);
        }
    }
}

/// Publishes a frame whose compatibility quad is `compat` (key and rectangle) and whose scene quads are `others`.
fn publish(
    scene: &Scene,
    generation: u64,
    compat: Option<(u32, DestinationRect)>,
    others: Vec<MetalInstance<u32>>,
) {
    let mut instances: Vec<MetalInstance<u32>> = compat
        .map(|(key, destination)| compat_instance(key, destination))
        .into_iter()
        .collect();
    instances.extend(others);
    scene.frames.publish(
        MetalFrame::new(
            generation,
            MetalFilter::Nearest,
            None,
            Some(Arc::new(Listed(instances))),
        )
        .with_compat_key(compat.map(|(key, _)| key)),
    );
}

/// Publishes a frame whose compatibility quad `key` places to nothing (clipped away): the key is on the frame, no instance.
fn publish_clipped(scene: &Scene, generation: u64, key: u32) {
    scene.frames.publish(
        MetalFrame::new(
            generation,
            MetalFilter::Nearest,
            None,
            Some(Arc::new(Listed(Vec::new()))),
        )
        .with_compat_key(Some(key)),
    );
}

/// An 8 x 8 image of one colour for the driver to offer for `key` at revision 1.
fn offer(scene: &Scene, key: u32, color: [u8; 4]) {
    let mut state = scene.driver();
    state.offers.push_back((key, 1, 8, 8));
    state.colors.push((key, 1, color));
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

fn capturing(hooks: &mut TestHooks) {
    hooks.capture_frames = true;
}

/// Waits (pumping) for one more captured frame than `before` and returns the latest.
fn next_capture(rig: &mut Rig, scene: &Scene, before: i64) -> CapturedFrame {
    until(rig, "a captured frame", || {
        scene.probes.observer.captures() > before
    });
    scene
        .probes
        .observer
        .captured_frame()
        .expect("a captured frame")
}

/// Waits for the capture of every command buffer committed so far and returns the latest capture.
/// `committed()` already counts the frame whose generation was seen, which `drawn()` stores only after the commit.
fn drawn_capture(rig: &mut Rig, scene: &Scene) -> CapturedFrame {
    let committed = scene.probes.observer.committed();
    until(rig, "the drawn frame's capture", || {
        scene.probes.observer.captures() >= committed
    });
    scene
        .probes
        .observer
        .captured_frame()
        .expect("a captured frame")
}

/// Publishes a frame (compatibility quad `compat`, scene quads `others`), waits for the presenter to have drawn exactly that
/// generation and for its capture, and returns the latest captured frame. Only for frames that are drawn (not held back).
fn show(
    rig: &mut Rig,
    scene: &Scene,
    presenter: &MetalPresenter,
    generation: u64,
    compat: Option<(u32, DestinationRect)>,
    others: Vec<MetalInstance<u32>>,
) -> CapturedFrame {
    publish(scene, generation, compat, others);
    until(rig, "the published generation to be drawn", || {
        presenter.drawn_generation() == Some(generation)
    });
    drawn_capture(rig, scene)
}

/// Waits until the driver has been told the revision is prepared (uploaded, not yet committed).
fn prepared(rig: &mut Rig, scene: &Scene, key: u32) {
    until(rig, "the upload to be prepared", || {
        scene.driver().prepared.contains(&(key, 1))
    });
}

/// The service's late verdict: commit `key`'s revision 1 at the next pass, and wake the render thread for it.
fn commit(scene: &Scene, presenter: &MetalPresenter, key: u32) {
    scene.driver().commit_now.push((key, 1));
    presenter.texture_wake()();
}

fn discarded(scene: &Scene) -> usize {
    scene
        .tickets()
        .iter()
        .filter(|ending| matches!(ending, TicketEnding::Discarded))
        .count()
}

fn failures(reports: &[PresenterReport]) -> usize {
    reports
        .iter()
        .filter(|report| matches!(report, PresenterReport::Failed { .. }))
        .count()
}

pub(crate) const CASES: [(&str, fn()); 11] = [
    (
        "scene_compat_gate_holds_the_first_frame_until_the_image_resolves",
        scene_compat_gate_holds_the_first_frame_until_the_image_resolves,
    ),
    (
        "scene_compat_a_publication_before_the_wait_is_not_lost",
        scene_compat_a_publication_before_the_wait_is_not_lost,
    ),
    (
        "scene_compat_stop_while_the_gate_holds_ends_proven",
        scene_compat_stop_while_the_gate_holds_ends_proven,
    ),
    (
        "scene_compat_blocked_state_waits_and_is_not_busy",
        scene_compat_blocked_state_waits_and_is_not_busy,
    ),
    (
        "scene_compat_committed_behind_older_commits_is_adopted_in_bounded_boundaries",
        scene_compat_committed_behind_older_commits_is_adopted_in_bounded_boundaries,
    ),
    (
        "scene_compat_never_gates_new_asynchronous_resources",
        scene_compat_never_gates_new_asynchronous_resources,
    ),
    (
        "scene_compat_keeps_the_old_image_while_a_replacement_is_pending",
        scene_compat_keeps_the_old_image_while_a_replacement_is_pending,
    ),
    (
        "scene_compat_never_goes_back_to_an_older_image",
        scene_compat_never_goes_back_to_an_older_image,
    ),
    (
        "scene_compat_clear_releases_the_hold",
        scene_compat_clear_releases_the_hold,
    ),
    (
        "scene_compat_clipped_replacement_keeps_the_hold",
        scene_compat_clipped_replacement_keeps_the_hold,
    ),
    (
        "scene_compat_upload_failure_is_one_failed_and_never_a_hang",
        scene_compat_upload_failure_is_one_failed_and_never_a_hang,
    ),
];

pub(crate) const MORE: [(&str, fn()); 1] = [(
    "scene_compat_failure_is_classified_before_any_frame_was_built",
    scene_compat_failure_is_classified_before_any_frame_was_built,
)];

/// The compat cases again, on the bindless path (CK-128): the same case run with `Scene::new` giving the scene a table, so the
/// compatibility quad's gate, its held image and its failures are checked through the slot resolvers (`DrawSlot`) and the
/// epoch pin, which is what the production path draws. Each is its original case with the flag set; the negative controls are
/// the originals'.
pub(crate) fn scene_bindless_compat_gate_holds_the_first_frame_until_the_image_resolves() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_gate_holds_the_first_frame_until_the_image_resolves();
}

pub(crate) fn scene_bindless_compat_stop_while_the_gate_holds_ends_proven() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_stop_while_the_gate_holds_ends_proven();
}

pub(crate) fn scene_bindless_compat_blocked_state_waits_and_is_not_busy() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_blocked_state_waits_and_is_not_busy();
}

pub(crate) fn scene_bindless_compat_a_publication_before_the_wait_is_not_lost() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_a_publication_before_the_wait_is_not_lost();
}

pub(crate) fn scene_bindless_compat_committed_behind_older_commits_is_adopted_in_bounded_boundaries()
 {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_committed_behind_older_commits_is_adopted_in_bounded_boundaries();
}

pub(crate) fn scene_bindless_compat_never_gates_new_asynchronous_resources() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_never_gates_new_asynchronous_resources();
}

pub(crate) fn scene_bindless_compat_keeps_the_old_image_while_a_replacement_is_pending() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_keeps_the_old_image_while_a_replacement_is_pending();
}

pub(crate) fn scene_bindless_compat_never_goes_back_to_an_older_image() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_never_goes_back_to_an_older_image();
}

pub(crate) fn scene_bindless_compat_clear_releases_the_hold() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_clear_releases_the_hold();
}

pub(crate) fn scene_bindless_compat_clipped_replacement_keeps_the_hold() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_clipped_replacement_keeps_the_hold();
}

pub(crate) fn scene_bindless_compat_upload_failure_is_one_failed_and_never_a_hang() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_upload_failure_is_one_failed_and_never_a_hang();
}

pub(crate) fn scene_bindless_compat_failure_is_classified_before_any_frame_was_built() {
    BINDLESS_DEFAULT.store(true, Ordering::SeqCst);
    scene_compat_failure_is_classified_before_any_frame_was_built();
}

pub(crate) const BINDLESS: [(&str, fn()); 12] = [
    (
        "scene_bindless_compat_gate_holds_the_first_frame_until_the_image_resolves",
        scene_bindless_compat_gate_holds_the_first_frame_until_the_image_resolves,
    ),
    (
        "scene_bindless_compat_stop_while_the_gate_holds_ends_proven",
        scene_bindless_compat_stop_while_the_gate_holds_ends_proven,
    ),
    (
        "scene_bindless_compat_blocked_state_waits_and_is_not_busy",
        scene_bindless_compat_blocked_state_waits_and_is_not_busy,
    ),
    (
        "scene_bindless_compat_a_publication_before_the_wait_is_not_lost",
        scene_bindless_compat_a_publication_before_the_wait_is_not_lost,
    ),
    (
        "scene_bindless_compat_committed_behind_older_commits_is_adopted_in_bounded_boundaries",
        scene_bindless_compat_committed_behind_older_commits_is_adopted_in_bounded_boundaries,
    ),
    (
        "scene_bindless_compat_never_gates_new_asynchronous_resources",
        scene_bindless_compat_never_gates_new_asynchronous_resources,
    ),
    (
        "scene_bindless_compat_keeps_the_old_image_while_a_replacement_is_pending",
        scene_bindless_compat_keeps_the_old_image_while_a_replacement_is_pending,
    ),
    (
        "scene_bindless_compat_never_goes_back_to_an_older_image",
        scene_bindless_compat_never_goes_back_to_an_older_image,
    ),
    (
        "scene_bindless_compat_clear_releases_the_hold",
        scene_bindless_compat_clear_releases_the_hold,
    ),
    (
        "scene_bindless_compat_clipped_replacement_keeps_the_hold",
        scene_bindless_compat_clipped_replacement_keeps_the_hold,
    ),
    (
        "scene_bindless_compat_upload_failure_is_one_failed_and_never_a_hang",
        scene_bindless_compat_upload_failure_is_one_failed_and_never_a_hang,
    ),
    (
        "scene_bindless_compat_failure_is_classified_before_any_frame_was_built",
        scene_bindless_compat_failure_is_classified_before_any_frame_was_built,
    ),
];
