use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use ck_gpu_metal::{Boundary, TextureTestHooks};

use super::{
    BLACK, CleanupResult, Duration, MAGENTA, PresenterReport, Rig, Scene, await_presented,
    captured, capturing, end, instance, limits, lock, publish, px, rect, reports_until, until,
};

// ---------------------------------------------------------------------------------------------
// The checker's startup contract
// ---------------------------------------------------------------------------------------------

/// A bindless scene keeps the checker resident before its first frame and removes it before releasing the texture.
/// Negative control: making the frame eligible before the checker membership commit leaves no first-frame member;
/// releasing the checker before removal reverses the native lifecycle order marks.
pub(crate) fn scene_bindless_checker_residency_lifecycle() {
    let mut rig = Rig::open();
    let mut scene = Scene::new();
    scene.bindless_limits = Some(ck_gpu_metal::BindlessLimits {
        texture_slots: 4,
        max_textures: 2,
        max_extra_revisions: 1,
    });
    let gate = Arc::new(AtomicI32::new(0));
    scene.checker_hooks = Some(TextureTestHooks {
        completion_gate: Some(Arc::clone(&gate)),
        ..TextureTestHooks::default()
    });
    let baseline = scene.context.native_live_objects();
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    rig.pump_for(Duration::from_millis(500));
    let pending = scene.context.native_live_objects();
    assert_eq!(
        scene.probes.frames(),
        0,
        "no frame while checker upload is held"
    );
    assert_eq!(pending.residency_sets, baseline.residency_sets + 1);
    assert_eq!(pending.residency_members, baseline.residency_members + 2);

    gate.store(1, Ordering::SeqCst);
    until(&mut rig, "the first bindless frame", || {
        scene.probes.frames() >= 1
    });
    assert!(presenter.stats().checker_resident);
    assert!(presenter.stats().residency_set_bytes > 0);
    assert!(presenter.stats().bindless_table_bytes >= 2 * 4 * 8);
    let resident = scene.context.native_live_objects();
    assert_eq!(resident.residency_members, baseline.residency_members + 3);

    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    let ended = scene.context.native_live_objects();
    assert_eq!(ended.residency_members, baseline.residency_members);
    assert_eq!(ended.residency_sets, baseline.residency_sets);
    assert!(ended.last_residency_remove_order > baseline.last_residency_remove_order);
    assert!(ended.last_texture_release_order > ended.last_residency_remove_order);
}

/// The window is open and the presenter started, yet **no frame is committed until the checker is resident**: while its
/// upload is held, no frame step is even attempted (the render thread waits on its condition), no report is made; its
/// completion alone, with no other redraw, runs the first frame, and that frame shows the checker for the published
/// unresolved quads. Negative control: letting a clear-only frame through shows a first frame with no checker (the frame
/// count moves while the upload is held).
pub(crate) fn scene_checker_gates_the_first_frame() {
    let mut rig = Rig::open();
    let mut scene = Scene::new();
    scene.bindless_limits = Some(ck_gpu_metal::BindlessLimits {
        texture_slots: 4,
        max_textures: 2,
        max_extra_revisions: 1,
    });
    let gate = Arc::new(AtomicI32::new(0));
    scene.checker_hooks = Some(TextureTestHooks {
        completion_gate: Some(Arc::clone(&gate)),
        ..TextureTestHooks::default()
    });
    let native_baseline = scene.context.native_live_objects();
    // Published before the presenter starts: it is in the first frame.
    publish(
        &scene,
        3,
        None,
        vec![
            instance(5, rect(0, 0, 64, 64)),
            instance(6, rect(64, 0, 128, 64)),
        ],
    );
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    rig.pump_for(Duration::from_millis(500));
    assert_eq!(
        scene.probes.frames(),
        0,
        "no frame while the checker is pending"
    );
    assert_eq!(
        scene.probes.observer.frame_steps(),
        0,
        "not even a frame step was attempted"
    );
    assert_eq!(scene.probes.observer.committed(), 0);
    assert_eq!(presenter.drawn_generation(), None);
    assert!(presenter.take_report().is_none(), "no FirstFrameQueued yet");
    assert!(!presenter.stats().checker_resident);
    assert_eq!(scene.probes.observer.captures(), 0);
    assert_eq!(
        scene.context.native_live_objects().residency_members,
        native_baseline.residency_members + 2
    );
    // The checker's completion alone: nothing else asks for a frame.
    gate.store(1, Ordering::SeqCst);
    until(&mut rig, "the first frame", || scene.probes.frames() >= 1);
    assert_eq!(
        scene.context.native_live_objects().residency_members,
        native_baseline.residency_members + 3,
        "the checker membership was committed before the first frame became eligible",
    );
    assert_eq!(
        presenter.take_report(),
        Some(PresenterReport::FirstFrameQueued)
    );
    let stats = presenter.stats();
    assert!(stats.checker_resident);
    assert_eq!(
        (
            stats.last.instances,
            stats.last.checker,
            stats.last.resolved
        ),
        (2, 2, 0),
        "the first committed frame is the first scene-bearing frame, with checker instances"
    );
    assert_eq!(presenter.drawn_generation(), Some(3));
    let frame = captured(&mut rig, &scene, 1);
    let (width, height) = rig.pixels;
    assert_eq!((frame.width, frame.height), (width, height));
    // Two 64 x 64 checkers side by side: cells of 8 pixels, the top-left cell magenta.
    assert_eq!(px(&frame, 4, 4), MAGENTA);
    assert_eq!(px(&frame, 12, 4), BLACK);
    assert_eq!(px(&frame, 4, 12), BLACK);
    assert_eq!(px(&frame, 12, 12), MAGENTA);
    assert_eq!(px(&frame, 64 + 4, 4), MAGENTA);
    assert_eq!(px(&frame, 64 + 12, 4), BLACK);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// A checker upload that fails - at its creation, its commit, or by a completion error - is one `Failed` report, nothing
/// drawn, and a proven end; it can never leave the first frame waiting for ever. Negative control: ignoring a failed
/// upload leaves the first frame waiting (no report is made) and the case times out.
pub(crate) fn scene_checker_upload_failure() {
    type Injection = fn(&mut TextureTestHooks);
    let cases: [(&str, Injection); 4] = [
        ("a completion error", |hooks| hooks.error_completion = true),
        ("a refused commit", |hooks| hooks.fail_commit = true),
        ("no texture", |hooks| {
            hooks.fail_texture_allocation_at = Some(1);
        }),
        ("no staging buffer", |hooks| hooks.nil_staging = true),
    ];
    for (what, inject) in cases {
        let mut rig = Rig::open();
        let mut scene = Scene::new();
        let mut hooks = TextureTestHooks::default();
        inject(&mut hooks);
        scene.checker_hooks = Some(hooks);
        publish(&scene, 1, None, vec![instance(5, rect(0, 0, 64, 64))]);
        let mut presenter = scene.start(&rig, limits(), None, capturing);
        let mut reports = Vec::new();
        assert!(
            reports_until(&mut rig, &presenter, &mut reports, 1),
            "{what}: no report"
        );
        rig.pump_for(Duration::from_millis(300));
        while let Some(report) = presenter.take_report() {
            reports.push(report);
        }
        let failures = reports
            .iter()
            .filter(|report| matches!(report, PresenterReport::Failed { .. }))
            .count();
        assert_eq!(
            failures, 1,
            "{what}: exactly one Failed report: {reports:?}"
        );
        assert!(
            !reports.contains(&PresenterReport::FirstFrameQueued),
            "{what}: {reports:?}"
        );
        assert_eq!(scene.probes.frames(), 0, "{what}: nothing is drawn");
        assert_eq!(scene.probes.observer.committed(), 0, "{what}");
        await_presented(&mut rig, &scene.probes.observer);
        assert_eq!(
            end(&mut rig, &mut presenter),
            CleanupResult::Proven,
            "{what}"
        );
    }
}

/// A stop while the checker is uploading ends through the combined proof: with the completion released once the teardown
/// has begun it is `Proven`, and with it held past the budget everything is retained (`Unproven`, naming the checker's
/// upload), and in neither case was a frame committed. Negative control: a teardown that ignores the checker's token
/// ends while the completion is still held (the first half's `poll_end` check) and releases the staging buffer and
/// texture under a pending blit (the second half).
pub(crate) fn scene_checker_stop_while_uploading() {
    // The completion is held until the teardown has begun, then released: `Proven`, and no frame was ever committed.
    {
        let mut rig = Rig::open();
        let mut scene = Scene::new();
        let gate = Arc::new(AtomicI32::new(0));
        scene.checker_hooks = Some(TextureTestHooks {
            completion_gate: Some(Arc::clone(&gate)),
            ..TextureTestHooks::default()
        });
        let mut presenter = scene.start(&rig, limits(), None, |hooks| {
            hooks.stop_budget = Some(Duration::from_secs(20));
        });
        presenter.request_stop();
        // The phase under test: the teardown is under way (the driver's last pass ran) with the completion still held.
        until(&mut rig, "the teardown's last pass", || {
            scene.count(Boundary::Ending) >= 1
        });
        // A teardown that ignored the held token would have ended by now (the negative control).
        rig.pump_for(Duration::from_millis(150));
        assert_eq!(
            presenter.poll_end(Duration::ZERO),
            None,
            "the proof must wait for the checker's completion"
        );
        gate.store(1, Ordering::SeqCst);
        assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
        assert_eq!(scene.probes.frames(), 0);
        assert_eq!(scene.probes.observer.committed(), 0);
        assert_eq!(
            *lock(&scene.releases),
            ["store_and_ledger", "presenter", "context"]
        );
    }
    // Held past the budget: retained, never released under a pending blit.
    {
        let mut rig = Rig::open();
        rig.keep_alive = true;
        let mut scene = Scene::new();
        let gate = Arc::new(AtomicI32::new(0));
        scene.checker_hooks = Some(TextureTestHooks {
            completion_gate: Some(Arc::clone(&gate)),
            ..TextureTestHooks::default()
        });
        let mut presenter = scene.start(&rig, limits(), None, |hooks| {
            hooks.stop_budget = Some(Duration::from_millis(300));
        });
        presenter.request_stop();
        let result = end(&mut rig, &mut presenter);
        let CleanupResult::Unproven { reason } = result else {
            panic!("a held checker upload cannot be proven: {result:?}");
        };
        assert!(reason.contains("checker"), "{reason}");
        assert_eq!(scene.probes.frames(), 0);
        assert!(lock(&scene.releases).is_empty(), "nothing was released");
        gate.store(1, Ordering::SeqCst);
    }
}

/// The checker is charged once to the presenter's baseline - reported in `stats()` - and never to the store's texture
/// bytes, staging leases, prepared window or any ledger charge; the instance buffer's charge is its measured allocation.
/// Negative control: charging the checker through the ledger puts bytes into `texture_bytes_measured` and fails.
pub(crate) fn scene_checker_is_a_baseline_charge() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    publish(&scene, 1, None, vec![instance(1, rect(0, 0, 8, 8))]);
    let mut presenter = scene.start(&rig, limits(), None, |_| {});
    until(&mut rig, "the first frame", || scene.probes.frames() >= 1);
    // A second frame so that a boundary pass has looked at the counters with the checker resident.
    publish(&scene, 2, None, vec![instance(1, rect(0, 0, 8, 8))]);
    until(&mut rig, "the second frame", || scene.probes.frames() >= 2);
    let stats = presenter.stats();
    assert!(stats.checker_resident);
    assert!(stats.checker_texture_bytes >= 64 * 64 * 4, "{stats:?}");
    assert!(stats.checker_staging_bytes >= 64 * 64 * 4, "{stats:?}");
    let ledger = scene
        .driver()
        .stats
        .clone()
        .expect("the driver saw the ledger");
    assert_eq!(ledger.upload.texture_bytes_reserved, 0);
    assert_eq!(ledger.upload.texture_bytes_measured, 0);
    assert_eq!(ledger.upload.live_textures, 0);
    assert_eq!(ledger.upload.staging_bytes, 0);
    assert_eq!(ledger.upload.prepared_images, 0);
    assert_eq!(ledger.upload.batches_submitted, 0);
    assert_eq!(ledger.baseline_charges, 0);
    assert_eq!(ledger.extra_revisions, 0);
    // The instance buffer holds 1,024 scene instances, 1,024 top-layer instances and one compatibility instance.
    // Its charge is the measured allocation, which holds at least that logical product.
    // The 48-byte record keeps its original stride; tint occupies one former padding word.
    assert_eq!(stats.instance_buffer_bytes, (1024 + 1024 + 1) * 48);
    assert!(
        stats.instance_buffer_allocated >= stats.instance_buffer_bytes,
        "{stats:?}"
    );
    assert_eq!(stats.binding_geometry_bytes, 128 * 1024 * 1024);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}
