use ck_gpu_vulkan::{QuadSkipped, VulkanFilter};

use super::{
    Arc, AtomicBool, CleanupResult, Event, Harness, Ordering, Rig, TestHooks, VulkanPresenter,
    check_the_checker, checker, count, finish_proven, quad, vk,
};

// ---------------------------------------------------------------------------------------------
// The surface formats
// ---------------------------------------------------------------------------------------------

/// Starts a presenter that sees only `wanted` of the formats the real surface offers, and waits for its choice. The
/// case fails, naming what the surface offered, if none of `wanted` is among them.
fn start_with_formats(
    harness: &mut Harness,
    wanted: &[vk::Format],
    configure: impl FnOnce(&mut TestHooks),
) -> (VulkanPresenter, vk::Format) {
    let mut hooks = harness.hooks();
    hooks.forced_surface_formats = Some(wanted.to_vec());
    configure(&mut hooks);
    let presenter = harness.start(hooks);
    harness.wait_event("the format choice", |e| {
        matches!(e, Event::Formats { .. }) || matches!(e, Event::Failed(_))
    });
    let events = harness.events();
    let Some(Event::Formats { offered, chosen }) = events
        .iter()
        .find(|e| matches!(e, Event::Formats { .. }))
        .cloned()
    else {
        panic!("the surface offers none of {wanted:?} (failed set-up): {events:?}");
    };
    assert!(
        wanted.contains(&chosen),
        "the surface offers none of {wanted:?}; it offered {offered:?}"
    );
    (presenter, chosen)
}

/// The preferred `UNORM` format draws the quad: known-channel alpha results on the surface path.
pub(super) fn the_preferred_unorm_format_draws_the_quad() {
    let mut harness = Harness::new();
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let (mut presenter, chosen) =
        start_with_formats(&mut harness, &[vk::Format::B8G8R8A8_UNORM], |_| {});
    assert_eq!(chosen, vk::Format::B8G8R8A8_UNORM);
    harness.wait_generation(&presenter, 1);
    let capture = harness.capture_of(1);
    assert_eq!(capture.format, vk::Format::B8G8R8A8_UNORM);
    check_the_checker(&capture);
    assert!(
        presenter.take_quad_notice().is_none(),
        "no notice for a supported format"
    );
    drop(source);
    finish_proven(harness, &mut presenter);
}

/// A format the quad cannot be drawn on: one notice, the plain clear, no quad object, and the wake ran after the
/// notice. `uniform`: the capture shows the same colour everywhere (the quad's place included).
fn a_format_without_the_quad_gives_one_notice_and_the_plain_clear(wanted: &[vk::Format]) {
    let mut harness = Harness::new();
    let hold = Arc::new(AtomicBool::new(true));
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let (mut presenter, chosen) = start_with_formats(&mut harness, wanted, |hooks| {
        hooks.hold_acquire = Some(Arc::clone(&hold));
    });
    // The frame is held before its acquire, so no report has been made: the only wake so far is the notice's.
    let wakes = Arc::clone(&harness.probes.wakes);
    harness
        .rig
        .wait("the notice's wake", || wakes.load(Ordering::SeqCst) >= 1);
    assert_eq!(harness.probes.frames(), 0, "no frame was queued yet");
    assert_eq!(
        presenter.take_quad_notice(),
        Some(QuadSkipped { format: chosen }),
        "the notice names the surface format"
    );
    assert_eq!(presenter.take_quad_notice(), None, "taken once");
    hold.store(false, Ordering::SeqCst);
    harness.wait_generation(&presenter, 1);
    harness.publish(2, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    harness.wait_generation(&presenter, 2);
    assert_eq!(presenter.take_quad_notice(), None, "once per run");
    let capture = harness.capture_of(2);
    let bytes_per_pixel = capture.bytes.len() / (capture.size.0 * capture.size.1) as usize;
    let at = |x: u32, y: u32| {
        let offset = (y * capture.size.0 + x) as usize * bytes_per_pixel;
        capture.bytes[offset..offset + bytes_per_pixel].to_vec()
    };
    assert_eq!(
        at(45, 35),
        at(10, 10),
        "the quad's place shows the plain clear"
    );
    assert_eq!(
        at(55, 45),
        at(10, 10),
        "the quad's place shows the plain clear"
    );
    let events = harness.events();
    assert_eq!(
        count(&events, |e| matches!(e, Event::QuadSkipped(_))),
        1,
        "{events:?}"
    );
    assert_eq!(
        count(&events, |e| matches!(e, Event::QuadTextureCreated { .. })),
        0,
        "{events:?}"
    );
    assert_eq!(
        count(&events, |e| *e == Event::QuadPipelineCreated),
        0,
        "an unsupported format creates no quad object, so it cannot fail set-up: {events:?}"
    );
    assert_eq!(harness.stats().textures_created, 0);
    drop(source);
    finish_proven(harness, &mut presenter);
}

pub(super) fn an_srgb_only_subset_gives_one_notice_and_the_plain_clear() {
    a_format_without_the_quad_gives_one_notice_and_the_plain_clear(&[vk::Format::B8G8R8A8_SRGB]);
}

pub(super) fn an_offered_format_outside_the_supported_pair_gives_one_notice_and_the_plain_clear() {
    a_format_without_the_quad_gives_one_notice_and_the_plain_clear(&[
        vk::Format::A2B10G10R10_UNORM_PACK32,
        vk::Format::R16G16B16A16_SFLOAT,
    ]);
}

// ---------------------------------------------------------------------------------------------
// Start, with and without a slot; the slot after the end
// ---------------------------------------------------------------------------------------------

/// `start` without a slot behaves exactly as today: clear only, no quad object, no generation, no notice.
pub(super) fn start_without_a_slot_is_clear_only() {
    let mut harness = Harness::new();
    let mut presenter = harness.start(harness.probes.hooks());
    harness
        .rig
        .wait("the first frame", || harness.probes.frames() >= 1);
    assert_eq!(presenter.drawn_generation(), None);
    assert_eq!(presenter.take_quad_notice(), None);
    let events = harness.events();
    assert_eq!(
        count(&events, |e| matches!(
            e,
            Event::QuadPipelineCreated
                | Event::QuadTextureCreated { .. }
                | Event::QuadSkipped(_)
                | Event::Formats { .. }
        )),
        0,
        "{events:?}"
    );
    finish_proven(harness, &mut presenter);
}

/// A publish after the presenter ended only stores the value: no wake, no GPU object, no generation.
pub(super) fn a_publish_after_the_end_only_stores_the_value() {
    let mut harness = Harness::new();
    let mut presenter = harness.start(harness.hooks());
    harness.wait_generation(&presenter, 0);
    let ended = Rig::end(&mut presenter);
    assert_eq!(ended, CleanupResult::Proven);
    let wakes = harness.probes.wakes.load(Ordering::SeqCst);
    let source = checker();
    harness.publish(9, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    drop(presenter);
    harness.publish(10, None);
    assert_eq!(
        harness.probes.wakes.load(Ordering::SeqCst),
        wakes,
        "nothing woke"
    );
    assert_eq!(harness.stats().textures_created, 0);
    drop(source);
    harness.rig.close(&ended);
}
