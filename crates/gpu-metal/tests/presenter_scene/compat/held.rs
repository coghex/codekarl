use super::{
    BLUE, CLEAR, CleanupResult, Duration, GREEN, MAGENTA, RED, Rig, Scene, await_presented,
    capturing, commit, drawn_capture, end, limits, next_capture, offer, prepared, publish,
    publish_clipped, px, rect, scene_instance, show, until,
};

// ---------------------------------------------------------------------------------------------
// The held image
// ---------------------------------------------------------------------------------------------

/// After the first image is shown, a replacement whose image is pending: frames keep showing the old image at the old
/// rectangle, frame quads moved meanwhile are drawn at their new places, the old key's retirement waits for the hold, and
/// once the replacement resolves the next frame shows it at the new rectangle and the old key's `KeyRetired` comes.
/// Negative control: without the hold, the old key's retirement releases the image and a frame draws the checker or nothing.
#[expect(
    clippy::too_many_lines,
    reason = "one replacement's whole life is asserted in order"
)]
pub(crate) fn scene_compat_keeps_the_old_image_while_a_replacement_is_pending() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    scene.driver().defer_commit.push(2);
    offer(&scene, 1, RED);
    offer(&scene, 3, GREEN);
    offer(&scene, 2, BLUE);
    publish(
        &scene,
        1,
        Some((1, rect(0, 0, 32, 32))),
        vec![scene_instance(3, rect(96, 0, 128, 32))],
    );
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    // Both images adopted (the first frames may still show the frame quad as the checker), then a frame that shows them.
    until(&mut rig, "both images adopted", || {
        let adopted: Vec<(u32, u64)> = scene.driver().adopted.iter().flatten().copied().collect();
        adopted.contains(&(1, 1)) && adopted.contains(&(3, 1))
    });
    let frame = show(
        &mut rig,
        &scene,
        &presenter,
        10,
        Some((1, rect(0, 0, 32, 32))),
        vec![scene_instance(3, rect(96, 0, 128, 32))],
    );
    assert_eq!((px(&frame, 16, 16), px(&frame, 112, 16)), (RED, GREEN));
    prepared(&mut rig, &scene, 2);
    // The replacement is published with a new rectangle while its image is pending; the frame quad moves.
    let frame = show(
        &mut rig,
        &scene,
        &presenter,
        11,
        Some((2, rect(40, 40, 72, 72))),
        vec![scene_instance(3, rect(128, 0, 160, 32))],
    );
    assert_eq!(
        px(&frame, 16, 16),
        RED,
        "the old image stays, at the old rectangle"
    );
    assert_eq!(
        px(&frame, 56, 56),
        CLEAR,
        "nothing at the new rectangle yet"
    );
    assert_eq!(
        px(&frame, 144, 16),
        GREEN,
        "the frame quad is drawn at its new place"
    );
    assert_eq!(px(&frame, 112, 16), CLEAR);
    let stats = presenter.stats();
    assert!(stats.held_compat_frames >= 1, "{stats:?}");
    assert_ne!(stats.held_compat_revision, 0, "{stats:?}");
    // The writer retires the old key (CK-118): the hold keeps it, and its `KeyRetired` waits.
    scene.driver().retire.push(1);
    presenter.texture_wake()();
    let frame = show(
        &mut rig,
        &scene,
        &presenter,
        12,
        Some((2, rect(40, 40, 72, 72))),
        vec![scene_instance(3, rect(128, 0, 160, 32))],
    );
    rig.pump_for(Duration::from_millis(300));
    assert_eq!(
        px(&frame, 16, 16),
        RED,
        "the retired key's image is still drawn"
    );
    assert!(
        !scene.driver().retired.contains(&1),
        "the old key is not reported retired while it is held"
    );
    // The replacement resolves.
    commit(&scene, &presenter, 2);
    // Frames are asked for until one shows the replacement (the commit makes one wanted by itself; this only bounds the wait).
    let mut generation = 13_u64;
    let mut replacement = None;
    until(&mut rig, "the replacement to be drawn", || {
        publish(
            &scene,
            generation,
            Some((2, rect(40, 40, 72, 72))),
            vec![scene_instance(3, rect(128, 0, 160, 32))],
        );
        generation += 1;
        if let Some(frame) = scene.probes.observer.captured_frame()
            && px(&frame, 56, 56) == BLUE
        {
            replacement = Some(frame);
            return true;
        }
        false
    });
    let frame = replacement.expect("the bounded wait observed the replacement");
    assert_eq!(
        px(&frame, 56, 56),
        BLUE,
        "the new image at the new rectangle"
    );
    assert_eq!(px(&frame, 16, 16), CLEAR, "the old image is gone");
    until(&mut rig, "the old key's retirement", || {
        scene.driver().retired.contains(&1)
    });
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// No rollback: A drawn, B published (pending) and then drawn, C published pending: every later frame draws B until C
/// resolves, never A; replacements published while nothing resolves leave the renderer with the newest image it drew; the
/// hold moves to each newer image drawn and at most one old revision is held. Negative control: a presenter that picked the
/// "previous" image from the published frame could fall back to A.
pub(crate) fn scene_compat_never_goes_back_to_an_older_image() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    scene.driver().defer_commit.extend([2, 3, 4, 5]);
    for (key, color) in [(1, RED), (2, GREEN), (3, BLUE), (4, MAGENTA), (5, MAGENTA)] {
        offer(&scene, key, color);
    }
    let at = rect(0, 0, 32, 32);
    publish(&scene, 1, Some((1, at)), Vec::new());
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    until(&mut rig, "the first frame", || scene.probes.frames() >= 1);
    assert_eq!(px(&next_capture(&mut rig, &scene, 0), 16, 16), RED);
    for key in [2, 3, 4, 5] {
        prepared(&mut rig, &scene, key);
    }
    let first_hold = presenter.stats().held_compat_revision;
    assert_ne!(first_hold, 0);
    // B published, pending: A stays. Then B resolves and is drawn: from now on B is what is kept.
    let frame = show(&mut rig, &scene, &presenter, 2, Some((2, at)), Vec::new());
    assert_eq!(px(&frame, 16, 16), RED);
    commit(&scene, &presenter, 2);
    let mut generation = 20_u64;
    let mut green = None;
    until(&mut rig, "B to be drawn", || {
        publish(&scene, generation, Some((2, at)), Vec::new());
        generation += 1;
        if let Some(frame) = scene.probes.observer.captured_frame()
            && px(&frame, 16, 16) == GREEN
        {
            green = Some(frame);
            return true;
        }
        false
    });
    let green = green.expect("the bounded wait observed B");
    assert_eq!(px(&green, 16, 16), GREEN);
    // C, then D and E, published while nothing resolves: B (the newest drawn) stays, never A.
    for (generation, key) in [(200, 3), (201, 4), (202, 5)] {
        let frame = show(
            &mut rig,
            &scene,
            &presenter,
            generation,
            Some((key, at)),
            Vec::new(),
        );
        assert_eq!(
            px(&frame, 16, 16),
            GREEN,
            "generation {generation} draws B, never A"
        );
    }
    rig.pump_for(Duration::from_millis(200));
    assert_eq!(
        px(
            &scene.probes.observer.captured_frame().expect("a frame"),
            16,
            16
        ),
        GREEN
    );
    // At most one old revision is held: A was released when B was drawn.
    scene.driver().retire.push(1);
    presenter.texture_wake()();
    until(&mut rig, "A's retirement (its hold moved on to B)", || {
        scene.driver().retired.contains(&1)
    });
    assert_ne!(presenter.stats().held_compat_revision, 0);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// A `clear_compat` (a frame with no compatibility quad) during a pending replacement removes the compatibility quad from
/// the next frame and releases the hold. Negative control: keeping the hold keeps the old key from ever being reported
/// retired.
pub(crate) fn scene_compat_clear_releases_the_hold() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    scene.driver().defer_commit.push(2);
    offer(&scene, 1, RED);
    offer(&scene, 2, BLUE);
    let at = rect(0, 0, 32, 32);
    publish(&scene, 1, Some((1, at)), Vec::new());
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    until(&mut rig, "the first frame", || scene.probes.frames() >= 1);
    prepared(&mut rig, &scene, 2);
    let frame = show(&mut rig, &scene, &presenter, 2, Some((2, at)), Vec::new());
    assert_eq!(px(&frame, 16, 16), RED);
    scene.driver().retire.push(1);
    presenter.texture_wake()();
    rig.pump_for(Duration::from_millis(200));
    assert!(!scene.driver().retired.contains(&1), "held");
    // Cleared: the next frame has no compatibility quad, and the hold goes.
    let frame = show(&mut rig, &scene, &presenter, 3, None, Vec::new());
    assert_eq!(px(&frame, 16, 16), CLEAR);
    until(&mut rig, "the hold to be released", || {
        presenter.stats().held_compat_revision == 0
    });
    until(&mut rig, "the old key's retirement", || {
        scene.driver().retired.contains(&1)
    });
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// A pending replacement whose quad is clipped away (placed to nothing) is still the frame's compatibility entry: until it
/// resolves the last image drawn stays on screen at its own rectangle (the key is not reported retired either), whether the
/// frame places it or not; once it resolves, its own placement rules, which is to draw nothing, and the hold goes. Negative
/// control: treating the clipped entry as no entry (or asking the held image only for a placed one) makes the old image
/// vanish while the replacement is still pending.
pub(crate) fn scene_compat_clipped_replacement_keeps_the_hold() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    scene.driver().defer_commit.push(2);
    offer(&scene, 1, RED);
    offer(&scene, 2, BLUE);
    let at = rect(0, 0, 32, 32);
    publish(&scene, 1, Some((1, at)), Vec::new());
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    until(&mut rig, "the first frame", || scene.probes.frames() >= 1);
    prepared(&mut rig, &scene, 2);
    let drawn_at = |rig: &mut Rig, generation: u64| {
        until(rig, "the frame to be drawn", || {
            presenter.drawn_generation() == Some(generation)
        });
        drawn_capture(rig, &scene)
    };
    publish_clipped(&scene, 2, 2);
    let frame = drawn_at(&mut rig, 2);
    assert_eq!(
        px(&frame, 16, 16),
        RED,
        "the old image stays while the clipped replacement is pending"
    );
    assert_ne!(presenter.stats().held_compat_revision, 0, "the hold stays");
    scene.driver().retire.push(1);
    presenter.texture_wake()();
    rig.pump_for(Duration::from_millis(300));
    assert!(
        !scene.driver().retired.contains(&1),
        "the old key is still held by the compatibility hold"
    );
    // Placed, still pending: the old image at its old rectangle, nothing at the new one.
    let frame = show(
        &mut rig,
        &scene,
        &presenter,
        3,
        Some((2, rect(40, 40, 72, 72))),
        Vec::new(),
    );
    assert_eq!((px(&frame, 16, 16), px(&frame, 56, 56)), (RED, CLEAR));
    // Clipped again, still pending: the old image is still there.
    publish_clipped(&scene, 4, 2);
    let frame = drawn_at(&mut rig, 4);
    assert_eq!(px(&frame, 16, 16), RED);
    // The replacement resolves while it is clipped: its placement is nothing, so nothing is drawn, and the hold goes.
    commit(&scene, &presenter, 2);
    until(&mut rig, "the old key's retirement", || {
        scene.driver().retired.contains(&1)
    });
    until(&mut rig, "the resolved clipped frame", || {
        scene
            .probes
            .observer
            .captured_frame()
            .is_some_and(|frame| px(&frame, 16, 16) == CLEAR)
    });
    let frame = scene
        .probes
        .observer
        .captured_frame()
        .expect("a captured frame");
    assert_eq!(
        px(&frame, 16, 16),
        CLEAR,
        "the resolved clipped quad draws nothing"
    );
    assert_eq!(presenter.stats().held_compat_revision, 0);
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}
