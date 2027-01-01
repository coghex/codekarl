use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use ck_gpu_metal::{Gate, TextureTestHooks};

use super::{
    BLUE, CleanupResult, Duration, GREEN, MAGENTA, PresenterReport, RED, Rig, Scene, TOO_BIG,
    await_presented, capturing, commit, end, failures, limits, lock, next_capture, offer, prepared,
    publish, publish_clipped, px, rect, reports_until, scene_instance, until,
};

// ---------------------------------------------------------------------------------------------
// Failure
// ---------------------------------------------------------------------------------------------

/// A compatibility upload that fails as a resource error is the presenter's one `Failed` report (the existing lifecycle),
/// with no hang, while the driver still sees the ordinary `UploadFailed` (the service's status); a frame-quad upload that
/// fails does not touch the gate. Negative control: ignoring the failure leaves the gate waiting for ever.
pub(crate) fn scene_compat_upload_failure_is_one_failed_and_never_a_hang() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    offer(&scene, 1, RED);
    publish(&scene, 1, Some((1, rect(0, 0, 32, 32))), Vec::new());
    let hooks = TextureTestHooks {
        force_estimate_at: Some((1, TOO_BIG)),
        ..TextureTestHooks::default()
    };
    let mut presenter = scene.start(&rig, limits(), Some(hooks), capturing);
    let mut reports = Vec::new();
    assert!(
        reports_until(&mut rig, &presenter, &mut reports, 1),
        "no report"
    );
    rig.pump_for(Duration::from_millis(300));
    while let Some(report) = presenter.take_report() {
        reports.push(report);
    }
    assert_eq!(failures(&reports), 1, "exactly one Failed: {reports:?}");
    assert!(
        reports.iter().any(|report| matches!(report, PresenterReport::Failed { message } if message.contains("legacy quad"))),
        "{reports:?}"
    );
    assert_eq!(scene.probes.frames(), 0);
    {
        let state = scene.driver();
        assert!(
            state.upload_failed.iter().any(|(key, ..)| *key == 1),
            "the driver (so the service's status) still sees the failure"
        );
        assert_eq!(
            state.compat_failures_seen, 0,
            "no driver takes the presenter's observation"
        );
    }
    assert_eq!(presenter.stats().compat_upload_failures, 1);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);

    // A frame quad's failure does not touch the gate: no Failed, and the compatibility image still gets through.
    let mut rig = Rig::open();
    let scene = Scene::new();
    scene.driver().defer_commit.push(1);
    offer(&scene, 3, GREEN);
    offer(&scene, 1, RED);
    publish(
        &scene,
        1,
        Some((1, rect(0, 0, 32, 32))),
        vec![scene_instance(3, rect(64, 0, 96, 32))],
    );
    let hooks = TextureTestHooks {
        force_estimate_at: Some((1, TOO_BIG)),
        ..TextureTestHooks::default()
    };
    let mut presenter = scene.start(&rig, limits(), Some(hooks), capturing);
    until(&mut rig, "the first attempt to be held", || {
        presenter.stats().gate_holds >= 1
    });
    prepared(&mut rig, &scene, 1);
    rig.pump_for(Duration::from_millis(300));
    assert!(
        presenter.take_report().is_none(),
        "an unrelated failure is not the presenter's"
    );
    assert!(
        scene
            .driver()
            .upload_failed
            .iter()
            .any(|(key, ..)| *key == 3)
    );
    commit(&scene, &presenter, 1);
    until(&mut rig, "the first frame", || scene.probes.frames() >= 1);
    let frame = next_capture(&mut rig, &scene, 0);
    assert_eq!(px(&frame, 16, 16), RED);
    assert_eq!(
        px(&frame, 68, 4),
        MAGENTA,
        "the failed frame quad is the checker"
    );
    assert_eq!(presenter.stats().compat_upload_failures, 0);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// The presenter marks the compatibility key from the latest published frame before every pump, so a failure of it is the
/// presenter's one `Failed` whether or not a frame carrying the key was built yet, and also when the compatibility quad
/// places to nothing (the ledger's table of marked, unmarked, other and cleared keys is `verify_ledger_compat_hold`). The
/// frame carrying the key is wanted but held at the presenter's gate while the upload fails, so the failure is waiting
/// when its first pump runs. Then the compatibility cleared or replaced before a late failure: no `Failed`, only the
/// driver's `UploadFailed`. Negative control: marking the key only when a frame is built (not by the pump) finds no `Failed` in the first half.
#[expect(
    clippy::too_many_lines,
    reason = "the two halves of the classification share their setup"
)]
pub(crate) fn scene_compat_failure_is_classified_before_any_frame_was_built() {
    // The frame carrying the key is published before the presenter starts. Hold the image's own completion so its failed
    // upload stays unfinished independently of the checker's completion queue; the checker is then let through and the
    // first frame, now wanted, is held at the presenter's gate while the image's failure completes. The held frame's
    // boundary pass is the first pump to see the failure, with no frame source ever called.
    for clipped in [false, true] {
        let mut rig = Rig::open();
        let mut scene = Scene::new();
        let checker = Arc::new(AtomicI32::new(0));
        let image_completion = Arc::new(AtomicI32::new(0));
        scene.checker_hooks = Some(TextureTestHooks {
            completion_gate: Some(Arc::clone(&checker)),
            ..TextureTestHooks::default()
        });
        let gate = Arc::new(Gate::new());
        offer(&scene, 1, RED);
        if clipped {
            publish_clipped(&scene, 1, 1);
        } else {
            publish(&scene, 1, Some((1, rect(0, 0, 32, 32))), Vec::new());
        }
        let hooks = TextureTestHooks {
            force_estimate_at: Some((1, TOO_BIG)),
            completion_gate: Some(Arc::clone(&image_completion)),
            ..TextureTestHooks::default()
        };
        let mut presenter = scene.start(&rig, limits(), Some(hooks), |hooks| {
            hooks.capture_frames = true;
            hooks.gate = Some(Arc::clone(&gate));
        });
        presenter.texture_wake()();
        until(&mut rig, "the image to be offered", || {
            scene.driver().offers.is_empty()
        });
        rig.pump_for(Duration::from_millis(300));
        assert!(presenter.take_report().is_none());
        // The checker is let through: the first frame is wanted and held at the gate; the failure completes meanwhile.
        checker.store(1, Ordering::SeqCst);
        until(&mut rig, "the checker to be resident", || {
            presenter.stats().checker_resident
        });
        image_completion.store(1, Ordering::SeqCst);
        rig.pump_for(Duration::from_millis(400));
        assert!(
            presenter.take_report().is_none(),
            "nothing runs at the gate"
        );
        assert_eq!(scene.probes.observer.frame_steps(), 0);
        gate.open(1);
        let mut reports = Vec::new();
        assert!(
            reports_until(&mut rig, &presenter, &mut reports, 1),
            "clipped {clipped}: no report"
        );
        rig.pump_for(Duration::from_millis(200));
        while let Some(report) = presenter.take_report() {
            reports.push(report);
        }
        assert_eq!(failures(&reports), 1, "clipped {clipped}: {reports:?}");
        assert_eq!(presenter.stats().compat_upload_failures, 1);
        assert_eq!(
            scene.probes.observer.frame_steps(),
            0,
            "no frame was built: the failure was classified by the pump before any frame source call"
        );
        assert!(
            scene
                .driver()
                .upload_failed
                .iter()
                .any(|(key, ..)| *key == 1),
            "the driver still sees the ordinary failure"
        );
        await_presented(&mut rig, &scene.probes.observer);
        assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    }
    // Cleared, or replaced, before the late failure: no Failed; the status error remains.
    for replaced in [false, true] {
        let mut rig = Rig::open();
        let scene = Scene::new();
        let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        offer(&scene, 1, RED);
        offer(&scene, 2, BLUE);
        publish(&scene, 1, Some((1, rect(0, 0, 32, 32))), Vec::new());
        let hooks = TextureTestHooks {
            block_worker: Some(Arc::clone(&gate)),
            force_estimate_at: Some((1, TOO_BIG)),
            ..TextureTestHooks::default()
        };
        let mut presenter = scene.start(&rig, limits(), Some(hooks), capturing);
        until(&mut rig, "the first attempt to be held", || {
            presenter.stats().gate_holds >= 1
        });
        // The compatibility changes before the failure can arrive.
        if replaced {
            publish(&scene, 2, Some((2, rect(0, 0, 32, 32))), Vec::new());
        } else {
            publish(&scene, 2, None, Vec::new());
        }
        until(&mut rig, "the frame after the change", || {
            presenter.drawn_generation() == Some(2) || replaced
        });
        *lock(&gate.0) = true;
        gate.1.notify_all();
        until(&mut rig, "the late failure to reach the driver", || {
            scene
                .driver()
                .upload_failed
                .iter()
                .any(|(key, ..)| *key == 1)
        });
        rig.pump_for(Duration::from_millis(300));
        let mut reports = Vec::new();
        while let Some(report) = presenter.take_report() {
            reports.push(report);
        }
        assert_eq!(
            failures(&reports),
            0,
            "replaced {replaced}: a key no longer marked is only an ordinary UploadFailed: {reports:?}"
        );
        assert_eq!(presenter.stats().compat_upload_failures, 0);
        await_presented(&mut rig, &scene.probes.observer);
        assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    }
}
