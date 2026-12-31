use super::{
    Arc, AtomicI32, AtomicUsize, BOUND, CleanupResult, Duration, MapRefusalSink, MetalMap,
    MetalQuadSlot, MetalScene, Mutex, Ordering, PRESENTER_CLEAR, Probes, Rig, TestHooks, at,
    await_presented, bgra_at, corner, end, expected_pixel, expected_target, hooks_with, input_with,
    input_with_palette, map_of, map_with_palette, publish,
};

// ---------------------------------------------------------------------------------------------
// On a real layer: the presenter's own frames
// ---------------------------------------------------------------------------------------------

/// The first frame has the map: the presenter makes the input and the target resident, runs the map pass, and its window is the
/// enlarged map over the clear.
pub(crate) fn map_in_the_first_frame() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let slot = MetalQuadSlot::new();
    let input = input_with(1);
    let top_left = at(-1, 0);
    publish(&slot, 7, map_of(&input, top_left, [5, 3], 1));
    let mut presenter = probes.start_ok(&rig, hooks_with(&probes, &slot));
    assert!(
        rig.pump_until(BOUND, || presenter.drawn_generation() == Some(7)),
        "the first frame has the map"
    );
    let observer = &probes.observer;
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    assert_eq!(probes.frames(), 1, "it was the first and only frame");
    assert_eq!(observer.map_passes(), 1);
    assert_eq!(observer.map_grids_created(), 1);
    assert_eq!(observer.map_targets_created(), 1);
    assert_eq!(observer.map_last_target_size(), (5, 3));
    // What the presenter drew, captured by the same encoding: the enlarged map in the drawable's top-left corner.
    assert!(rig.pump_until(BOUND, || observer.captures() >= 1));
    let captured = observer.captured_frame().expect("a captured frame");
    let target = expected_target(top_left, [5, 3]);
    for py in 0..12 {
        for px in 0..20 {
            let offset = usize::try_from(((py / 4) * 5 + px / 4) * 4).expect("small");
            assert_eq!(
                bgra_at(&captured.pixels, captured.width, px, py),
                [
                    target[offset],
                    target[offset + 1],
                    target[offset + 2],
                    target[offset + 3]
                ],
                "({px}, {py})"
            );
        }
    }
    await_presented(&mut rig, observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    assert_eq!(observer.map_targets_alive(), 0);
    assert_eq!(observer.map_grids_alive(), 0);
}

/// A frame with no map is the frame without one: no input, no target, no pass; publishing a map later starts them.
pub(crate) fn map_absent_then_present() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let slot = MetalQuadSlot::new();
    let mut presenter = probes.start_ok(&rig, hooks_with(&probes, &slot));
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    let observer = &probes.observer;
    assert_eq!(
        (
            observer.map_passes(),
            observer.map_grids_created(),
            observer.map_targets_created()
        ),
        (0, 0, 0),
        "no map, no map resource"
    );
    let input = input_with_palette(1, [210, 20, 30, 255]);
    publish(&slot, 3, map_with_palette(&input, corner(), [5, 3]));
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(3)));
    assert_eq!(observer.map_passes(), 1);
    // And removing it again stops the pass but keeps the resident resources for the next frame with a map.
    slot.publish(MetalScene::new(4, None));
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(4)));
    assert_eq!(observer.map_passes(), 1, "no map, no pass");
    assert_eq!(observer.map_targets_alive(), 1, "the target is kept");
    publish(&slot, 5, map_with_palette(&input, at(1, 0), [5, 3]));
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(5)));
    assert_eq!(observer.map_passes(), 2);
    assert_eq!(
        observer.map_grids_created(),
        1,
        "the same generation is not uploaded again"
    );
    assert_eq!(
        observer.map_targets_created(),
        1,
        "and the same size is not reallocated"
    );
    assert_eq!(
        observer.map_palettes_created(),
        1,
        "the input palette is reused across frames"
    );
    assert_eq!(observer.map_palettes_alive(), 1);
    await_presented(&mut rig, observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// A resize replaces the target and a new input replaces the images; the old ones are retired and let go of only after the proof
/// of the last command buffer that used them, which this case orders by a held completion, not by elapsed time.
#[expect(
    clippy::too_many_lines,
    reason = "keep generation replacement and its completion-gated palette witness together"
)]
pub(crate) fn map_resize_retires_after_the_proof() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let slot = MetalQuadSlot::new();
    let gate = Arc::new(AtomicI32::new(0));
    let hooks = TestHooks {
        frame_completion_gate: Some(Arc::clone(&gate)),
        capture_frames: true,
        ..hooks_with(&probes, &slot)
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    let observer = &probes.observer;
    let input = input_with_palette(1, [210, 20, 30, 255]);
    publish(&slot, 1, map_with_palette(&input, corner(), [5, 3]));
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(1)));
    assert_eq!(
        (
            observer.map_targets_created(),
            observer.map_retired(),
            observer.map_targets_alive()
        ),
        (1, 0, 1)
    );
    assert_eq!(observer.map_palettes_created(), 1);
    assert_eq!(observer.map_palettes_alive(), 1);
    // The view grows while the first frame's command buffer is still outstanding: the step finds it so, and makes nothing.
    let steps = observer.frame_steps();
    publish(&slot, 2, map_with_palette(&input, corner(), [6, 4]));
    assert!(
        rig.pump_until(BOUND, || observer.frame_steps() > steps),
        "a step ran while the completion was held"
    );
    assert_eq!(
        observer.completion_handlers_run(),
        0,
        "the first frame's completion is held"
    );
    assert_eq!(
        observer.map_targets_created(),
        1,
        "no second target while the first is in use"
    );
    assert_eq!(
        observer.map_palettes_created(),
        1,
        "no new palette while the old frame is in flight"
    );
    assert_eq!(
        observer.map_palettes_alive(),
        1,
        "the old palette remains held"
    );
    assert_eq!(observer.map_retired(), 0);
    gate.store(1, Ordering::SeqCst);
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(2)));
    assert!(rig.pump_until(BOUND, || observer.captures() >= 2));
    assert_eq!(
        first_map_pixel(
            &observer
                .captured_frame_at(0)
                .expect("first captured generation")
        ),
        [210, 20, 30, 255],
        "the first generation binds its resident palette"
    );
    assert_eq!(observer.map_targets_created(), 2);
    assert_eq!(observer.map_last_target_size(), (6, 4));
    assert_eq!(observer.map_retired(), 1, "the old target was retired");
    assert_eq!(
        observer.map_retired_released(),
        1,
        "and let go of, its command buffer's completion having arrived"
    );
    assert_eq!(observer.map_targets_alive(), 1);
    assert_eq!(observer.map_released_early(), 0);
    // A new input (another generation) replaces the images the same way.
    let replacement = input_with_palette(2, [30, 40, 220, 255]);
    let captures_before_replacement = observer.captures();
    publish(&slot, 3, map_with_palette(&replacement, corner(), [6, 4]));
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(3)));
    assert!(rig.pump_until(BOUND, || observer.captures() > captures_before_replacement));
    assert_eq!(
        first_map_pixel(
            &observer
                .captured_frame()
                .expect("replacement palette capture")
        ),
        [30, 40, 220, 255],
        "the replacement generation binds its changed palette"
    );
    assert_eq!(observer.map_grids_created(), 2);
    assert_eq!(
        observer.map_palettes_created(),
        2,
        "a changed generation uploads its changed palette"
    );
    assert_eq!(
        observer.map_palettes_released(),
        1,
        "the old palette waited for its completion proof"
    );
    assert_eq!(observer.map_palettes_alive(), 1);
    assert_eq!(observer.map_targets_created(), 2, "the view did not change");
    assert_eq!(observer.map_retired(), 2);
    assert_eq!(observer.map_retired_released(), 2);
    assert_eq!(observer.map_grids_alive(), 1);
    await_presented(&mut rig, observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    assert_eq!(observer.map_targets_alive(), 0);
    assert_eq!(observer.map_grids_alive(), 0);
    assert_eq!(observer.map_palettes_alive(), 0);
    assert_eq!(observer.map_released_early(), 0);
}

/// What the presenter held of the map's targets at an instant: targets made, targets alive, objects retired, retired objects let go of.
type Residency = [i64; 4];

/// What the presenter told the publisher: the messages of its refusals and how often an attempt succeeded after one, and, when a case
/// watches the presenter, what it held at the instant of each call (the calls come from the render thread, after the native step).
#[derive(Default)]
struct Told {
    refused: Mutex<Vec<String>>,
    cleared: AtomicUsize,
    reader: Mutex<Option<Box<dyn Fn() -> Residency + Send>>>,
    /// What the presenter held when each refusal was told.
    at_refused: Mutex<Vec<Residency>>,
    /// What the presenter held when each success after a refusal was told.
    at_cleared: Mutex<Vec<Residency>>,
}

impl Told {
    /// Reads the presenter's residency from `observer` inside each call from now on.
    fn watch(&self, observer: &Arc<ck_gpu_metal::Observer>) {
        let observer = Arc::clone(observer);
        *self.reader.lock().expect("the reader") = Some(Box::new(move || {
            [
                observer.map_targets_created(),
                observer.map_targets_alive(),
                observer.map_retired(),
                observer.map_retired_released(),
            ]
        }));
    }

    fn held(&self) -> Option<Residency> {
        self.reader
            .lock()
            .expect("the reader")
            .as_ref()
            .map(|read| read())
    }
}

impl MapRefusalSink for Told {
    fn refused(&self, message: &str) {
        if let Some(held) = self.held() {
            self.at_refused.lock().expect("the snapshots").push(held);
        }
        self.refused
            .lock()
            .expect("the messages")
            .push(message.to_owned());
    }

    fn cleared(&self) {
        if let Some(held) = self.held() {
            self.at_cleared.lock().expect("the snapshots").push(held);
        }
        self.cleared.fetch_add(1, Ordering::SeqCst);
    }
}

/// The pixel at (1, 1) of a captured frame (BGRA8), as RGBA: inside the enlarged map's first map pixel.
fn first_map_pixel(frame: &ck_gpu_metal::CapturedFrame) -> [u8; 4] {
    bgra_at(&frame.pixels, frame.width, 1, 1)
}

/// A refused allocation is not a failure of the run: the frame is drawn without the map (never with a stale target), the publisher
/// is told, and the renderer keeps a redraw wanted by itself, so the next normally paced frame asks again with nothing republished;
/// the success is told too, and the idle resumes.
pub(crate) fn map_a_refused_allocation_is_told_retried_and_cleared() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let slot = MetalQuadSlot::new();
    let told = Arc::new(Told::default());
    let hooks = TestHooks {
        // The first attempt to make the map's images is refused.
        fail_map_allocations: 1,
        ..hooks_with(&probes, &slot)
    };
    let input = input_with(1);
    let with_refusals =
        |map: MetalMap| map.with_refusals(Arc::clone(&told) as Arc<dyn MapRefusalSink>);
    publish(&slot, 1, with_refusals(map_of(&input, corner(), [5, 3], 1)));
    // Watching starts before the presenter does: the first frame may already be refused when the start returns.
    told.watch(&probes.observer);
    let mut presenter = probes.start_ok(&rig, hooks);
    let observer = &probes.observer;
    // Nothing is republished: the retry frame is the renderer's own.
    assert!(
        rig.pump_until(BOUND, || told.cleared.load(Ordering::SeqCst) == 1),
        "the renderer retried by itself and the success was told"
    );
    assert_eq!(told.refused.lock().expect("the messages").len(), 1);
    assert!(
        told.refused.lock().expect("the messages")[0].contains("grid A"),
        "{:?}",
        told.refused.lock().expect("the messages")
    );
    assert_eq!(
        *told.at_refused.lock().expect("the snapshots"),
        [[0, 0, 0, 0]],
        "at the refusal nothing of the map was made"
    );
    assert_eq!(
        (
            observer.map_passes(),
            observer.map_grids_created(),
            observer.map_targets_created()
        ),
        (1, 1, 1),
        "the refused frame made and drew nothing of the map; the retry made it once"
    );
    // The first frame was drawn without the map, the second with it.
    assert!(rig.pump_until(BOUND, || observer.captures() >= 2));
    let without = observer.captured_frame_at(0).expect("the first frame");
    let with = observer.captured_frame_at(1).expect("the retry frame");
    assert_eq!(
        first_map_pixel(&without),
        PRESENTER_CLEAR,
        "no map, the clear"
    );
    assert_eq!(
        first_map_pixel(&with),
        expected_pixel(corner(), 0, 0),
        "the map"
    );
    // The idle resumes: no more frames, and the success is not told again.
    rig.pump_for(Duration::from_millis(150));
    assert_eq!(
        probes.frames(),
        2,
        "one refused frame and one retry, no loop"
    );
    assert_eq!(told.cleared.load(Ordering::SeqCst), 1);
    await_presented(&mut rig, observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// A palette refusal is reached at generation admission, preserves the current generation and retries without another publication.
pub(crate) fn map_overlay_palette_refusal_retries_without_replacing_the_old_generation() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let slot = MetalQuadSlot::new();
    let told = Arc::new(Told::default());
    let hooks = TestHooks {
        fail_map_palette_allocations: 1,
        ..hooks_with(&probes, &slot)
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    let observer = &probes.observer;
    let first = input_with(1);
    publish(&slot, 1, map_of(&first, corner(), [5, 3], 1));
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(1)));
    assert_eq!(observer.map_grids_created(), 1);

    let second = input_with_palette(2, [30, 40, 220, 255]);
    let map = map_with_palette(&second, corner(), [5, 3])
        .with_refusals(Arc::clone(&told) as Arc<dyn MapRefusalSink>);
    told.watch(observer);
    publish(&slot, 2, map);
    assert!(rig.pump_until(BOUND, || told.cleared.load(Ordering::SeqCst) == 1));
    assert_eq!(told.refused.lock().expect("the messages").len(), 1);
    assert!(
        told.refused.lock().expect("the messages")[0].contains("overlay-palette"),
        "{:?}",
        told.refused.lock().expect("the messages")
    );
    assert_eq!(
        *told.at_refused.lock().expect("the snapshots"),
        [[1, 1, 0, 0]],
        "the prior generation remains resident when palette allocation is refused"
    );
    assert_eq!(
        observer.map_grids_created(),
        2,
        "the retry admits the new generation"
    );
    assert_eq!(observer.map_palettes_created(), 1);
    assert_eq!(observer.map_palettes_alive(), 1);
    await_presented(&mut rig, observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    assert_eq!(observer.map_palettes_alive(), 0);
}

/// A resize whose new target is refused while the old target is resident: the frame is drawn **without** the map (never with the old,
/// differently sized target), the old target stays resident and is not retired, the renderer retries by itself, and the retry replaces
/// the old target (retired, then let go of after its proof).
/// A refusal ends its retry when the map is withdrawn: a frame with no map is drawn once and the renderer goes idle, while the
/// refusal keeps repeating as long as the map is wanted.
pub(crate) fn map_a_withdrawn_map_ends_the_retry() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let slot = MetalQuadSlot::new();
    let told = Arc::new(Told::default());
    let generations = Arc::new(Mutex::new(Vec::new()));
    let hooks = TestHooks {
        generation_log: Some(Arc::clone(&generations)),
        // Every attempt is refused for the whole case.
        fail_map_allocations: u32::MAX,
        ..hooks_with(&probes, &slot)
    };
    let input = input_with(1);
    let map = map_of(&input, corner(), [5, 3], 1)
        .with_refusals(Arc::clone(&told) as Arc<dyn MapRefusalSink>);
    publish(&slot, 1, map);
    let mut presenter = probes.start_ok(&rig, hooks);
    let observer = &probes.observer;
    // The renderer keeps retrying by itself while the map is wanted.
    assert!(
        rig.pump_until(BOUND, || probes.frames() >= 3),
        "the renderer retried by itself"
    );
    // The presenter tells every refused attempt (the publisher's side keeps one message per episode) and no success.
    assert!(told.refused.lock().expect("the messages").len() >= 3);
    assert_eq!(told.cleared.load(Ordering::SeqCst), 0);
    // The map is withdrawn: a frame without it is drawn, and then nothing more is drawn.
    slot.publish(MetalScene::new(2, None));
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(2)));
    assert!(rig.pump_until(BOUND, || {
        generations.lock().expect("generation log").contains(&2)
    }));
    rig.pump_for(Duration::from_millis(100));
    let drawn = probes.frames();
    rig.pump_for(Duration::from_millis(250));
    assert_eq!(
        probes.frames(),
        drawn,
        "no frame is drawn after the withdrawn map's own: the retry ended"
    );
    await_presented(&mut rig, observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

pub(crate) fn map_a_refused_resize_draws_without_the_map_and_recovers() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let slot = MetalQuadSlot::new();
    let told = Arc::new(Told::default());
    let hooks = TestHooks {
        // The first attempt (the first map) goes through; the second (the resize's target) is refused once.
        skip_map_allocations: 1,
        fail_map_allocations: 1,
        ..hooks_with(&probes, &slot)
    };
    let input = input_with(1);
    let with_refusals =
        |map: MetalMap| map.with_refusals(Arc::clone(&told) as Arc<dyn MapRefusalSink>);
    publish(&slot, 1, with_refusals(map_of(&input, corner(), [5, 3], 1)));
    // Watching starts before the presenter does: the first frame may already be refused when the start returns.
    told.watch(&probes.observer);
    let mut presenter = probes.start_ok(&rig, hooks);
    let observer = &probes.observer;
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(1)));
    assert_eq!(observer.map_targets_created(), 1);
    // The first frame is presented, hence its command buffer has completed: the next step is not busy and reaches the allocation.
    await_presented(&mut rig, observer);
    publish(&slot, 2, with_refusals(map_of(&input, corner(), [6, 4], 1)));
    assert!(
        rig.pump_until(BOUND, || told.cleared.load(Ordering::SeqCst) == 1),
        "the refusal was told and the renderer's own retry succeeded"
    );
    assert_eq!(told.refused.lock().expect("the messages").len(), 1);
    assert!(
        told.refused.lock().expect("the messages")[0].contains("target"),
        "{:?}",
        told.refused.lock().expect("the messages")
    );
    // The state at the instant of the refusal, read after the refused step itself: the old target is the only one, resident and not
    // retired. The state at the instant of the success: the new target is made and the old one retired (once) by the retry.
    assert_eq!(
        *told.at_refused.lock().expect("the snapshots"),
        [[1, 1, 0, 0]],
        "at the refusal: one target made, one alive, nothing retired or released"
    );
    let at_cleared = told.at_cleared.lock().expect("the snapshots").clone();
    assert_eq!(at_cleared.len(), 1);
    assert_eq!(
        (at_cleared[0][0], at_cleared[0][2]),
        (2, 1),
        "at the success: the new target is made and the old one retired, by the retry"
    );
    assert!(rig.pump_until(BOUND, || observer.captures() >= 3));
    let first = observer.captured_frame_at(0).expect("the first frame");
    let refused = observer.captured_frame_at(1).expect("the refused frame");
    let retried = observer.captured_frame_at(2).expect("the retry frame");
    assert_eq!(
        first_map_pixel(&first),
        expected_pixel(corner(), 0, 0),
        "the first map"
    );
    assert_eq!(
        first_map_pixel(&refused),
        PRESENTER_CLEAR,
        "the refused frame shows no map: not the old target"
    );
    assert_eq!(
        first_map_pixel(&retried),
        expected_pixel(corner(), 0, 0),
        "the new map"
    );
    assert_eq!(
        (
            observer.map_targets_created(),
            observer.map_last_target_size()
        ),
        (2, (6, 4)),
        "one new target, made by the retry"
    );
    assert_eq!(
        observer.map_retired(),
        1,
        "the old target was retired once, by the retry"
    );
    assert_eq!(
        observer.map_passes(),
        2,
        "the refused frame recorded no map pass"
    );
    rig.pump_for(Duration::from_millis(150));
    assert_eq!(
        probes.frames(),
        3,
        "one refused frame and one retry, no loop"
    );
    await_presented(&mut rig, observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    assert_eq!(observer.map_targets_alive(), 0);
}

/// A retired target held by its token (as if a command buffer still used it) is not released and keeps the next replacement from
/// being made; the teardown waits for it, and nothing is released early.
pub(crate) fn map_retired_target_waits_for_its_token() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let slot = MetalQuadSlot::new();
    let hooks = TestHooks {
        // A resource retired now is held as if a command buffer still used it, for 500 ms.
        retired_token_delay: Duration::from_millis(500),
        ..hooks_with(&probes, &slot)
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    let observer = &probes.observer;
    let input = input_with(1);
    publish(&slot, 1, map_of(&input, corner(), [5, 3], 1));
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(1)));
    publish(&slot, 2, map_of(&input, corner(), [6, 4], 1));
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(2)));
    assert_eq!(
        observer.map_targets_alive(),
        2,
        "the retired target waits for its token"
    );
    assert_eq!(observer.map_retired_released(), 0);
    // Another resize arrives while the retired target waits: it must not be made yet.
    publish(&slot, 3, map_of(&input, corner(), [7, 5], 1));
    assert!(rig.pump_until(BOUND, || observer.map_admission_waits() >= 1));
    assert_eq!(
        observer.map_targets_created(),
        2,
        "no third target while a retired one waits"
    );
    // Once the token arrives, the retired target is let go of and the frame is drawn.
    assert!(rig.pump_until(BOUND, || presenter.drawn_generation() == Some(3)));
    assert_eq!(observer.map_targets_created(), 3);
    assert_eq!(
        observer.map_targets_max(),
        2,
        "never more than the current target and one retired"
    );
    await_presented(&mut rig, observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    assert_eq!(
        observer.map_released_early(),
        0,
        "the teardown waited for the token"
    );
    assert_eq!(observer.map_targets_alive(), 0);
}
