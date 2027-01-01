use ck_gpu_vulkan::VulkanFilter;

use super::{
    Arc, AtomicBool, BOUND, CLEAR, CleanupResult, DestinationRect, Duration, Event, Gate, Harness,
    Image, Ordering, Rig, assert_balanced, check_ledger_order, check_quad_teardown_order,
    check_the_checker, checker, count, finish_proven, is_destroyed, near, pixel, position, quad,
    quad_at, reports, solid, support,
};

// ---------------------------------------------------------------------------------------------
// The slot, the first frame and what is drawn
// ---------------------------------------------------------------------------------------------

/// A quad published before the presenter starts is in the first frame, observed by its generation and its pixels.
pub(super) fn quad_published_before_start_is_in_the_first_frame() {
    let mut harness = Harness::new();
    let source = checker();
    harness.publish(7, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut presenter = harness.start(harness.hooks());
    harness.wait_generation(&presenter, 7);
    // The generation is published before the report is queued: wait for the report itself.
    let mut seen = Vec::new();
    harness
        .rig
        .wait_first_frame(&presenter, &mut seen, "the first-frame report", || true);
    let capture = harness.capture_of(7);
    check_the_checker(&capture);
    let first = harness.captures.lock().expect("captures")[0].clone();
    assert_eq!(first.generation, Some(7), "the first frame already had it");
    let events = harness.events();
    let created = position(&events, |e| matches!(e, Event::QuadTextureCreated { .. }));
    let submit = position(&events, |e| *e == Event::Submit);
    assert!(created < submit && created.is_some(), "{events:?}");
    finish_proven(harness, &mut presenter);
    seen.extend(reports(&presenter));
    assert_eq!(
        support::exactly_once(&seen),
        Ok(()),
        "one first-frame report to the proven end: {seen:?}"
    );
}

/// A later scene with no quad: the next queued frame is the clear only, and the generation is that scene's.
pub(super) fn a_scene_with_no_quad_draws_only_the_clear() {
    let mut harness = Harness::new();
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut presenter = harness.start(harness.hooks());
    harness.wait_generation(&presenter, 1);
    harness.publish(2, None);
    harness.wait_generation(&presenter, 2);
    let capture = harness.capture_of(2);
    near(
        pixel(&capture, 45, 35),
        CLEAR,
        1,
        "the quad's place is cleared",
    );
    near(
        pixel(&capture, 55, 45),
        CLEAR,
        1,
        "the quad's place is cleared",
    );
    let events = harness.events();
    assert_eq!(count(&events, |e| *e == Event::QuadTextureRetired), 1);
    finish_proven(harness, &mut presenter);
}

/// Publishing while a frame is stalled replaces the value and allocates nothing until a frame is drawn.
pub(super) fn publishing_during_a_stalled_frame_allocates_nothing() {
    let mut harness = Harness::new();
    let gate = Arc::new(Gate::new());
    let mut hooks = harness.hooks();
    hooks.gate = Some(Arc::clone(&gate));
    let mut presenter = harness.start(hooks);
    gate.open(1);
    harness.wait_generation(&presenter, 0);
    while gate.take_for_test() {}
    let held = harness.probes.frames();
    let images: Vec<Arc<Image>> = (1..=5_u8).map(|n| solid(2, 2, [n, 0, 0, 255])).collect();
    for (generation, source) in (1_u64..).zip(&images) {
        harness.publish(generation, Some(quad(source, 2, 2, VulkanFilter::Nearest)));
    }
    harness.rig.idle(Duration::from_millis(200));
    assert_eq!(
        harness.probes.frames(),
        held,
        "the stalled thread drew nothing"
    );
    let stalled = harness.stats();
    assert_eq!(
        (
            stalled.textures_created,
            stalled.staging_created,
            stalled.allocations.len()
        ),
        (0, 0, 0),
        "nothing was allocated while the frames were stalled: {stalled:?}"
    );
    gate.open(1);
    harness.wait_generation(&presenter, 5);
    let drawn = harness.stats();
    assert_eq!(
        (drawn.textures_created, drawn.staging_created, drawn.uploads),
        (1, 1, 1),
        "only the latest value was uploaded: {drawn:?}"
    );
    drop(images);
    gate.open(100);
    finish_proven(harness, &mut presenter);
}

/// Replacing the image again and again never has more than two textures and one staging buffer alive.
pub(super) fn replacing_the_image_repeatedly_keeps_the_cap() {
    let mut harness = Harness::new();
    let mut presenter = harness.start(harness.hooks());
    harness.wait_generation(&presenter, 0);
    let mut keep = Vec::new();
    for generation in 1..=6_u8 {
        let source = solid(3, 2, [generation, generation, 0, 255]);
        harness.publish(
            u64::from(generation),
            Some(quad(&source, 3, 2, VulkanFilter::Nearest)),
        );
        keep.push(source);
        harness.wait_generation(&presenter, u64::from(generation));
    }
    let stats = harness.stats();
    assert_eq!(stats.textures_created, 6, "{stats:?}");
    assert!(stats.textures_max_alive <= 2, "{stats:?}");
    assert!(stats.staging_max_alive <= 1, "{stats:?}");
    assert_eq!(stats.uploads, 6, "{stats:?}");
    // A queued present is not a proof yet: the older textures are reaped as the proofs arrive.
    let probes = &harness.probes;
    harness.rig.wait("the retired texture to go", || {
        probes.observer.quad_stats().textures_alive <= 1
    });
    let settled = harness.stats();
    assert_eq!(settled.textures_released, 5, "{settled:?}");
    drop(keep);
    finish_proven(harness, &mut presenter);
}

/// A retired texture is destroyed only after the ledger has the proof of the last submit that drew it: it is kept
/// while fences read as never signalled and goes after the proof, in the events' order.
pub(super) fn a_retired_texture_is_destroyed_only_after_its_last_submits_proof() {
    let mut harness = Harness::new();
    let never = Arc::new(AtomicBool::new(true));
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut hooks = harness.hooks();
    hooks.fences_never_signal = Some(Arc::clone(&never));
    let mut presenter = harness.start(hooks);
    harness.wait_generation(&presenter, 1);
    harness.publish(2, None);
    harness.wait_event("the texture to be retired", |e| {
        *e == Event::QuadTextureRetired
    });
    harness.rig.idle(Duration::from_millis(200));
    let events = harness.events();
    assert_eq!(
        count(&events, is_destroyed),
        0,
        "the last submit is not proven, so nothing is destroyed: {events:?}"
    );
    assert_eq!(harness.stats().textures_released, 0);
    never.store(false, Ordering::SeqCst);
    harness.wait_event("the retired texture to be destroyed", |e| {
        *e == Event::QuadTextureDestroyed { teardown: false }
    });
    let events = harness.events();
    let proof = position(&events, |e| {
        matches!(
            e,
            Event::FenceSignalled {
                proof: "submit",
                ..
            }
        )
    })
    .expect("the submit's proof");
    let destroyed = position(&events, |e| {
        *e == Event::QuadTextureDestroyed { teardown: false }
    })
    .expect("the destruction");
    assert!(proof < destroyed, "destroyed before the proof: {events:?}");
    harness.wait_generation(&presenter, 2);
    drop(source);
    finish_proven(harness, &mut presenter);
}

/// A move and a filter change draw again without uploading, so the pixel source is not read again.
pub(super) fn a_move_and_a_filter_change_do_not_upload() {
    let mut harness = Harness::new();
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut presenter = harness.start(harness.hooks());
    harness.wait_generation(&presenter, 1);
    let reads = source.reads.load(Ordering::SeqCst);
    let moved = DestinationRect {
        left: 100,
        top: 80,
        right: 140,
        bottom: 120,
    };
    harness.publish(
        2,
        Some(quad_at(&source, 2, 2, moved, VulkanFilter::Nearest)),
    );
    harness.wait_generation(&presenter, 2);
    let capture = harness.capture_of(2);
    near(
        pixel(&capture, 110, 90),
        [255, 0, 0, 255],
        1,
        "red at the new place",
    );
    near(
        pixel(&capture, 45, 35),
        CLEAR,
        1,
        "nothing at the old place",
    );
    harness.publish(3, Some(quad_at(&source, 2, 2, moved, VulkanFilter::Linear)));
    harness.wait_generation(&presenter, 3);
    let stats = harness.stats();
    assert_eq!((stats.textures_created, stats.uploads), (1, 1), "{stats:?}");
    assert_eq!(
        stats.allocations.len(),
        2,
        "one texture and one staging buffer: {stats:?}"
    );
    // The quads' own checks read the source, one read each; the render thread read it once, for the upload.
    assert_eq!(
        source.reads.load(Ordering::SeqCst),
        reads + 2,
        "no more reads"
    );
    drop(source);
    finish_proven(harness, &mut presenter);
}

/// The render thread holds no pixel source after its upload: replacing the slot's value frees the last reference.
pub(super) fn the_render_thread_holds_no_pixel_source_after_its_upload() {
    let mut harness = Harness::new();
    let source = checker();
    let drops = Arc::clone(&source.drops);
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut presenter = harness.start(harness.hooks());
    harness.wait_generation(&presenter, 1);
    drop(source);
    assert_eq!(drops.load(Ordering::SeqCst), 0, "the slot still holds it");
    harness.publish(2, None);
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "the replaced value held the last reference: the render thread had none"
    );
    harness.wait_generation(&presenter, 2);
    finish_proven(harness, &mut presenter);
}

// ---------------------------------------------------------------------------------------------
// Ends
// ---------------------------------------------------------------------------------------------

/// A proven end releases every quad object, after what uses them and before the render pass and the device.
pub(super) fn a_proven_end_releases_every_quad_object() {
    let mut harness = Harness::new();
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut presenter = harness.start(harness.hooks());
    harness.wait_generation(&presenter, 1);
    let before = harness.stats();
    assert_eq!(before.textures_alive, 1, "{before:?}");
    let ended = Rig::end(&mut presenter);
    assert_eq!(ended, CleanupResult::Proven);
    let events = harness.events();
    assert_eq!(
        count(&events, |e| *e
            == Event::QuadTextureDestroyed { teardown: true }),
        1,
        "{events:?}"
    );
    check_ledger_order(&events);
    check_quad_teardown_order(&events);
    assert_balanced(&harness.stats());
    drop(source);
    harness.rig.close(&ended);
}

/// Fences that never signal: an unproven end releases no quad object (a resident texture, a retired one and a
/// staging buffer are all live).
pub(super) fn an_unproven_end_releases_no_quad_object() {
    let mut harness = Harness::new();
    let never = Arc::new(AtomicBool::new(true));
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut hooks = harness.hooks();
    hooks.fences_never_signal = Some(Arc::clone(&never));
    hooks.stop_budget = Some(Duration::from_millis(300));
    let mut presenter = harness.start(hooks);
    harness.wait_generation(&presenter, 1);
    harness.publish(2, None);
    harness.wait_event("the texture to be retired", |e| {
        *e == Event::QuadTextureRetired
    });
    let ended = Rig::end(&mut presenter);
    assert!(matches!(ended, CleanupResult::Unproven { .. }), "{ended:?}");
    let events = harness.events();
    super::check_nothing_destroyed(&events);
    assert_eq!(count(&events, is_destroyed), 0, "{events:?}");
    let stats = harness.stats();
    assert_eq!(
        (stats.textures_released, stats.staging_released),
        (0, 0),
        "{stats:?}"
    );
    assert_eq!(
        (stats.textures_alive, stats.staging_alive),
        (1, 1),
        "{stats:?}"
    );
    drop(source);
    harness.rig.retire();
}

/// A stop requested while a texture is retired destroys it only in a proven teardown, never opportunistically.
pub(super) fn a_stop_while_a_texture_is_retired_destroys_it_only_in_the_teardown() {
    let mut harness = Harness::new();
    let never = Arc::new(AtomicBool::new(true));
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut hooks = harness.hooks();
    hooks.fences_never_signal = Some(Arc::clone(&never));
    let mut presenter = harness.start(hooks);
    harness.wait_generation(&presenter, 1);
    harness.publish(2, None);
    harness.wait_event("the texture to be retired", |e| {
        *e == Event::QuadTextureRetired
    });
    // The stop first; the proofs arrive after it.
    presenter.request_stop();
    harness.rig.idle(Duration::from_millis(100));
    never.store(false, Ordering::SeqCst);
    let ended = presenter
        .poll_end(BOUND)
        .expect("the presenter's end was observed");
    assert_eq!(ended, CleanupResult::Proven);
    let events = harness.events();
    assert_eq!(
        count(&events, |e| *e
            == Event::QuadTextureDestroyed { teardown: false }),
        0,
        "nothing was destroyed outside the teardown once the stop was requested: {events:?}"
    );
    assert_eq!(
        count(&events, |e| *e
            == Event::QuadTextureDestroyed { teardown: true }),
        1,
        "{events:?}"
    );
    check_ledger_order(&events);
    assert_balanced(&harness.stats());
    drop(source);
    harness.rig.close(&ended);
}
