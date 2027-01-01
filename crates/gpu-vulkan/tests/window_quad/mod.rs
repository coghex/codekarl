//! The textured quad on the presenter (milestone 4.5, issue 7): the cases that need a real GLFW window and surface.
//! A submodule of `window.rs`, so its cases run in the same workers, each in its own process, under the validation
//! layer (any message fails the case), with the keyboard filter and the owner-typing run.
//!
//! The surface path's pixels are read through the presenter's frame capture (`TestHooks::capture_frames`): an
//! off-screen readback alone is not proof of what the swap chain showed.

mod failures;
mod formats;
mod lifecycle;
pub(crate) mod map;

use ck_gpu_vulkan::{
    DestinationRect, FrameCapture, FrameCaptures, PixelSource, QuadStats, SourceRect, VulkanFilter,
    VulkanQuad, VulkanQuadSlot, VulkanScene,
};

use super::{
    Arc, AtomicBool, AtomicUsize, BOUND, Case, CleanupResult, Duration, Event, Gate, Mutex,
    Ordering, PresenterReport, Probes, Rig, TestHooks, VulkanPresenter, check_ledger_order,
    check_nothing_destroyed, count, reports, support, vk,
};

use failures::{
    a_device_loss_with_quad_objects_live_releases_none,
    a_failure_after_only_a_sampler_exists_is_cleaned_up, a_forced_pipeline_failure_is_one_failed,
    a_forced_texture_allocation_failure_is_one_failed,
    a_frame_abandoned_after_recording_is_uploaded_by_the_next_from_the_kept_bytes,
    a_lowered_device_limit_is_one_failed_naming_it,
    a_panic_after_submit_with_a_quad_drawn_releases_none,
    a_partial_staging_failure_is_one_failed_and_everything_is_destroyed,
    a_terminal_failure_reaps_no_quad_object_before_a_proven_teardown,
};
use formats::{
    a_publish_after_the_end_only_stores_the_value,
    an_offered_format_outside_the_supported_pair_gives_one_notice_and_the_plain_clear,
    an_srgb_only_subset_gives_one_notice_and_the_plain_clear, start_without_a_slot_is_clear_only,
    the_preferred_unorm_format_draws_the_quad,
};
use lifecycle::{
    a_move_and_a_filter_change_do_not_upload, a_proven_end_releases_every_quad_object,
    a_retired_texture_is_destroyed_only_after_its_last_submits_proof,
    a_scene_with_no_quad_draws_only_the_clear,
    a_stop_while_a_texture_is_retired_destroys_it_only_in_the_teardown,
    an_unproven_end_releases_no_quad_object, publishing_during_a_stalled_frame_allocates_nothing,
    quad_published_before_start_is_in_the_first_frame,
    replacing_the_image_repeatedly_keeps_the_cap,
    the_render_thread_holds_no_pixel_source_after_its_upload,
};

// ---------------------------------------------------------------------------------------------
// The tools
// ---------------------------------------------------------------------------------------------

/// A pixel source that counts its reads and its drop.
struct Image {
    bytes: Vec<u8>,
    reads: AtomicUsize,
    drops: Arc<AtomicUsize>,
}

impl PixelSource for Image {
    fn pixels(&self) -> &[u8] {
        self.reads.fetch_add(1, Ordering::SeqCst);
        &self.bytes
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

fn image(width: u32, height: u32, texel: impl Fn(u32, u32) -> [u8; 4]) -> Arc<Image> {
    let mut bytes = Vec::new();
    for y in 0..height {
        for x in 0..width {
            bytes.extend_from_slice(&texel(x, y));
        }
    }
    Arc::new(Image {
        bytes,
        reads: AtomicUsize::new(0),
        drops: Arc::new(AtomicUsize::new(0)),
    })
}

/// Premultiplied texels with known channels: opaque red, opaque green, half-alpha blue, fully transparent.
fn checker() -> Arc<Image> {
    image(2, 2, |x, y| match (x, y) {
        (0, 0) => [255, 0, 0, 255],
        (1, 0) => [0, 255, 0, 255],
        (0, 1) => [0, 0, 128, 128],
        _ => [0, 0, 0, 0],
    })
}

/// A solid image of one texel colour (a different allocation each call, so a different image).
fn solid(width: u32, height: u32, texel: [u8; 4]) -> Arc<Image> {
    image(width, height, |_, _| texel)
}

/// Where every quad of these cases goes: 20 by 20 target pixels at (40, 30).
const DESTINATION: DestinationRect = DestinationRect {
    left: 40,
    top: 30,
    right: 60,
    bottom: 50,
};

fn quad(image: &Arc<Image>, width: u32, height: u32, filter: VulkanFilter) -> VulkanQuad {
    quad_at(image, width, height, DESTINATION, filter)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "image sides in these cases are tiny"
)]
fn quad_at(
    image: &Arc<Image>,
    width: u32,
    height: u32,
    destination: DestinationRect,
    filter: VulkanFilter,
) -> VulkanQuad {
    VulkanQuad::new(
        Arc::clone(image) as Arc<dyn PixelSource>,
        width,
        height,
        destination,
        SourceRect {
            left: 0.0,
            top: 0.0,
            right: width as f32,
            bottom: height as f32,
        },
        filter,
    )
    .expect("a valid quad")
}

fn scene(generation: u64, quad: Option<VulkanQuad>) -> VulkanScene {
    VulkanScene::new(generation, quad)
}

/// A window, a validated instance, a quad slot and the places the presenter reports to.
struct Harness {
    rig: Rig,
    probes: Probes,
    slot: Arc<VulkanQuadSlot>,
    captures: FrameCaptures,
}

impl Harness {
    fn new() -> Self {
        Self {
            rig: Rig::open(),
            probes: Probes::new(),
            slot: VulkanQuadSlot::new(),
            captures: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Hooks that report into the probes, start with the slot and copy every drawn frame.
    fn hooks(&self) -> TestHooks {
        let mut hooks = self.probes.hooks();
        hooks.quad_slot = Some(Arc::clone(&self.slot));
        hooks.capture_frames = Some(Arc::clone(&self.captures));
        hooks
    }

    fn start(&self, hooks: TestHooks) -> VulkanPresenter {
        self.rig.start(&self.probes, hooks)
    }

    fn publish(&self, generation: u64, quad: Option<VulkanQuad>) {
        self.slot.publish(scene(generation, quad));
    }

    fn wait_generation(&mut self, presenter: &VulkanPresenter, generation: u64) {
        self.rig
            .wait(&format!("generation {generation} to be drawn"), || {
                presenter.drawn_generation() == Some(generation)
            });
    }

    fn wait_event(&mut self, what: &str, wanted: impl Fn(&Event) -> bool) {
        let probes = &self.probes;
        self.rig
            .wait(what, || count(&probes.events(), &wanted) >= 1);
    }

    /// The captured frame that drew `generation` (waits for its submit to be proven).
    fn capture_of(&mut self, generation: u64) -> FrameCapture {
        let captures = Arc::clone(&self.captures);
        self.rig
            .wait(&format!("the capture of generation {generation}"), || {
                captures
                    .lock()
                    .expect("the captures")
                    .iter()
                    .any(|frame| frame.generation == Some(generation))
            });
        let all = self.captures.lock().expect("the captures");
        all.iter()
            .rev()
            .find(|frame| frame.generation == Some(generation))
            .cloned()
            .expect("the capture is there")
    }

    fn stats(&self) -> QuadStats {
        self.probes.observer.quad_stats()
    }

    fn events(&self) -> Vec<Event> {
        self.probes.events()
    }
}

/// The pixel at (`x`, `y`) of a capture in `B8G8R8A8_UNORM`, as `[r, g, b, a]`.
fn pixel(capture: &FrameCapture, x: u32, y: u32) -> [u8; 4] {
    assert_eq!(
        capture.format,
        vk::Format::B8G8R8A8_UNORM,
        "this check reads B8G8R8A8_UNORM"
    );
    let offset = ((y * capture.size.0 + x) * 4) as usize;
    let bytes = &capture.bytes[offset..offset + 4];
    [bytes[2], bytes[1], bytes[0], bytes[3]]
}

fn near(actual: [u8; 4], wanted: [u8; 4], tolerance: u8, what: &str) {
    for (got, want) in actual.iter().zip(wanted) {
        assert!(
            got.abs_diff(want) <= tolerance,
            "{what}: {actual:?} against {wanted:?} (±{tolerance})"
        );
    }
}

/// The clear colour the rig starts with (0.1, 0.2, 0.3) as stored in `B8G8R8A8_UNORM`.
const CLEAR: [u8; 4] = [26, 51, 77, 255];

/// The checker's four blocks, each 10 by 10 target pixels, over the known clear: opaque red and green replace it,
/// half-alpha blue adds to half of it (premultiplied: `src + dst × (1 − 128/255)`), transparent leaves it.
fn check_the_checker(capture: &FrameCapture) {
    let at = |x, y| pixel(capture, x, y);
    near(at(45, 35), [255, 0, 0, 255], 1, "opaque red");
    near(at(55, 35), [0, 255, 0, 255], 1, "opaque green");
    near(
        at(45, 45),
        [13, 25, 166, 255],
        2,
        "half-alpha blue over the clear",
    );
    near(at(55, 45), CLEAR, 1, "transparent leaves the clear");
    near(at(10, 10), CLEAR, 1, "outside the quad");
    near(at(39, 35), CLEAR, 1, "just left of the quad");
    near(at(60, 35), CLEAR, 1, "just right of the quad");
}

fn position(events: &[Event], wanted: impl Fn(&Event) -> bool) -> Option<usize> {
    events.iter().position(wanted)
}

fn is_destroyed(event: &Event) -> bool {
    matches!(
        event,
        Event::QuadTextureDestroyed { .. } | Event::QuadStagingDestroyed { .. }
    )
}

/// Every quad object the observer counted is destroyed, and the books balance.
fn assert_balanced(stats: &QuadStats) {
    assert_eq!(stats.textures_alive, 0, "{stats:?}");
    assert_eq!(stats.staging_alive, 0, "{stats:?}");
    assert_eq!(stats.textures_created, stats.textures_released, "{stats:?}");
    assert_eq!(stats.staging_created, stats.staging_released, "{stats:?}");
}

/// The teardown destroyed the quad objects after the fences and semaphores (what uses them) and before the render
/// pass and the device.
fn check_quad_teardown_order(events: &[Event]) {
    let classes: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            Event::Destroyed(class) => Some(*class),
            _ => None,
        })
        // The map's objects (milestone 6, slice 1) are their own class, noted only in a run that drew a map.
        .filter(|class| *class != "map objects")
        .collect();
    assert_eq!(
        classes,
        [
            "command buffers and pool",
            "fences and semaphores",
            "quad objects",
            "image views and framebuffers",
            "render pass",
            "swap chains",
            "device",
        ],
        "the teardown order: {events:?}"
    );
}

/// Ends the presenter: proven, the books balance and the order holds. Closes the window.
fn finish_proven(mut harness: Harness, presenter: &mut VulkanPresenter) {
    let ended = Rig::end(presenter);
    assert_eq!(ended, CleanupResult::Proven);
    let events = harness.events();
    check_ledger_order(&events);
    if harness.stats().textures_created > 0
        || count(&events, |e| *e == Event::QuadPipelineCreated) > 0
    {
        check_quad_teardown_order(&events);
    }
    assert_balanced(&harness.stats());
    harness.rig.idle(Duration::from_millis(1));
    harness.rig.close(&ended);
}

pub(super) const CASES: [(&str, Case); 23] = [
    (
        "quad_published_before_start_is_in_the_first_frame",
        quad_published_before_start_is_in_the_first_frame,
    ),
    (
        "a_scene_with_no_quad_draws_only_the_clear",
        a_scene_with_no_quad_draws_only_the_clear,
    ),
    (
        "publishing_during_a_stalled_frame_allocates_nothing",
        publishing_during_a_stalled_frame_allocates_nothing,
    ),
    (
        "replacing_the_image_repeatedly_keeps_the_cap",
        replacing_the_image_repeatedly_keeps_the_cap,
    ),
    (
        "a_retired_texture_is_destroyed_only_after_its_last_submits_proof",
        a_retired_texture_is_destroyed_only_after_its_last_submits_proof,
    ),
    (
        "a_move_and_a_filter_change_do_not_upload",
        a_move_and_a_filter_change_do_not_upload,
    ),
    (
        "the_render_thread_holds_no_pixel_source_after_its_upload",
        the_render_thread_holds_no_pixel_source_after_its_upload,
    ),
    (
        "a_proven_end_releases_every_quad_object",
        a_proven_end_releases_every_quad_object,
    ),
    (
        "an_unproven_end_releases_no_quad_object",
        an_unproven_end_releases_no_quad_object,
    ),
    (
        "a_stop_while_a_texture_is_retired_destroys_it_only_in_the_teardown",
        a_stop_while_a_texture_is_retired_destroys_it_only_in_the_teardown,
    ),
    (
        "a_forced_texture_allocation_failure_is_one_failed",
        a_forced_texture_allocation_failure_is_one_failed,
    ),
    (
        "a_forced_pipeline_failure_is_one_failed",
        a_forced_pipeline_failure_is_one_failed,
    ),
    (
        "a_lowered_device_limit_is_one_failed_naming_it",
        a_lowered_device_limit_is_one_failed_naming_it,
    ),
    (
        "a_failure_after_only_a_sampler_exists_is_cleaned_up",
        a_failure_after_only_a_sampler_exists_is_cleaned_up,
    ),
    (
        "a_terminal_failure_reaps_no_quad_object_before_a_proven_teardown",
        a_terminal_failure_reaps_no_quad_object_before_a_proven_teardown,
    ),
    (
        "a_partial_staging_failure_is_one_failed_and_everything_is_destroyed",
        a_partial_staging_failure_is_one_failed_and_everything_is_destroyed,
    ),
    (
        "a_device_loss_with_quad_objects_live_releases_none",
        a_device_loss_with_quad_objects_live_releases_none,
    ),
    (
        "a_panic_after_submit_with_a_quad_drawn_releases_none",
        a_panic_after_submit_with_a_quad_drawn_releases_none,
    ),
    (
        "a_frame_abandoned_after_recording_is_uploaded_by_the_next_from_the_kept_bytes",
        a_frame_abandoned_after_recording_is_uploaded_by_the_next_from_the_kept_bytes,
    ),
    (
        "the_preferred_unorm_format_draws_the_quad",
        the_preferred_unorm_format_draws_the_quad,
    ),
    (
        "an_srgb_only_subset_gives_one_notice_and_the_plain_clear",
        an_srgb_only_subset_gives_one_notice_and_the_plain_clear,
    ),
    (
        "an_offered_format_outside_the_supported_pair_gives_one_notice_and_the_plain_clear",
        an_offered_format_outside_the_supported_pair_gives_one_notice_and_the_plain_clear,
    ),
    (
        "start_without_a_slot_is_clear_only",
        start_without_a_slot_is_clear_only,
    ),
];

/// The case that runs after the others in the list (the array above is a fixed size).
pub(super) const LAST: [(&str, Case); 1] = [(
    "a_publish_after_the_end_only_stores_the_value",
    a_publish_after_the_end_only_stores_the_value,
)];
