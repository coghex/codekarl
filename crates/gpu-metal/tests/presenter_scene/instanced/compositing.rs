use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use ck_gpu_metal::{
    Boundary, LedgerEvent, MetalContext, MetalFilter, MetalFrame, MetalFrameSlot, MetalInstance,
    MetalQuad, PassOutcome, PixelSource, SceneLimits, SceneSetup, SourceRect, TextureDriver,
    TextureLedger, TextureLimits, TextureTestHooks,
};

use super::{
    BLACK, CleanupResult, Duration, MAGENTA, PresenterReport, Probes, RED, Rig, Scene, WHITE,
    await_presented, captured, capturing, end, grid, instance, limits, lock, publish, px, rect,
    scene_limits, source, until,
};

/// A scene presenter with no scene draws exactly what `start_2d` would: the legacy quad over the clear, with no instance
/// and no batch; and with a scene the legacy quad stays below every scene quad. Negative control: drawing the scene
/// before the legacy quad fails the last pixel check.
pub(crate) fn scene_keeps_the_legacy_quad_below() {
    struct Pixels(Vec<u8>);

    impl PixelSource for Pixels {
        fn pixels(&self) -> &[u8] {
            &self.0
        }
    }

    let mut rig = Rig::open();
    let scene = Scene::new();
    let (width, height) = rig.pixels;
    let legacy = || {
        MetalQuad::new(
            Arc::new(Pixels(RED.repeat(4))),
            2,
            2,
            rect(
                0,
                0,
                i32::try_from(width).expect("small"),
                i32::try_from(height).expect("small"),
            ),
            SourceRect {
                left: 0.0,
                top: 0.0,
                right: 2.0,
                bottom: 2.0,
            },
            MetalFilter::Nearest,
        )
        .expect("a valid legacy quad")
    };
    scene.frames.publish(MetalFrame::new(
        1,
        MetalFilter::Nearest,
        Some(legacy()),
        None,
    ));
    let mut presenter = scene.start(&rig, limits(), None, capturing);
    until(&mut rig, "the first frame", || scene.probes.frames() >= 1);
    let frame = captured(&mut rig, &scene, 1);
    assert_eq!(px(&frame, 5, 5), RED, "the legacy quad alone");
    assert_eq!(px(&frame, width - 1, height - 1), RED);
    let stats = presenter.stats();
    assert_eq!(
        (stats.last.instances, stats.last.batches),
        (0, 0),
        "no scene, no draw"
    );
    // A scene quad over the same pixels is on top of it.
    scene.frames.publish(MetalFrame::new(
        2,
        MetalFilter::Nearest,
        Some(legacy()),
        Some(source(vec![instance(1, rect(0, 0, 64, 64))])),
    ));
    until(&mut rig, "the second frame", || {
        presenter.drawn_generation() == Some(2)
    });
    let frame = captured(&mut rig, &scene, 2);
    assert_eq!(
        px(&frame, 4, 4),
        MAGENTA,
        "the scene's checker is above the legacy quad"
    );
    assert_eq!(px(&frame, 12, 4), BLACK);
    assert_eq!(px(&frame, 100, 100), RED, "the legacy quad shows elsewhere");
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// The frame's filter reaches the draw: the same shown 2 x 2 texture drawn at four times its size is exact blocks under a
/// nearest frame and interpolated at the block edges under a linear one, while the checker stays sharp in both. Negative
/// control: not forwarding the filter (always nearest), or sampling the checker with the frame's filter, fails.
pub(crate) fn scene_filter_reaches_the_frame() {
    let mut rig = Rig::open();
    let generations = Arc::new(Mutex::new(Vec::new()));
    let scene = Scene::new();
    // Black / white on the first row, white / black on the second.
    scene.driver().offers.push_back((1, 1, 2, 2));
    scene
        .driver()
        .pictures
        .push((1, 1, 2, 2, [BLACK, WHITE, WHITE, BLACK].concat()));
    let mut presenter = scene.start(&rig, limits(), None, |hooks| {
        capturing(hooks);
        hooks.generation_log = Some(Arc::clone(&generations));
    });
    presenter.texture_wake()();
    until(&mut rig, "the texture adopted", || {
        scene.driver().adopted.iter().map(Vec::len).sum::<usize>() >= 1
    });
    // The texture at 8 x 8 and, beside it, the checker (key 9 is never shown) at 64 x 64.
    let list = vec![
        instance(1, rect(0, 0, 8, 8)),
        instance(9, rect(16, 0, 112, 96)),
    ];
    let send = |generation: u64, filter: MetalFilter| {
        scene.frames.publish(MetalFrame::new(
            generation,
            filter,
            None,
            Some(source(list.clone())),
        ));
    };
    send(1, MetalFilter::Nearest);
    until(&mut rig, "the nearest frame", || {
        presenter.drawn_generation() == Some(1)
    });
    until(&mut rig, "generation 1 frame hook", || {
        generations.lock().expect("generation log").contains(&1)
    });
    let nearest = captured(
        &mut rig,
        &scene,
        scene.probes.frames().try_into().expect("small"),
    );
    send(2, MetalFilter::Linear);
    until(&mut rig, "the linear frame", || {
        presenter.drawn_generation() == Some(2)
    });
    until(&mut rig, "generation 2 frame hook", || {
        generations.lock().expect("generation log").contains(&2)
    });
    let linear = captured(
        &mut rig,
        &scene,
        scene.probes.frames().try_into().expect("small"),
    );
    for y in 0..8 {
        for x in 0..8 {
            let expected = if (x / 4 + y / 4) % 2 == 0 {
                BLACK
            } else {
                WHITE
            };
            assert_eq!(px(&nearest, x, y), expected, "nearest, ({x}, {y})");
        }
    }
    let differing = (0..8)
        .flat_map(|y| (0..8).map(move |x| (x, y)))
        .filter(|&(x, y)| px(&nearest, x, y) != px(&linear, x, y))
        .count();
    assert!(
        differing >= 16,
        "the linear frame differs from the nearest one in {differing} pixels"
    );
    assert_eq!(
        px(&linear, 1, 1),
        BLACK,
        "inside a block the colour is the block's own"
    );
    // The checker, stretched to one and a half times its size, is sharp in both frames: every pixel is one of its two
    // colours, with no blend along a cell edge.
    for frame in [&nearest, &linear] {
        for y in 0..96 {
            for x in 16..112 {
                let seen = px(frame, x, y);
                assert!(
                    seen == MAGENTA || seen == BLACK,
                    "checker pixel ({x}, {y}): {seen:?}"
                );
            }
        }
        assert_eq!(px(frame, 16 + 2, 4), MAGENTA);
    }
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// An error completion of the checker that arrives while the presenter is stopping (the completion held until the
/// teardown has begun) is still the presenter's one `Failed` report, made before anything is released; the cleanup is
/// proof-correct (`Proven`: the token is done) and no frame was committed. Negative control: a teardown that reads only
/// whether the token is done releases the checker and loses the failure.
pub(crate) fn scene_checker_error_arriving_during_the_proof() {
    let mut rig = Rig::open();
    let mut scene = Scene::new();
    let gate = Arc::new(AtomicI32::new(0));
    scene.checker_hooks = Some(TextureTestHooks {
        completion_gate: Some(Arc::clone(&gate)),
        error_completion: true,
        ..TextureTestHooks::default()
    });
    let mut presenter = scene.start(&rig, limits(), None, |hooks| {
        hooks.stop_budget = Some(Duration::from_secs(20));
    });
    presenter.request_stop();
    until(&mut rig, "the teardown's last pass", || {
        scene.count(Boundary::Ending) >= 1
    });
    assert!(presenter.take_report().is_none(), "nothing failed yet");
    // The error completion arrives now, during the proof.
    gate.store(1, Ordering::SeqCst);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    let mut reports = Vec::new();
    while let Some(report) = presenter.take_report() {
        reports.push(report);
    }
    assert_eq!(reports.len(), 1, "exactly one report: {reports:?}");
    let PresenterReport::Failed { message } = &reports[0] else {
        panic!("the report must be a failure: {reports:?}");
    };
    assert!(message.contains("checker"), "{message}");
    assert_eq!(scene.probes.frames(), 0);
    assert_eq!(
        *lock(&scene.releases),
        ["store_and_ledger", "presenter", "context"]
    );
}

/// A render thread that unwinds while the checker's completion is still pending keeps the checker's graph (the token the
/// native handler will write, the staging buffer and the texture) and ends `Unproven`: the native live-object counts stay
/// up, and releasing the held completion afterwards writes retained memory. Negative control: freeing the checker on
/// unwind drops the counts to zero (and leaves the handler a freed token).
pub(crate) fn scene_unwind_retains_a_pending_checker() {
    /// A driver whose ordinary pass panics (after saying so).
    struct PanicOnPass(Arc<std::sync::atomic::AtomicBool>);

    impl TextureDriver<u32> for PanicOnPass {
        fn pass(
            &mut self,
            _ledger: &mut TextureLedger<u32>,
            boundary: Boundary,
            _events: Vec<LedgerEvent<u32>>,
        ) -> PassOutcome {
            if boundary == Boundary::Pass {
                self.0.store(true, Ordering::SeqCst);
                panic!("an ordinary pass panicked");
            }
            PassOutcome::default()
        }
    }

    let mut rig = Rig::open();
    rig.keep_alive = true;
    let context = MetalContext::new().expect("a device");
    let probes = Probes::new();
    let gate = Arc::new(AtomicI32::new(0));
    let panicked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut hooks = probes.hooks();
    hooks.scene = Some(SceneSetup::new(
        Arc::clone(&context),
        TextureLimits::default(),
        limits(),
        scene_limits(),
        PanicOnPass(Arc::clone(&panicked)),
        MetalFrameSlot::<u32>::new(),
        None,
        Some(TextureTestHooks {
            completion_gate: Some(Arc::clone(&gate)),
            ..TextureTestHooks::default()
        }),
    ));
    let mut presenter = probes.start_ok(&rig, hooks);
    // An ordinary texture pass runs while the checker's completion is held, and the driver panics in it.
    presenter.texture_wake()();
    until(&mut rig, "the panicking pass", || {
        panicked.load(Ordering::SeqCst)
    });
    let result = end(&mut rig, &mut presenter);
    // Unproven because the thread unwound, not because a stop budget ran out: the checker was still held throughout.
    let CleanupResult::Unproven { reason } = result else {
        panic!("a render thread that unwound cannot be proven: {result:?}");
    };
    assert!(reason.contains("panicked"), "{reason}");
    let live = context.native_live_objects();
    assert!(
        live.textures >= 1 && live.batches >= 1,
        "the checker's texture and its upload batch (staging and command buffer) were retained: {live:?}"
    );
    assert!(Arc::strong_count(&context) > 1, "and so was the context");
    // The held completion now arrives and writes the retained token; the graph stays alive to the process end.
    gate.store(1, Ordering::SeqCst);
    rig.pump_for(Duration::from_millis(300));
    let live = context.native_live_objects();
    assert!(live.textures >= 1 && live.batches >= 1, "{live:?}");
}

/// A committed frame of a scene presenter that has no scene source (a clear, or the legacy quad alone) updates the latest
/// counters to zero scene work and counts as a frame, while the peak is kept; an uncommitted attempt changes nothing.
/// Negative control: leaving the previous frame's counters in place reports ten instances for a frame that drew none.
pub(crate) fn scene_without_a_scene_updates_the_latest_counters() {
    let mut rig = Rig::open();
    let scene = Scene::new();
    publish(&scene, 1, None, grid(10, |_| 5));
    let mut presenter = scene.start(&rig, limits(), None, |_| {});
    until(&mut rig, "the frame with a scene", || {
        presenter.drawn_generation() == Some(1)
    });
    let with = presenter.stats();
    assert_eq!((with.last.instances, with.peak.instances), (10, 10));
    // The scene is removed: the frame commits with nothing from the scene.
    scene
        .frames
        .publish(MetalFrame::new(2, MetalFilter::Nearest, None, None));
    until(&mut rig, "the frame without one", || {
        presenter.drawn_generation() == Some(2)
    });
    let without = presenter.stats();
    assert_eq!(without.frames, with.frames + 1, "the frame counts");
    assert_eq!(
        (
            without.last.instances,
            without.last.batches,
            without.last.checker
        ),
        (0, 0, 0),
        "the latest value describes the frame that was drawn: {without:?}"
    );
    assert_eq!(without.peak.instances, 10, "the peak is kept");
    // And back.
    publish(&scene, 3, None, grid(4, |_| 5));
    until(&mut rig, "the frame with a scene again", || {
        presenter.drawn_generation() == Some(3)
    });
    let again = presenter.stats();
    assert_eq!(
        (again.frames, again.last.instances, again.peak.instances),
        (without.frames + 1, 4, 10)
    );
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// The cost of a scene at the target scale (tens of thousands of quads): the presenter's build-and-encode time per frame for
/// the same quads over one shown texture, over thousands of distinct shown textures, and over unresolved keys, printed as
/// evidence, and the counters checked. Nothing here is timed against a limit.
pub(crate) fn scene_scale_cost() {
    // The number of distinct shown textures (4,096 here; `CK_SCALE_KEYS` raises it for a measurement by hand).
    let distinct: u32 = std::env::var("CK_SCALE_KEYS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(4096);
    let quads = distinct.clamp(20_000, 32_768);
    let mut rig = Rig::open();
    let mut scene = Scene::new();
    scene.bounds = SceneLimits {
        max_quads: 32_768,
        binding_geometry_bytes: 128 * 1024 * 1024,
    };
    {
        let mut driver = scene.driver();
        for key in 0..distinct {
            driver.offers.push_back((key, 1, 1, 1));
        }
    }
    let mut presenter = scene.start(&rig, limits(), None, |_| {});
    presenter.texture_wake()();
    assert!(
        rig.pump_until(Duration::from_secs(120), || {
            scene.driver().adopted.iter().map(Vec::len).sum::<usize>() >= distinct as usize
        }),
        "every texture adopted"
    );
    let mut generation = 0_u64;
    let mut measure = |what: &str, list: Vec<MetalInstance<u32>>| {
        generation += 1;
        publish(&scene, generation, None, list);
        until(&mut rig, "the frame", || {
            presenter.drawn_generation() == Some(generation)
        });
        let last = presenter.stats().last;
        eprintln!("scale: {what}: {last:?}");
        last
    };
    let one = measure(
        &format!("{quads} quads of one shown texture"),
        grid(quads, |_| 1),
    );
    assert_eq!(
        (one.instances, one.batches, one.pinned),
        (u64::from(quads), 1, 1)
    );
    let many = measure(
        &format!("{quads} quads over {distinct} distinct shown textures"),
        grid(quads, |i| i % distinct),
    );
    assert_eq!(
        (many.instances, many.pinned),
        (u64::from(quads), u64::from(distinct.min(quads)))
    );
    let unresolved = measure(
        &format!("{quads} quads of unresolved keys"),
        grid(quads, |i| 100_000 + i % 4096),
    );
    assert_eq!(
        (unresolved.instances, unresolved.checker, unresolved.pinned),
        (u64::from(quads), u64::from(quads), 0)
    );
    await_presented(&mut rig, &scene.probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}
