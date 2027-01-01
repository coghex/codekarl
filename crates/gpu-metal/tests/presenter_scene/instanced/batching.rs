use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use ck_gpu_metal::{MetalFilter, MetalFrame, MetalInstance, MetalSceneSource, SceneLimits};

use super::{
    BLACK, BLUE, CLEAR, CleanupResult, Duration, GREEN, MAGENTA, PresenterReport, RED, Rig, Scene,
    WHITE, await_presented, captured, captured_at, capturing, end, grid, instance, limits,
    limits_adopting, lock, offer, publish, px, rect, reports_until, until,
};

// ---------------------------------------------------------------------------------------------
// Resolution, batching and the pixels of real frames
// ---------------------------------------------------------------------------------------------

/// Adopted revisions are drawn with CK-114's redraw rule: with no other redraw a committed revision is adopted and the
/// frame the rule makes wanted shows its pixels (checker before, the image after; a newer revision of the key after
/// that); and with one adoption per boundary, three committed revisions are shown in turn, one per frame. Negative
/// control: drawing the checker for a resolved key, or resolving a stale revision, fails the pixel checks.
pub(crate) fn scene_draws_adopted_revisions() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    scene.driver().adopt_limit = 1;
    // Four 32 x 32 cells in a row, keys 7, 8, 9, 10.
    let cells: Vec<MetalInstance<u32>> = (0..4_i32)
        .map(|i| {
            instance(
                7 + u32::try_from(i).expect("small"),
                rect(32 * i, 0, 32 * (i + 1), 32),
            )
        })
        .collect();
    publish(&scene, 1, None, cells);
    let mut presenter = scene.start(&rig, limits_adopting(1), None, capturing);
    // Frame 1: nothing is shown yet, so every cell is the checker.
    until(&mut rig, "the first frame", || {
        scene.probes.observer.captures() >= 1
    });
    let frame = captured_at(&mut rig, &scene, 0);
    for cell in 0..4 {
        assert_eq!(
            px(&frame, 32 * cell + 4, 4),
            MAGENTA,
            "cell {cell} is the checker"
        );
    }
    rig.pump_for(Duration::from_millis(200));
    let settled = scene.probes.frames();
    // Key 7 is offered and committed: the rule wants a frame for it, and no redraw is asked for.
    offer(&scene, 7, 1, RED);
    presenter.texture_wake()();
    until(&mut rig, "the frame for key 7", || {
        scene.probes.frames() > settled
    });
    rig.pump_for(Duration::from_millis(200));
    assert_eq!(
        scene.probes.frames(),
        settled + 1,
        "exactly the frame the rule made wanted"
    );
    let frame = captured_at(&mut rig, &scene, settled);
    assert_eq!(px(&frame, 4, 4), RED, "the adopted revision of key 7");
    assert_eq!(px(&frame, 32 + 4, 4), MAGENTA);
    // A newer revision of the same key replaces it.
    offer(&scene, 7, 2, BLUE);
    presenter.texture_wake()();
    until(&mut rig, "the frame for revision 2", || {
        scene.probes.frames() > settled + 1
    });
    rig.pump_for(Duration::from_millis(200));
    assert_eq!(scene.probes.frames(), settled + 2);
    let frame = captured_at(&mut rig, &scene, settled + 1);
    assert_eq!(px(&frame, 4, 4), BLUE, "the new revision, not the old one");
    // Three committed revisions, one adoption per boundary: three frames, each showing one more.
    for (key, color) in [(8, GREEN), (9, WHITE), (10, RED)] {
        offer(&scene, key, 1, color);
    }
    presenter.texture_wake()();
    until(&mut rig, "three more frames", || {
        scene.probes.frames() >= settled + 5
    });
    rig.pump_for(Duration::from_millis(300));
    assert_eq!(
        scene.probes.frames(),
        settled + 5,
        "one frame per adopted revision, then idle"
    );
    for (turn, shown) in [(2_u64, 1_usize), (3, 2), (4, 3)] {
        let frame = captured_at(&mut rig, &scene, settled + turn);
        let resolved = (1..4)
            .filter(|&cell| px(&frame, 32 * cell + 4, 4) != MAGENTA)
            .count();
        assert_eq!(
            resolved, shown,
            "frame {turn}: one more adopted revision is shown"
        );
    }
    let frame = captured_at(&mut rig, &scene, settled + 4);
    assert_eq!(
        [
            px(&frame, 4, 4),
            px(&frame, 36, 4),
            px(&frame, 68, 4),
            px(&frame, 100, 4)
        ],
        [BLUE, GREEN, WHITE, RED]
    );
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// Batching and resolution through the real frame: one thousand instances of one shown texture are one instanced draw and
/// one pin; one thousand alternating two shown textures are a thousand draws; the counters say so, and a repeated key is
/// pinned once (the ledger's live pins while the frame is in flight). Negative control: sorting by texture, or pinning per
/// instance, changes the counters.
pub(crate) fn scene_batches_and_pins_once() {
    let mut rig = Rig::open();
    let mut scene = Scene::new();
    scene.bounds = SceneLimits {
        max_quads: 2048,
        binding_geometry_bytes: 128 * 1024 * 1024,
    };
    offer(&scene, 1, 1, RED);
    offer(&scene, 2, 1, BLUE);
    let mut presenter = scene.start(&rig, limits(), None, |hooks| {
        // Frames complete slowly, so a boundary pass sees the previous frame's ticket still pinned.
        hooks.completion_delay = Duration::from_millis(250);
    });
    presenter.texture_wake()();
    until(&mut rig, "both adopted", || {
        scene.driver().adopted.iter().map(Vec::len).sum::<usize>() >= 2
    });
    publish(&scene, 10, None, grid(1000, |_| 1));
    until(&mut rig, "the one-texture frame", || {
        presenter.drawn_generation() == Some(10)
    });
    let one = presenter.stats();
    assert_eq!(
        (
            one.last.instances,
            one.last.batches,
            one.last.texture_binds,
            one.last.resolved,
            one.last.checker
        ),
        (1000, 1, 1, 1000, 0),
        "{one:?}"
    );
    assert_eq!(one.last.pinned, 1, "one key, many instances: one pin");
    publish(&scene, 11, None, grid(1000, |index| 1 + index % 2));
    until(&mut rig, "the alternating frame", || {
        presenter.drawn_generation() == Some(11)
    });
    let alternating = presenter.stats();
    assert_eq!(
        (
            alternating.last.instances,
            alternating.last.batches,
            alternating.last.texture_binds
        ),
        (1000, 1000, 1000),
        "{alternating:?}"
    );
    assert_eq!(alternating.last.pinned, 2);
    // A smaller frame after it: the latest value follows, the peak does not.
    publish(&scene, 12, None, grid(5, |_| 1));
    until(&mut rig, "the small frame", || {
        presenter.drawn_generation() == Some(12)
    });
    let small = presenter.stats();
    assert_eq!(
        (small.last.instances, small.last.batches),
        (5, 1),
        "{small:?}"
    );
    assert_eq!(
        (small.peak.instances, small.peak.batches, small.peak.pinned),
        (1000, 1000, 2),
        "the peak keeps the largest of each counter: {small:?}"
    );
    assert!(small.frames >= 3);
    // The ledger counted one pin per revision, not per instance, at a boundary pass while the frame was in flight.
    assert!(
        scene.driver().max_live_pins <= 2,
        "live pins: {}",
        scene.driver().max_live_pins
    );
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// Moving every instance for many frames leaves the store's upload and texture counters unchanged: only instance data
/// changes. Negative control: re-uploading a texture per frame moves `batches_submitted`.
pub(crate) fn scene_movement_uploads_nothing() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    offer(&scene, 1, 1, RED);
    let mut presenter = scene.start(&rig, limits(), None, |_| {});
    presenter.texture_wake()();
    until(&mut rig, "adopted", || {
        scene.driver().adopted.iter().map(Vec::len).sum::<usize>() >= 1
    });
    publish(&scene, 1, None, grid(200, |_| 1));
    until(&mut rig, "the first frame", || {
        presenter.drawn_generation() == Some(1)
    });
    let before = scene
        .driver()
        .stats
        .clone()
        .expect("a pass saw the ledger")
        .upload;
    for generation in 2..60_i32 {
        let shifted: Vec<MetalInstance<u32>> = (0..200)
            .map(|i| {
                instance(
                    1,
                    rect(
                        generation + i % 40,
                        i / 40,
                        generation + i % 40 + 1,
                        i / 40 + 1,
                    ),
                )
            })
            .collect();
        publish(
            &scene,
            u64::try_from(generation).expect("positive"),
            None,
            shifted,
        );
        until(&mut rig, "a moved frame", || {
            presenter.drawn_generation() == Some(u64::try_from(generation).expect("positive"))
        });
    }
    rig.pump_for(Duration::from_millis(100));
    let after = scene
        .driver()
        .stats
        .clone()
        .expect("a pass saw the ledger")
        .upload;
    assert_eq!(
        after.batches_submitted, before.batches_submitted,
        "no upload"
    );
    assert_eq!(after.batches_prepared, before.batches_prepared);
    assert_eq!(after.live_textures, before.live_textures);
    assert_eq!(after.texture_bytes_measured, before.texture_bytes_measured);
    assert_eq!(
        scene.probes.observer.quad_textures_created(),
        0,
        "and no legacy texture either"
    );
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// A source that carries its own metrics places with them whatever size the presenter passes (the passed size is the
/// drawable's, informational for such a source), and the shader's viewport is always the actual drawable: a quad placed in
/// drawable pixels fills exactly its share of the capture. Negative control: placing with the passed size, or a viewport
/// taken from the source's metrics, moves the quad.
pub(crate) fn scene_places_with_its_own_metrics() {
    /// Places one checker quad at a position of its own 100 x 100 metrics, ignoring the arguments.
    struct Own {
        asked: Arc<Mutex<Vec<(u32, u32)>>>,
    }

    impl MetalSceneSource<u32> for Own {
        fn place(&self, width: u32, height: u32, out: &mut dyn FnMut(MetalInstance<u32>)) {
            lock(&self.asked).push((width, height));
            out(instance(1, rect(10, 10, 74, 74)));
        }
    }

    let mut rig = Rig::open();
    let scene = Scene::new();
    let asked = Arc::new(Mutex::new(Vec::new()));
    scene.frames.publish(MetalFrame::new(
        1,
        MetalFilter::Nearest,
        None,
        Some(Arc::new(Own {
            asked: Arc::clone(&asked),
        })),
    ));
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    let frame = {
        until(&mut rig, "the frame", || scene.probes.frames() >= 1);
        captured(&mut rig, &scene, 1)
    };
    // The presenter passed the drawable's size; the source ignored it; the quad is where the source's own metrics put it.
    let (width, height) = rig.pixels;
    assert!(
        lock(&asked).iter().all(|size| *size == (width, height)),
        "{:?}",
        lock(&asked)
    );
    assert_eq!(px(&frame, 10 + 4, 10 + 4), MAGENTA);
    assert_eq!(px(&frame, 10 + 12, 10 + 4), BLACK);
    assert_eq!(px(&frame, 9, 9), CLEAR, "outside the quad is the clear");
    assert_eq!(px(&frame, 74, 74), CLEAR);
    // The viewport is the drawable: a quad over the top half of the drawable fills exactly rows 0..height/2.
    let half = i32::try_from(height / 2).expect("small");
    publish(
        &scene,
        2,
        None,
        vec![instance(
            1,
            rect(0, 0, i32::try_from(width).expect("small"), half),
        )],
    );
    until(&mut rig, "the second frame", || {
        presenter.drawn_generation() == Some(2)
    });
    let frame = captured(&mut rig, &scene, 2);
    let row = |y: u32| (0..width).any(|x| px(&frame, x, y) == MAGENTA);
    assert!(
        row(0) && row(height / 2 - 1),
        "the quad reaches the top and the middle"
    );
    assert!(!row(height / 2 + 2), "and stops at half of the drawable");
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// The one instance buffer is written only once the previous frame's command buffer has completed. With the completion
/// held, the next frame step finds the buffer in use, writes nothing into it, and draws after the completion arrives.
/// Negative control: checking after the first write (or not at all) counts the second frame's instances as written while
/// the first frame's completion is still pending.
pub(crate) fn scene_instance_buffer_is_written_only_when_free() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    publish(&scene, 1, None, grid(10, |_| 5));
    // Every committed frame's completion is held until the test opens the gate: the ordering under test is established by
    // the state observed, not by elapsed time.
    let gate = Arc::new(AtomicI32::new(0));
    let mut presenter = {
        let gate = Arc::clone(&gate);
        scene.start(&rig, limits(), None, move |hooks| {
            hooks.frame_completion_gate = Some(gate);
        })
    };
    until(&mut rig, "the first frame", || scene.probes.frames() >= 1);
    let written = presenter.stats().instances_written;
    assert!(written >= 10, "{written}");
    // The second frame is asked for while the first one's completion is held.
    publish(&scene, 2, None, grid(25, |_| 5));
    until(&mut rig, "a busy attempt", || {
        presenter.stats().buffer_busy >= 1
    });
    // Long enough for an unheld completion to have arrived many times over; a held one cannot, however long this takes.
    rig.pump_for(Duration::from_millis(150));
    let during = presenter.stats();
    assert_eq!(scene.probes.frames(), 1, "the second frame has not drawn");
    assert_eq!(
        scene.probes.observer.completion_handlers_run(),
        0,
        "the first frame's completion is still held"
    );
    assert_eq!(
        during.instances_written, written,
        "nothing was written into the buffer while the previous command buffer was outstanding"
    );
    gate.store(1, Ordering::SeqCst);
    until(&mut rig, "the second frame", || {
        presenter.drawn_generation() == Some(2)
    });
    let after = presenter.stats();
    assert_eq!(after.last.instances, 25);
    assert!(after.instances_written >= written + 25);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// Budget and bounds: a `binding_geometry_bytes` too small for `max_quads` instances is refused naming both numbers (as
/// asked for, and as measured after alignment); a source that emits more than `max_quads` draws the first `max_quads` and
/// counts the rest as dropped; an invalid instance is skipped and counted, never a panic. Negative control: an unchecked
/// budget starts the presenter; an unbounded write overruns the buffer (the validation layer aborts).
pub(crate) fn scene_budget_and_bounds() {
    // Too small as asked for: 1,000 scene, 1,024 top-layer and one compatibility instance need 97,200 bytes.
    {
        let mut rig = Rig::open();
        let mut scene = Scene::new();
        scene.bounds = SceneLimits {
            max_quads: 1000,
            binding_geometry_bytes: 97_199,
        };
        let mut presenter = scene.start(&rig, limits(), None, |_| {});
        let mut reports = Vec::new();
        assert!(reports_until(&mut rig, &presenter, &mut reports, 1));
        let PresenterReport::Failed { message } = &reports[0] else {
            panic!("the setup must fail: {reports:?}");
        };
        assert!(
            message.contains("97200") && message.contains("97199"),
            "{message}"
        );
        assert_eq!(scene.probes.frames(), 0);
        await_presented(&mut rig, &scene.probes.observer);
        assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    }
    // Fits as asked for but not once the allocation is measured and aligned (a page is larger than 97,200 bytes).
    {
        let mut rig = Rig::open();
        let mut scene = Scene::new();
        scene.bounds = SceneLimits {
            max_quads: 1000,
            binding_geometry_bytes: 97_200,
        };
        let mut presenter = scene.start(&rig, limits(), None, |_| {});
        let mut reports = Vec::new();
        assert!(reports_until(&mut rig, &presenter, &mut reports, 1));
        let PresenterReport::Failed { message } = &reports[0] else {
            panic!("the measured allocation must not fit: {reports:?}");
        };
        assert!(
            message.contains("measured") && message.contains("97200"),
            "{message}"
        );
        await_presented(&mut rig, &scene.probes.observer);
        assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    }
    // The bounds: 16 quads of room, 40 valid instances and 3 invalid ones.
    {
        let mut rig = Rig::open();
        let mut scene = Scene::new();
        scene.bounds = SceneLimits {
            max_quads: 16,
            binding_geometry_bytes: 128 * 1024 * 1024,
        };
        let mut all = grid(40, |_| 1);
        for slot in [3_usize, 20, 41] {
            let mut bad = instance(1, rect(0, 0, 4, 4));
            bad.source = [0.0, 0.0, f32::INFINITY, 1.0];
            all.insert(slot.min(all.len()), bad);
        }
        publish(&scene, 1, None, all);
        let mut presenter = scene.start(&rig, limits(), None, |_| {});
        until(&mut rig, "the frame", || scene.probes.frames() >= 1);
        let stats = presenter.stats();
        assert_eq!(
            stats.last.instances, 16,
            "the first max_quads in painter order"
        );
        assert_eq!(stats.last.dropped, 24, "the rest are counted");
        assert_eq!(stats.last.skipped, 3, "the invalid ones took no slot");
        await_presented(&mut rig, &scene.probes.observer);
        assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    }
}
