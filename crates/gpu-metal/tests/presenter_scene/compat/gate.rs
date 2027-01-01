use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use ck_gpu_metal::WaitPause;

use super::{
    BLUE, CLEAR, CleanupResult, Duration, GREEN, MAGENTA, PresenterReport, RED, Rig, Scene,
    await_presented, capturing, commit, discarded, drawn_capture, end, limits, limits_adopting,
    next_capture, offer, prepared, publish, publish_clipped, px, rect, scene_instance, until,
};

// ---------------------------------------------------------------------------------------------
// The initial gate
// ---------------------------------------------------------------------------------------------

/// A compatibility quad set before the window opens, its image pending: no frame is committed (the committed-frame counter
/// stays 0), no checker is ever drawn for it, the render thread and the main thread keep running, and the first committed
/// frame shows its image. While held after recording but before drain, one stats snapshot already includes the completed gate hold
/// with that frame. Negative control: without the gate the first frame shows the checker (magenta) for it.
pub(crate) fn scene_compat_gate_holds_the_first_frame_until_the_image_resolves() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    let before_drain = Arc::new(AtomicI32::new(1));
    scene.driver().defer_commit.push(1);
    offer(&scene, 1, RED);
    publish(&scene, 7, Some((1, rect(0, 0, 32, 32))), Vec::new());
    let mut presenter = scene.start(&rig, limits(), None, |hooks| {
        hooks.capture_frames = true;
        hooks.hold_before_drain = Some(Arc::clone(&before_drain));
    });
    until(&mut rig, "the first attempt to be held", || {
        presenter.stats().gate_holds >= 1
    });
    prepared(&mut rig, &scene, 1);
    // The window is pumped (the main thread is not blocked) while the image is pending.
    rig.pump_for(Duration::from_millis(400));
    assert_eq!(
        scene.probes.frames(),
        0,
        "no frame while the image is pending"
    );
    assert_eq!(scene.probes.observer.committed(), 0);
    assert_eq!(
        scene.probes.observer.captures(),
        0,
        "no checker was ever drawn"
    );
    assert_eq!(presenter.drawn_generation(), None);
    assert!(presenter.take_report().is_none(), "no FirstFrameQueued yet");
    assert!(presenter.stats().gate_holds >= 1);
    // The commit alone lets the frame through.
    commit(&scene, &presenter, 1);
    until(&mut rig, "the committed frame held before drain", || {
        before_drain.load(Ordering::SeqCst) == -1
    });
    assert_eq!(
        scene.probes.observer.first_frame_hook_report_visible(),
        None,
        "the hold is before the drawn-frame hook"
    );
    let stats = presenter.stats();
    before_drain.store(0, Ordering::SeqCst);
    until(&mut rig, "the drawn-frame hook", || {
        scene.probes.observer.first_frame_hook_report_visible() == Some(true)
    });
    assert_eq!(
        scene.probes.observer.first_frame_hook_report_visible(),
        Some(true),
        "FirstFrameQueued is visible when the first drawn-frame hook advances after the held stats snapshot"
    );
    assert_eq!(
        presenter.take_report(),
        Some(PresenterReport::FirstFrameQueued)
    );
    assert_eq!(
        (
            stats.last.instances,
            stats.last.resolved,
            stats.last.checker
        ),
        (1, 1, 0),
        "the compatibility quad was drawn with its image, never the checker"
    );
    assert_eq!(
        stats.frames, 1,
        "the held snapshot includes the committed frame: {stats:?}"
    );
    assert!(
        stats.gate_longest_hold_micros > 0,
        "the same held snapshot includes the frame's compatibility hold: {stats:?}"
    );
    assert_eq!(presenter.drawn_generation(), Some(7));
    let frame = next_capture(&mut rig, &scene, 0);
    assert_eq!(px(&frame, 16, 16), RED);
    assert_ne!(px(&frame, 16, 16), MAGENTA);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// A stop while the first frame is held ends `Proven` promptly, with no frame committed. Negative control: a retry loop
/// that never checks the stop would leave the case timing out.
pub(crate) fn scene_compat_stop_while_the_gate_holds_ends_proven() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    scene.driver().defer_commit.push(1);
    offer(&scene, 1, RED);
    publish(&scene, 1, Some((1, rect(0, 0, 32, 32))), Vec::new());
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    until(&mut rig, "the first attempt to be held", || {
        presenter.stats().gate_holds >= 1
    });
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    assert_eq!(scene.probes.frames(), 0);
    assert_eq!(scene.probes.observer.committed(), 0);
}

/// The blocked state waits on its condition and is not busy: after one held attempt the ticket counter stops moving while
/// the gating key has no committed revision (a pending frame-quad texture, its commit and a same-key frame do not unblock
/// it), its commit alone resumes it, and a frame that clears the compatibility quad, or replaces it, unblocks it.
/// Negative control: keeping the frame merely wanted shows the counter climbing while blocked.
pub(crate) fn scene_compat_blocked_state_waits_and_is_not_busy() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    {
        let mut state = scene.driver();
        state.defer_commit.extend([1, 5]);
    }
    offer(&scene, 1, RED);
    offer(&scene, 5, GREEN);
    publish(
        &scene,
        1,
        Some((1, rect(0, 0, 32, 32))),
        vec![scene_instance(5, rect(64, 0, 96, 32))],
    );
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    until(&mut rig, "the first attempt to be held", || {
        presenter.stats().gate_holds >= 1
    });
    prepared(&mut rig, &scene, 1);
    prepared(&mut rig, &scene, 5);
    // The entry handshake: one held attempt, then the counters stop moving while nothing changes.
    rig.pump_for(Duration::from_millis(200));
    let held = (discarded(&scene), presenter.stats().gate_holds);
    rig.pump_for(Duration::from_millis(500));
    assert_eq!(
        (discarded(&scene), presenter.stats().gate_holds),
        held,
        "no frame is built or ticketed while the gating image is pending"
    );
    // An unrelated frame-quad texture committing does not unblock it.
    commit(&scene, &presenter, 5);
    rig.pump_for(Duration::from_millis(400));
    assert_eq!(
        (discarded(&scene), presenter.stats().gate_holds),
        held,
        "an unrelated commit does not wake the gate"
    );
    assert_eq!(scene.probes.frames(), 0);
    // The gating commit resumes it: the next frame draws the image (and adopts the unrelated texture on the way).
    commit(&scene, &presenter, 1);
    until(&mut rig, "the frame after the commit", || {
        scene.probes.frames() >= 1
    });
    let frame = next_capture(&mut rig, &scene, 0);
    assert_eq!(px(&frame, 16, 16), RED);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);

    // A frame that clears the compatibility quad unblocks it; so does one that replaces it with a resolved image.
    for replacement in [false, true] {
        let mut rig = Rig::open();
        let scene = Scene::new();
        scene.driver().defer_commit.push(1);
        offer(&scene, 1, RED);
        offer(&scene, 2, BLUE);
        publish(&scene, 1, Some((1, rect(0, 0, 32, 32))), Vec::new());
        let mut presenter = scene.start(&rig, limits(), None, capturing);
        until(&mut rig, "the first attempt to be held", || {
            presenter.stats().gate_holds >= 1
        });
        rig.pump_for(Duration::from_millis(200));
        assert_eq!(scene.probes.frames(), 0);
        if replacement {
            publish(&scene, 2, Some((2, rect(40, 40, 72, 72))), Vec::new());
        } else {
            publish(&scene, 2, None, Vec::new());
        }
        until(&mut rig, "the frame after the new publication", || {
            scene.probes.frames() >= 1
        });
        let frame = next_capture(&mut rig, &scene, 0);
        if replacement {
            assert_eq!(px(&frame, 56, 56), BLUE, "the replacement's image");
        } else {
            assert_eq!(px(&frame, 16, 16), CLEAR, "no compatibility quad any more");
        }
        await_presented(&mut rig, &scene.probes.observer);
        assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    }
}

/// A publication that lands after the render thread read the gate and before it decides to wait is not lost: the thread is
/// stopped at exactly that point (the first gated attempt done, nothing left to do), one frame that clears the compat quad, or
/// replaces it with a resolved image, is published, and the thread then goes on **with no other wake** (no second publication,
/// no texture completion, no redraw). Negative control: deciding to wait on the gate read before the pause (the stale
/// predicate) sleeps with the new frame unseen and the generation never draws.
pub(crate) fn scene_compat_a_publication_before_the_wait_is_not_lost() {
    for replacement in [false, true] {
        let mut rig = Rig::open();
        let scene = Scene::new();
        scene.driver().defer_commit.push(1);
        offer(&scene, 1, RED);
        offer(&scene, 2, BLUE);
        publish(&scene, 1, Some((1, rect(0, 0, 32, 32))), Vec::new());
        let pause = Arc::new(WaitPause::new());
        let mut presenter = scene.start(&rig, limits(), None, |hooks| {
            hooks.capture_frames = true;
            hooks.wait_pause = Some(Arc::clone(&pause));
        });
        until(&mut rig, "the first attempt to be held", || {
            presenter.stats().gate_holds >= 1
        });
        prepared(&mut rig, &scene, 1);
        prepared(&mut rig, &scene, 2);
        // The thread goes round once more with nothing changed and stops where it would decide to wait.
        pause.arm();
        presenter.texture_wake()();
        until(&mut rig, "the thread to reach the wait decision", || {
            pause.arrived()
        });
        assert_eq!(scene.probes.frames(), 0);
        if replacement {
            publish(&scene, 2, Some((2, rect(40, 40, 72, 72))), Vec::new());
        } else {
            publish(&scene, 2, None, Vec::new());
        }
        pause.release();
        until(&mut rig, "the published frame to be drawn", || {
            presenter.drawn_generation() == Some(2)
        });
        // The capture arrives with the frame's completion, after the draw: wait for it, bounded, and no frame was captured before the
        // publication (asserted above), so the first capture is the one this test means.
        until(&mut rig, "the published frame to be captured", || {
            scene.probes.observer.captures() >= 1
        });
        let frame = scene
            .probes
            .observer
            .captured_frame()
            .expect("a captured frame");
        if replacement {
            assert_eq!(px(&frame, 56, 56), BLUE);
        } else {
            assert_eq!(px(&frame, 16, 16), CLEAR);
        }
        await_presented(&mut rig, &scene.probes.observer);
        assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    }
}

/// The gating revision committed **last**, behind older unrelated commits, with one adoption per boundary: bounded frame
/// boundaries adopt through the backlog (every unsuccessful retry's ticket is discarded), the first committed frame then
/// shows the image, and the thread idles. A separate half: with the gating upload genuinely pending, committing the others
/// leaves the frame-build counters still behind the idle handshake. Negative control: treating the commit as a one-shot
/// unblock strands the frame after the first unrelated adoption.
pub(crate) fn scene_compat_committed_behind_older_commits_is_adopted_in_bounded_boundaries() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    scene.driver().adopt_limit = 1;
    scene.driver().defer_commit.extend([1, 5, 6, 7]);
    for (key, color) in [(1, RED), (5, GREEN), (6, GREEN), (7, GREEN)] {
        offer(&scene, key, color);
    }
    publish(
        &scene,
        1,
        Some((1, rect(0, 0, 32, 32))),
        vec![
            scene_instance(5, rect(64, 0, 96, 32)),
            scene_instance(6, rect(96, 0, 128, 32)),
            scene_instance(7, rect(128, 0, 160, 32)),
        ],
    );
    let mut presenter = scene.start(&rig, limits_adopting(1), None, capturing);
    until(&mut rig, "the first attempt to be held", || {
        presenter.stats().gate_holds >= 1
    });
    for key in [1, 5, 6, 7] {
        prepared(&mut rig, &scene, key);
    }
    rig.pump_for(Duration::from_millis(200));
    let before = discarded(&scene);
    // The gating revision is committed last, in the same pass as the three older ones; its commit is the final wake.
    {
        let mut state = scene.driver();
        state.commit_now.extend([(5, 1), (6, 1), (7, 1), (1, 1)]);
    }
    presenter.texture_wake()();
    until(&mut rig, "the first committed frame", || {
        scene.probes.frames() >= 1
    });
    let frame = next_capture(&mut rig, &scene, 0);
    assert_eq!(
        px(&frame, 16, 16),
        RED,
        "the first committed frame shows the image"
    );
    assert_eq!(
        discarded(&scene) - before,
        3,
        "one discarded ticket per older adoption: 5, then 6, then 7, then the gating revision"
    );
    rig.pump_for(Duration::from_millis(300));
    let settled = (scene.tickets().len(), scene.probes.frames());
    rig.pump_for(Duration::from_millis(400));
    assert_eq!(
        (scene.tickets().len(), scene.probes.frames()),
        settled,
        "the thread idles"
    );
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);

    // Genuinely pending: the others commit, the gating image does not.
    let mut rig = Rig::open();
    let scene = Scene::new();
    scene.driver().adopt_limit = 1;
    scene.driver().defer_commit.extend([1, 5, 6]);
    for (key, color) in [(1, RED), (5, GREEN), (6, GREEN)] {
        offer(&scene, key, color);
    }
    publish(
        &scene,
        1,
        Some((1, rect(0, 0, 32, 32))),
        vec![
            scene_instance(5, rect(64, 0, 96, 32)),
            scene_instance(6, rect(96, 0, 128, 32)),
        ],
    );
    let mut presenter = scene.start(&rig, limits_adopting(1), None, capturing);
    until(&mut rig, "the first attempt to be held", || {
        presenter.stats().gate_holds >= 1
    });
    for key in [1, 5, 6] {
        prepared(&mut rig, &scene, key);
    }
    {
        let mut state = scene.driver();
        state.commit_now.extend([(5, 1), (6, 1)]);
    }
    presenter.texture_wake()();
    rig.pump_for(Duration::from_millis(300));
    let idle = (discarded(&scene), presenter.stats().gate_holds);
    rig.pump_for(Duration::from_millis(500));
    assert_eq!(
        (discarded(&scene), presenter.stats().gate_holds),
        idle,
        "behind the idle handshake the counters stop"
    );
    assert_eq!(scene.probes.frames(), 0);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// Frame quads whose textures are pending draw the checker at once; a frame is held back only when the compatibility image
/// does not resolve and none was drawn yet; with no compatibility quad (or one that places to nothing) nothing is ever held
/// back. Negative control: gating every unresolved instance would hold the first frame here.
pub(crate) fn scene_compat_never_gates_new_asynchronous_resources() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    scene.driver().defer_commit.push(5);
    offer(&scene, 5, GREEN);
    publish(&scene, 1, None, vec![scene_instance(5, rect(0, 0, 32, 32))]);
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    until(&mut rig, "the first frame", || scene.probes.frames() >= 1);
    let frame = next_capture(&mut rig, &scene, 0);
    assert_eq!(
        px(&frame, 4, 4),
        MAGENTA,
        "an unresolved frame quad is the checker"
    );
    assert_eq!(presenter.stats().gate_holds, 0);
    // A compatibility quad that places to nothing (its key is on the frame, no instance) holds nothing back.
    publish_clipped(&scene, 2, 9);
    until(&mut rig, "the clipped frame to be drawn", || {
        presenter.drawn_generation() == Some(2)
    });
    let frame = drawn_capture(&mut rig, &scene);
    assert_eq!(px(&frame, 4, 4), CLEAR);
    assert_eq!(presenter.stats().gate_holds, 0);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}
