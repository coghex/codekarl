use ck_gpu_vulkan::{PipelineFault, VulkanFilter};

use super::{
    Arc, AtomicBool, CleanupResult, Duration, Event, Gate, Harness, Ordering, PresenterReport, Rig,
    TestHooks, assert_balanced, check_the_checker, checker, count, finish_proven, is_destroyed,
    quad, reports, vk,
};

// ---------------------------------------------------------------------------------------------
// Failures
// ---------------------------------------------------------------------------------------------

/// A fault in creating the quad's objects: one `Failed` naming `message`, nothing more drawn, the partial objects
/// destroyed on the proven end.
fn a_creation_fault_is_one_failed_and_ends_proven(
    configure: impl FnOnce(&mut TestHooks),
    message: &str,
    expected: (u64, u64),
) {
    let mut harness = Harness::new();
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut hooks = harness.hooks();
    configure(&mut hooks);
    let mut presenter = harness.start(hooks);
    let mut seen = Vec::new();
    harness.rig.wait("a Failed report", || {
        seen.extend(reports(&presenter));
        seen.iter()
            .any(|report| matches!(report, PresenterReport::Failed { .. }))
    });
    harness.rig.idle(Duration::from_millis(150));
    seen.extend(reports(&presenter));
    let failures: Vec<&str> = seen
        .iter()
        .filter_map(|report| match report {
            PresenterReport::Failed { message } => Some(message.as_str()),
            PresenterReport::FirstFrameQueued => None,
        })
        .collect();
    assert_eq!(failures.len(), 1, "exactly one Failed: {seen:?}");
    assert!(
        failures[0].contains(message),
        "{failures:?} lacks {message:?}"
    );
    let events = harness.events();
    assert_eq!(
        count(&events, |e| matches!(e, Event::QuadTextureCreated { .. })),
        0,
        "no further quad object was made: {events:?}"
    );
    let stats = harness.stats();
    assert_eq!(
        (stats.textures_created, stats.staging_created),
        expected,
        "{stats:?}"
    );
    assert_eq!(presenter.drawn_generation(), None, "nothing was drawn");
    drop(source);
    finish_proven(harness, &mut presenter);
}

pub(super) fn a_forced_texture_allocation_failure_is_one_failed() {
    a_creation_fault_is_one_failed_and_ends_proven(
        |hooks| hooks.quad_faults.texture_allocation = true,
        "bytes for the quad's texture failed",
        (1, 0),
    );
}

pub(super) fn a_forced_pipeline_failure_is_one_failed() {
    a_creation_fault_is_one_failed_and_ends_proven(
        |hooks| hooks.quad_faults.pipeline = Some(PipelineFault::Pipeline),
        "vkCreateGraphicsPipelines",
        (0, 0),
    );
}

pub(super) fn a_lowered_device_limit_is_one_failed_naming_it() {
    a_creation_fault_is_one_failed_and_ends_proven(
        |hooks| hooks.quad_image_limit = Some(1),
        "over this device's maxImageDimension2D of 1",
        (0, 0),
    );
}

/// The second sampler's creation fails with the first sampler the only quad object that exists: one `Failed`, and
/// the proven end still destroys that sampler (the validation layer reports a sampler left alive at the device's
/// destruction, so the case fails on it).
pub(super) fn a_failure_after_only_a_sampler_exists_is_cleaned_up() {
    a_creation_fault_is_one_failed_and_ends_proven(
        |hooks| hooks.quad_faults.pipeline = Some(PipelineFault::SecondSampler),
        "vkCreateSampler",
        (0, 0),
    );
}

/// A non-device-loss terminal failure (the surface is lost at the first present) with a staging buffer whose upload
/// proof arrives only afterwards: nothing is released while the presenter idles failed, and the proven teardown
/// destroys everything.
pub(super) fn a_terminal_failure_reaps_no_quad_object_before_a_proven_teardown() {
    let mut harness = Harness::new();
    let never = Arc::new(AtomicBool::new(true));
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut hooks = harness.hooks();
    hooks.fences_never_signal = Some(Arc::clone(&never));
    hooks.present = vec![Some(vk::Result::ERROR_SURFACE_LOST_KHR)];
    let mut presenter = harness.start(hooks);
    let mut seen = Vec::new();
    harness.rig.wait("a Failed report", || {
        seen.extend(reports(&presenter));
        seen.iter()
            .any(|report| matches!(report, PresenterReport::Failed { .. }))
    });
    // The upload's submit is proven only now: the staging buffer is reapable, but rendering has failed.
    never.store(false, Ordering::SeqCst);
    harness.wait_event("the submit's proof", |e| {
        matches!(
            e,
            Event::FenceSignalled {
                proof: "submit",
                ..
            }
        )
    });
    harness.rig.idle(Duration::from_millis(400));
    let events = harness.events();
    assert_eq!(
        count(&events, is_destroyed),
        0,
        "a quad object was destroyed after the terminal failure, before the teardown: {events:?}"
    );
    let idle = harness.stats();
    assert_eq!(
        (idle.textures_released, idle.staging_released),
        (0, 0),
        "{idle:?}"
    );
    assert_eq!(
        (idle.textures_alive, idle.staging_alive),
        (1, 1),
        "{idle:?}"
    );
    let ended = Rig::end(&mut presenter);
    assert_eq!(ended, CleanupResult::Proven);
    let events = harness.events();
    assert_eq!(
        count(&events, |e| *e
            == Event::QuadStagingDestroyed { teardown: false }),
        0,
        "{events:?}"
    );
    assert_eq!(
        count(&events, |e| *e
            == Event::QuadTextureDestroyed { teardown: true }),
        1,
        "{events:?}"
    );
    assert_balanced(&harness.stats());
    drop(source);
    harness.rig.close(&ended);
}

/// The staging buffer's memory allocation fails after the buffer exists: one `Failed`, and the partial objects are
/// destroyed on the proven end (created equals released).
pub(super) fn a_partial_staging_failure_is_one_failed_and_everything_is_destroyed() {
    a_creation_fault_is_one_failed_and_ends_proven(
        |hooks| hooks.quad_faults.staging_allocation = true,
        "bytes for the quad's staging buffer failed",
        (1, 1),
    );
}

/// A device loss with a resident texture and its staging buffer live: `Unproven`, and no quad object is released.
pub(super) fn a_device_loss_with_quad_objects_live_releases_none() {
    let mut harness = Harness::new();
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut hooks = harness.hooks();
    hooks.present = vec![Some(vk::Result::ERROR_DEVICE_LOST)];
    let mut presenter = harness.start(hooks);
    let mut seen = Vec::new();
    harness.rig.wait("a Failed report", || {
        seen.extend(reports(&presenter));
        seen.iter()
            .any(|report| matches!(report, PresenterReport::Failed { .. }))
    });
    // Long enough for the idle service to run: with a lost device it must not reap what the proofs would allow.
    harness.rig.idle(Duration::from_millis(250));
    let before = harness.stats();
    assert_eq!(
        (before.textures_alive, before.staging_alive),
        (1, 1),
        "{before:?}"
    );
    let ended = Rig::end(&mut presenter);
    assert!(matches!(ended, CleanupResult::Unproven { .. }), "{ended:?}");
    let events = harness.events();
    super::check_nothing_destroyed(&events);
    assert_eq!(count(&events, is_destroyed), 0, "{events:?}");
    let after = harness.stats();
    assert_eq!(
        (after.textures_released, after.staging_released),
        (before.textures_released, before.staging_released),
        "no quad object was released by the loss: {after:?}"
    );
    drop(source);
    harness.rig.retire();
}

/// A panic after a submit with a quad drawn: `Unproven`, and no quad object is released.
pub(super) fn a_panic_after_submit_with_a_quad_drawn_releases_none() {
    let mut harness = Harness::new();
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut hooks = harness.hooks();
    hooks.panic_after_frames = Some(1);
    let mut presenter = harness.start(hooks);
    // The panic follows the first queued frame; the stop comes after it.
    harness
        .rig
        .wait("the first frame", || harness.probes.frames() >= 1);
    let ended = Rig::end(&mut presenter);
    let CleanupResult::Unproven { reason } = &ended else {
        panic!("a panic after the submit must give Unproven, got {ended:?}");
    };
    assert!(reason.contains("panicked"), "{reason}");
    let events = harness.events();
    super::check_nothing_destroyed(&events);
    assert_eq!(count(&events, is_destroyed), 0, "{events:?}");
    let stats = harness.stats();
    assert_eq!(
        (stats.textures_released, stats.staging_released),
        (0, 0),
        "{stats:?}"
    );
    assert!(stats.textures_alive >= 1, "{stats:?}");
    drop(source);
    harness.rig.retire();
}

// ---------------------------------------------------------------------------------------------
// Upload states
// ---------------------------------------------------------------------------------------------

/// A frame abandoned after its upload was recorded: the pixel source is already released, the texture is not
/// uploaded and `drawn_generation` is unchanged; the next frame draws the quad from the kept staging bytes
/// without asking the source again.
pub(super) fn a_frame_abandoned_after_recording_is_uploaded_by_the_next_from_the_kept_bytes() {
    let mut harness = Harness::new();
    let source = checker();
    harness.publish(1, Some(quad(&source, 2, 2, VulkanFilter::Nearest)));
    let mut hooks = harness.hooks();
    hooks.abandon_after_record = 1;
    // One frame step through the gate: the abandoned one. The next waits at the gate, so what is checked below is
    // the state right after the abandon, whatever the thread would do next.
    let gate = Arc::new(Gate::new());
    hooks.gate = Some(Arc::clone(&gate));
    gate.open(1);
    let mut presenter = harness.start(hooks);
    harness.wait_event("the abandon", |e| *e == Event::ReleaseImages);
    assert_eq!(
        Arc::strong_count(&source),
        2,
        "the test and the slot hold the source; the render thread holds none"
    );
    assert_eq!(
        source.reads.load(Ordering::SeqCst),
        2,
        "the quad's check and one upload read"
    );
    assert_eq!(presenter.drawn_generation(), None, "no frame was queued");
    assert_eq!(harness.stats().uploads, 0, "the upload was not submitted");
    let events = harness.events();
    assert_eq!(
        count(&events, |e| *e == Event::QuadUploadRecorded),
        1,
        "{events:?}"
    );
    gate.open(1);
    harness.wait_generation(&presenter, 1);
    let capture = harness.capture_of(1);
    check_the_checker(&capture);
    let stats = harness.stats();
    assert_eq!(
        (stats.uploads, stats.textures_created, stats.staging_created),
        (1, 1, 1),
        "{stats:?}"
    );
    assert_eq!(
        source.reads.load(Ordering::SeqCst),
        2,
        "the second upload came from the kept staging buffer"
    );
    let events = harness.events();
    assert_eq!(
        count(&events, |e| *e == Event::QuadUploadRecorded),
        2,
        "{events:?}"
    );
    drop(source);
    finish_proven(harness, &mut presenter);
}
