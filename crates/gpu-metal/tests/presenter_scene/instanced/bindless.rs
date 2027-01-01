use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use ck_gpu_metal::TextureTestHooks;

use super::{
    BLACK, BLUE, CleanupResult, Duration, GREEN, MAGENTA, PresenterReport, RED, Rig, Scene, WHITE,
    await_presented, captured, captured_at, capturing, end, instance, limits, offer, publish, px,
    rect, reports_until, until,
};

// ---------------------------------------------------------------------------------------------
// Drawing through the bindless table (CK-128)
// ---------------------------------------------------------------------------------------------

/// A scene whose presenter has the bindless path: a table of `slots` entries covering `textures` logical textures and `extra`
/// extra revisions (and the checker's slot 0).
fn bindless_scene(slots: u32, textures: u32, extra: u32) -> Scene {
    let mut scene = Scene::new();
    scene.bindless_limits = Some(ck_gpu_metal::BindlessLimits {
        texture_slots: slots,
        max_textures: textures,
        max_extra_revisions: extra,
    });
    scene
}

/// A bindless scene frame is one draw whatever its textures: seven instances of three images and an unresolved key alternate
/// in one run (one draw, the table bound once), each shows its own image (the pixels the presenter really drew, captured), the
/// unresolved one the checker, and **no revision is pinned** (the frame's counters and the ledger's live pins stay zero): the
/// table epoch alone holds them. Negative control: a path that bound a texture per batch would count seven draws and pins;
/// one that wrote another instance's slot would show another colour.
pub(crate) fn scene_bindless_draws_one_run_and_pins_no_revision() {
    let mut rig = Rig::open();
    let generations = Arc::new(Mutex::new(Vec::new()));
    let scene = bindless_scene(32, 8, 8);
    offer(&scene, 1, 1, RED);
    offer(&scene, 2, 1, GREEN);
    offer(&scene, 3, 1, BLUE);
    let mut presenter = scene.start(&rig, limits(), None, |hooks| {
        capturing(hooks);
        hooks.generation_log = Some(Arc::clone(&generations));
    });
    presenter.texture_wake()();
    until(&mut rig, "all three adopted", || {
        scene.driver().adopted.iter().map(Vec::len).sum::<usize>() >= 3
    });
    let keys = [1, 2, 3, 9, 1, 2, 3];
    publish(
        &scene,
        10,
        None,
        keys.iter()
            .zip(0_i32..)
            .map(|(&key, cell)| instance(key, rect(cell * 8, 0, cell * 8 + 8, 8)))
            .collect(),
    );
    until(&mut rig, "the frame", || {
        presenter.drawn_generation() == Some(10)
    });
    until(&mut rig, "generation 10 frame hook", || {
        generations.lock().expect("generation log").contains(&10)
    });
    let stats = presenter.stats();
    assert_eq!(
        (
            stats.last.instances,
            stats.last.batches,
            stats.last.texture_binds,
            stats.last.resolved,
            stats.last.checker,
            stats.last.pinned,
            stats.last.slot_skipped
        ),
        (7, 1, 1, 6, 1, 0, 0),
        "{stats:?}"
    );
    assert_eq!(stats.bindless_slots, 32);
    assert_eq!(
        scene.driver().max_live_pins,
        0,
        "no revision was pinned by any frame"
    );
    // The capture of the frame just drawn is the latest once every committed frame's capture has completed.
    let committed = i64::try_from(scene.probes.frames()).expect("small");
    let frame = captured(&mut rig, &scene, committed);
    for (cell, key) in (0_u32..).zip(keys) {
        let seen = px(&frame, cell * 8 + 4, 4);
        match key {
            1 => assert_eq!(seen, RED, "cell {cell}"),
            2 => assert_eq!(seen, GREEN, "cell {cell}"),
            3 => assert_eq!(seen, BLUE, "cell {cell}"),
            _ => assert!(
                seen == MAGENTA || seen == BLACK,
                "the checker at cell {cell}: {seen:?}"
            ),
        }
    }
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// **The epoch pin alone** (design review 1, Claude finding 4): while one identified frame is outstanding (its completion held),
/// **every texture it drew is replaced** (a new revision of each key is prepared, committed and adopted, so each old revision
/// retires) and none of the old native textures is released before that frame's token is done; the frame's own pixels (its capture)
/// are the OLD textures'; no per-revision pin was ever taken; once the completion arrives the old textures are released and the
/// next frame shows the replacements. Each step waits for the observed transition of the driver or the ledger (the replacements
/// prepared, adopted, the old revisions retired, then a counted number of further passes), never for elapsed time. Negative control
/// (the mutation probe): a frame that did not pin its table epoch lets the version be sanitised and the old textures released while
/// the frame is outstanding.
#[expect(
    clippy::too_many_lines,
    reason = "one ordered scenario: the held frame, the replacements, the observed transitions and the release read best together"
)]
pub(crate) fn scene_bindless_epoch_pin_alone_keeps_replaced_textures_until_the_frame_completes() {
    let mut rig = Rig::open();
    let generations = Arc::new(Mutex::new(Vec::new()));
    let scene = bindless_scene(32, 8, 8);
    offer(&scene, 1, 1, RED);
    offer(&scene, 2, 1, GREEN);
    // Frames complete normally until the test closes the gate (a closed gate holds the completion of the frame committed
    // next: the ordering under test is established by the state observed, not by elapsed time).
    let gate = Arc::new(AtomicI32::new(1));
    let mut presenter = {
        let gate = Arc::clone(&gate);
        let generations_for_hooks = Arc::clone(&generations);
        scene.start(&rig, limits(), None, move |hooks| {
            hooks.frame_completion_gate = Some(gate);
            hooks.generation_log = Some(Arc::clone(&generations_for_hooks));
            hooks.capture_frames = true;
        })
    };
    presenter.texture_wake()();
    until(&mut rig, "both adopted", || {
        scene.driver().adopted.iter().map(Vec::len).sum::<usize>() >= 2
    });
    let cells = vec![
        instance(1, rect(0, 0, 8, 8)),
        instance(2, rect(8, 0, 16, 8)),
    ];
    publish(&scene, 10, None, cells.clone());
    until(&mut rig, "the first scene frame", || {
        presenter.drawn_generation() == Some(10)
    });
    until(&mut rig, "generation 10 frame hook", || {
        generations.lock().expect("generation log").contains(&10)
    });
    // Its completion arrived (the gate was open): nothing is in flight now.
    let drawn = scene.probes.frames();
    until(&mut rig, "its completion", || {
        scene.probes.observer.completion_handlers_run() >= i64::try_from(drawn).expect("small")
    });
    // The replacements are prepared BEFORE the frame is held (a held completion handler blocks the queue's later handlers, the
    // uploads' included), but their verdict is withheld (`defer_commit`), so nothing is adopted yet.
    let alive = scene.context.native_live_objects().textures;
    scene.driver().defer_commit.extend([1, 2]);
    offer(&scene, 1, 2, BLUE);
    offer(&scene, 2, 2, WHITE);
    until(&mut rig, "both replacements prepared", || {
        presenter.texture_wake()();
        let state = scene.driver();
        state.prepared.contains(&(1, 2)) && state.prepared.contains(&(2, 2))
    });
    assert_eq!(
        scene.context.native_live_objects().textures,
        alive + 2,
        "the old two and the two replacements exist"
    );
    // The identified frame: committed with its completion held. It is the `held`-th committed frame (0-based `held - 1`).
    gate.store(0, Ordering::SeqCst);
    publish(&scene, 11, None, cells.clone());
    until(&mut rig, "the held frame", || {
        presenter.drawn_generation() == Some(11)
    });
    until(&mut rig, "generation 11 frame hook", || {
        generations.lock().expect("generation log").contains(&11)
    });
    let held = scene.probes.frames();
    assert_eq!(
        presenter.stats().last.pinned,
        0,
        "no revision pin: the epoch alone"
    );
    // Replace every texture it drew: the service's verdict arrives for both replacements (the late `commit_now`), and they are
    // adopted at a frame boundary, which retires the old revision of each key.
    scene.driver().commit_now.extend([(1, 2), (2, 2)]);
    presenter.texture_wake()();
    // A newer frame asks for a boundary while the held frame is still outstanding: the boundary pass adopts both (the frame
    // itself finds the buffer busy and waits for the completion).
    publish(&scene, 12, None, cells);
    until(&mut rig, "both replacements adopted", || {
        presenter.texture_wake()();
        let state = scene.driver();
        let adopted: Vec<(u32, u64)> = state.adopted.iter().flatten().copied().collect();
        adopted.contains(&(1, 2)) && adopted.contains(&(2, 2))
    });
    until(&mut rig, "both old revisions retired in the ledger", || {
        presenter.texture_wake()();
        scene
            .driver()
            .stats
            .as_ref()
            .is_some_and(|stats| stats.retired >= 2)
    });
    // Release was due on every pass since; three further passes by the driver's own count (not a duration) have looked at it.
    let passes = scene.passes();
    until(&mut rig, "three more passes", || {
        presenter.texture_wake()();
        scene.passes() >= passes + 3
    });
    assert_eq!(
        scene.probes.frames(),
        held,
        "the outstanding frame is still the last committed one"
    );
    assert_eq!(
        scene.context.native_live_objects().textures,
        alive + 2,
        "the two replacements exist beside the old two: no old texture the in-flight frame can sample was released"
    );
    assert_eq!(
        scene.driver().max_live_pins,
        0,
        "no revision was ever pinned"
    );
    // The completion arrives: the old textures are released, and the frame's own pixels are the old textures'.
    gate.store(1, Ordering::SeqCst);
    let frame = captured_at(
        &mut rig,
        &scene,
        u64::from(u32::try_from(held).expect("small")) - 1,
    );
    assert_eq!(
        px(&frame, 4, 4),
        RED,
        "the held frame shows the old first texture"
    );
    assert_eq!(
        px(&frame, 12, 4),
        GREEN,
        "the held frame shows the old second texture"
    );
    until(
        &mut rig,
        "the old textures released after the completion",
        || {
            presenter.texture_wake()();
            scene.context.native_live_objects().textures == alive
        },
    );
    // The next frame (the newer generation, drawn once the buffer is free) shows the replacements.
    until(&mut rig, "the replacements drawn", || {
        presenter.drawn_generation() == Some(12)
    });
    let next = captured_at(
        &mut rig,
        &scene,
        u64::from(u32::try_from(held).expect("small")),
    );
    assert_eq!(px(&next, 4, 4), BLUE);
    assert_eq!(px(&next, 12, 4), WHITE);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// A refused capability gate is the presenter's one `Failed` report with the gate's diagnostic, **no fallback drawing** and a
/// proven end: with the device forced to report Tier 1 argument buffers, the report names the missing feature and both values
/// ("argumentBuffersSupport requested Tier 2, available Tier 1"), and no frame is committed even though a scene is published.
/// Negative control: falling back to the ordinary path would commit a frame.
pub(crate) fn scene_bindless_gate_refusal_is_one_failed_report_and_no_fallback() {
    let mut rig = Rig::open();
    let mut scene = bindless_scene(32, 8, 8);
    scene.checker_hooks = Some(TextureTestHooks {
        force_bindless_tier1: true,
        ..TextureTestHooks::default()
    });
    publish(&scene, 1, None, vec![instance(5, rect(0, 0, 64, 64))]);
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    let mut reports = Vec::new();
    assert!(
        reports_until(&mut rig, &presenter, &mut reports, 1),
        "no report"
    );
    rig.pump_for(Duration::from_millis(300));
    while let Some(report) = presenter.take_report() {
        reports.push(report);
    }
    let failures: Vec<&PresenterReport> = reports
        .iter()
        .filter(|report| matches!(report, PresenterReport::Failed { .. }))
        .collect();
    assert_eq!(failures.len(), 1, "exactly one Failed report: {reports:?}");
    let PresenterReport::Failed {
        message: reason, ..
    } = failures[0]
    else {
        unreachable!("filtered");
    };
    assert!(
        reason.contains("bindless capability gate")
            && reason.contains("argumentBuffersSupport requested Tier 2")
            && reason.contains("available Tier 1"),
        "the gate's diagnostic names the feature and both values: {reason}"
    );
    assert!(
        !reports.contains(&PresenterReport::FirstFrameQueued),
        "{reports:?}"
    );
    assert_eq!(scene.probes.frames(), 0, "no fallback drawing");
    assert_eq!(scene.probes.observer.captures(), 0);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// The setting's propagation, off screen of the application: a presenter built with `texture_slots` 17 (with `max_textures` 8
/// and `max_extra_revisions` 8, the rule's exact minimum) allocates tables of exactly that many entries (the snapshot's
/// `bindless_slots`, and the two tables' measured bytes cover 17 entries of 8 bytes each, no more than their page
/// alignment adds); a presenter with 4,096 slots shows 4,096 and strictly more bytes. No case counts a logical or byte-budget
/// refusal as native exhaustion. Negative control: a hard-coded default would show the same count for both.
pub(crate) fn scene_bindless_slot_count_is_the_configured_one() {
    let mut measured = Vec::new();
    for (slots, textures, extra) in [(17_u32, 8_u32, 8_u32), (4096, 8, 8)] {
        let mut rig = Rig::open();
        let scene = bindless_scene(slots, textures, extra);
        let mut presenter = scene.start(&rig, limits(), None, capturing);
        until(&mut rig, "the checker resident", || {
            presenter.stats().checker_resident
        });
        let stats = presenter.stats();
        assert_eq!(stats.bindless_slots, slots, "{stats:?}");
        let entries = u64::from(slots);
        assert!(
            stats.bindless_table_bytes >= entries * 16,
            "both tables hold {slots} entries of 8 bytes: {} bytes",
            stats.bindless_table_bytes
        );
        assert!(
            stats.bindless_table_bytes <= entries * 16 + 2 * 16384,
            "no more than the page alignment adds: {} bytes",
            stats.bindless_table_bytes
        );
        measured.push(stats.bindless_table_bytes);
        // The checker resident does not mean the first frame is presented: stopping on top of that presentation made this case
        // end `Unproven` when the display answered late (CK-173).
        until(&mut rig, "the first frame", || scene.probes.frames() >= 1);
        await_presented(&mut rig, &scene.probes.observer);
        assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    }
    assert!(measured[1] > measured[0], "{measured:?}");
}
