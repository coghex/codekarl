//! The three places the presenter catches an unwind or joins a thread that may have panicked, each with a
//! payload whose `Drop` panics (`unwind::tests::Bomb`). None needs a device or a window: `Shared` is plain
//! data, `finish` is what the render thread does once `run` is over, and `poll_end` joins whatever thread
//! it is given.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use super::ffi::NativeTiming;
use super::render_loop::{apply_timing, finish};
use super::*;
use crate::frame_limit::{self, FrameStart};
use crate::metrics::MetricsWindow;
use crate::quad::{MetalQuadSlot, MetalScene};
use crate::unwind::tests::{Bomb, caught, explode};

const BOUND: Duration = Duration::from_secs(10);

const PANICKED: &str = "the render thread panicked; everything it owned was kept";

fn counter() -> Arc<AtomicUsize> {
    Arc::new(AtomicUsize::new(0))
}

fn shared(wake: Wake) -> Arc<Shared> {
    Arc::new(Shared {
        slot: Mutex::new(Slot {
            clear: [0.0; 3],
            size: (1, 1),
            dirty: false,
            draw_every_refresh: false,
            texture_work: false,
            stop: false,
            stop_deadline: None,
            metrics_check: false,
            frame_limit: None,
            display_sync_enabled: true,
            display_sync_pending: false,
        }),
        signal: Condvar::new(),
        reports: Mutex::new(VecDeque::new()),
        result: Mutex::new(None),
        wake,
        stop_budget: STOP_BUDGET,
        drawn_generation: AtomicU64::new(0),
        drawn_any: AtomicBool::new(false),
        display_sync_applied: AtomicI32::new(-1),
        display_sync_wait: Mutex::new(()),
        display_sync_changed: Condvar::new(),
        scene_stats: Mutex::new(SceneStats::default()),
        metrics: Mutex::new(Recorder::default()),
        shown_times: Arc::new(Mutex::new(VecDeque::with_capacity(512))),
        metrics_changed: Condvar::new(),
    })
}

#[test]
fn a_frame_limit_is_kept_in_the_slot_the_render_thread_reads() {
    // Limits of 30 and 60 only: nothing here draws; the slot is what the render thread reads under its mutex.
    let shared = shared(counting(&counter()));
    assert_eq!(
        lock(&shared.slot).frame_limit,
        None,
        "a new presenter has no limit"
    );
    for limit in [Some(30), Some(60), None] {
        set_frame_limit(&shared, limit);
        assert_eq!(lock(&shared.slot).frame_limit, limit);
    }
}

#[test]
fn continuous_drawing_is_independent_of_dirty_and_respects_the_existing_gates() {
    let shared = shared(counting(&counter()));
    {
        let mut slot = lock(&shared.slot);
        slot.dirty = false;
        slot.draw_every_refresh = true;
        assert!(
            wants_frame(&slot),
            "the continuous want survives a started frame clearing dirty"
        );
        assert!(may_start_frame(&slot, false, true, true));
        assert!(
            !may_start_frame(&slot, true, true, true),
            "failure blocks it"
        );
        assert!(
            !may_start_frame(&slot, false, false, true),
            "the checker blocks it"
        );
        assert!(
            !may_start_frame(&slot, false, true, false),
            "the compatibility gate blocks it"
        );
        slot.draw_every_refresh = false;
        assert!(!wants_frame(&slot), "turning it off adds no frame");
        slot.dirty = true;
        slot.draw_every_refresh = true;
        slot.draw_every_refresh = false;
        assert!(
            wants_frame(&slot),
            "turning it off preserves an ordinary redraw"
        );
        slot.stop = true;
    }
    set_draw_every_refresh(&shared, true);
    let slot = lock(&shared.slot);
    assert!(slot.stop, "stop remains set");
    assert!(
        !slot.draw_every_refresh,
        "a late setting cannot revive a stopped presenter"
    );
}

#[test]
fn continuous_only_wants_reach_the_frame_limit_at_30_60_and_none() {
    let shared = shared(counting(&counter()));
    let started = Instant::now();
    let mut slot = lock(&shared.slot);
    slot.dirty = false;
    slot.draw_every_refresh = true;
    assert!(wants_frame(&slot), "the switch alone wants the next frame");
    assert!(!slot.dirty, "the frame is wanted only by the switch");

    for fps in [30, 60] {
        slot.frame_limit = Some(fps);
        let interval = Duration::from_nanos(1_000_000_000 / u64::from(fps));
        let due = started + interval;
        assert_eq!(
            frame_limit::decide(
                Some(started),
                due.checked_sub(Duration::from_nanos(1))
                    .expect("the interval is longer than one nanosecond"),
                slot.frame_limit
            ),
            FrameStart::At(due),
            "a continuously wanted frame is held one nanosecond before {fps} fps is due"
        );
        assert_eq!(
            frame_limit::decide(Some(started), due, slot.frame_limit),
            FrameStart::Now,
            "a continuously wanted frame may start exactly at {fps} fps"
        );
    }

    slot.frame_limit = None;
    assert_eq!(
        frame_limit::decide(Some(started), started, slot.frame_limit),
        FrameStart::Now,
        "with no limit, the switch may start a frame immediately"
    );
}

#[test]
fn shown_time_history_uses_timing_ingest_without_changing_metrics() {
    fn measured(take_reader: bool) -> (String, String) {
        let shared = shared(counting(&counter()));
        let reader = PresentedTimesReader {
            times: Arc::clone(&shared.shown_times),
        };
        let mut metrics = Recorder::default();
        metrics
            .windows
            .request(MetricsWindow {
                id: 1,
                start: 1,
                end: Some(100),
            })
            .expect("test window is valid");
        metrics.windows.boundary(1);
        for (index, shown_ns) in [10, 0, 30, 50].into_iter().enumerate() {
            let t5 = u64::try_from(index + 1).expect("small test index");
            ingest(&shared, &mut metrics, t5, shown_ns);
            if take_reader {
                let _ = reader.after(0);
            }
        }
        let window = metrics.windows.current().expect("adopted window");
        (
            format!("{:?}", metrics.totals),
            format!("{:?}", window.stats),
        )
    }

    fn ingest(shared: &Shared, metrics: &mut Recorder, t5: u64, shown_ns: u64) {
        apply_timing(
            metrics,
            &NativeTiming {
                kind: 2,
                t5,
                a: shown_ns,
                ..NativeTiming::default()
            },
            None,
            &shared.shown_times,
        );
    }

    let read_shared = shared(counting(&counter()));
    let unread_shared = shared(counting(&counter()));
    let reader = PresentedTimesReader {
        times: Arc::clone(&read_shared.shown_times),
    };
    let mut read_metrics = Recorder::default();
    let mut unread_metrics = Recorder::default();

    for (index, shown_ns) in [30, 0, 10].into_iter().enumerate() {
        let t5 = u64::try_from(index + 1).expect("small test index");
        ingest(&read_shared, &mut read_metrics, t5, shown_ns);
        ingest(&unread_shared, &mut unread_metrics, t5, shown_ns);
    }
    assert_eq!(reader.after(10), [30]);
    assert_eq!(reader.after(0), [10, 30]);

    lock(&read_shared.shown_times).clear();
    lock(&unread_shared.shown_times).clear();
    for shown_ns in 1..=513 {
        let t5 = shown_ns + 3;
        ingest(&read_shared, &mut read_metrics, t5, shown_ns);
        ingest(&unread_shared, &mut unread_metrics, t5, shown_ns);
    }
    let times = reader.after(0);
    assert_eq!(times.len(), 512);
    assert_eq!(times.first(), Some(&2));
    assert_eq!(times.last(), Some(&513));
    assert_eq!(reader.after(510), [511, 512, 513]);
    assert!(read_metrics.windows.current().is_none());
    assert_eq!(
        format!("{:?}", read_metrics.totals),
        format!("{:?}", unread_metrics.totals),
        "taking history does not change totals when no measurement window exists"
    );

    assert_eq!(
        measured(true),
        measured(false),
        "taking history leaves totals and a measured window's figures unchanged"
    );
}

/// A wake that counts its calls.
fn counting(calls: &Arc<AtomicUsize>) -> Wake {
    let calls = Arc::clone(calls);
    Arc::new(move || {
        calls.fetch_add(1, Ordering::SeqCst);
    })
}

/// A wake that panics with a `Bomb` on every call.
fn exploding(drops: &Arc<AtomicUsize>) -> Wake {
    let drops = Arc::clone(drops);
    Arc::new(move || explode(&drops))
}

#[test]
fn a_wake_that_panics_with_such_a_payload_returns_and_leaves_the_queued_report() {
    let drops = counter();
    let shared = shared(exploding(&drops));
    shared.report(PresenterReport::FirstFrameQueued);
    assert_eq!(
        lock(&shared.reports).front(),
        Some(&PresenterReport::FirstFrameQueued),
        "the report was queued before the wake"
    );
    shared.wake();
    assert_eq!(drops.load(Ordering::SeqCst), 2, "each payload dropped once");
}

#[test]
fn a_render_panic_with_such_a_payload_is_still_unproven_stored_and_woken() {
    let drops = counter();
    let wakes = counter();
    let shared = shared(counting(&wakes));
    let quad_wakes = counter();
    let quads = MetalQuadSlot::new();
    quads.register_wake(counting(&quad_wakes));
    let payload = caught(Bomb {
        drops: Arc::clone(&drops),
        then: None,
    });

    let finished = catch_unwind(AssertUnwindSafe(|| {
        finish(&shared, Some(&quads), None, Err(payload));
    }));

    assert!(
        finished.is_ok(),
        "the payload's panic ended the thread early"
    );
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(
        *lock(&shared.result),
        Some(CleanupResult::Unproven {
            reason: PANICKED.to_owned()
        })
    );
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "the wake ran after the result"
    );
    quads.publish(MetalScene::new(1, None));
    assert_eq!(
        quad_wakes.load(Ordering::SeqCst),
        0,
        "the slot's wake was cleared"
    );
}

#[test]
fn a_render_thread_that_ended_normally_keeps_its_result() {
    let wakes = counter();
    let shared = shared(counting(&wakes));
    finish(&shared, None, None, Ok(CleanupResult::Proven));
    assert_eq!(*lock(&shared.result), Some(CleanupResult::Proven));
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
}

/// A presenter over a thread that has stored `stored` and then ends by a panic with a `Bomb`.
fn presenter_ended_by_a_bomb(
    stored: Option<CleanupResult>,
    drops: &Arc<AtomicUsize>,
) -> MetalPresenter {
    let shared = shared(Arc::new(|| {}));
    let thread = thread::spawn({
        let shared = Arc::clone(&shared);
        let drops = Arc::clone(drops);
        move || {
            *lock(&shared.result) = stored;
            explode(&drops)
        }
    });
    MetalPresenter {
        shared,
        #[cfg(feature = "test-support")]
        observer: Arc::new(Observer::new()),
        thread: Some(thread),
        ended: None,
    }
}

#[test]
fn poll_end_joins_a_thread_that_ended_by_such_a_panic_and_returns_its_stored_result() {
    let drops = counter();
    let stored = CleanupResult::Unproven {
        reason: PANICKED.to_owned(),
    };
    let mut presenter = presenter_ended_by_a_bomb(Some(stored.clone()), &drops);

    let ended = catch_unwind(AssertUnwindSafe(|| presenter.poll_end(BOUND)));

    assert_eq!(
        ended.ok(),
        Some(Some(stored.clone())),
        "poll_end unwound or returned nothing"
    );
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(
        presenter.poll_end(Duration::ZERO),
        Some(stored),
        "and it stays so"
    );
}

#[test]
fn poll_end_names_a_thread_that_ended_by_such_a_panic_before_storing_a_result() {
    let drops = counter();
    let mut presenter = presenter_ended_by_a_bomb(None, &drops);

    let ended = catch_unwind(AssertUnwindSafe(|| presenter.poll_end(BOUND)));

    assert_eq!(
        ended.ok(),
        Some(Some(CleanupResult::Unproven {
            reason: "the render thread ended without a cleanup result".to_owned()
        }))
    );
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}
