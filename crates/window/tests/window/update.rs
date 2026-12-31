//! Paced UI updates use a fake monotonic clock and the same loop/backend seams as production.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, atomic::AtomicU64};
use std::thread;
use std::time::{Duration, Instant};

use ck_input::Bindings;
use ck_window::{
    Answer, Clock, CloseSource, LoopEnd, LoopMetrics, LoopSettings, MetricsWindow, NativeEvent,
    PixelSize, PointerEvent, PointerPosition, PresenterReport, UiAnswer, UiEvent, UpdateEvent,
    UpdateSettings, Wait, WindowDesc,
};

use crate::fakes::{DEADLINE, Rig, lock, owned, scenario};

#[path = "update/control_and_close.rs"]
mod control_and_close;
#[path = "update/scheduling.rs"]
mod scheduling;
#[path = "update/ticks_and_resize.rs"]
mod ticks_and_resize;
#[path = "update/typed.rs"]
mod typed;

#[derive(Clone)]
struct FakeClock {
    base: Instant,
    nanos: Arc<AtomicU64>,
}

impl FakeClock {
    fn new() -> Self {
        Self {
            base: Instant::now(),
            nanos: Arc::new(AtomicU64::new(0)),
        }
    }

    fn set(&self, at: Instant) {
        let nanos = at.saturating_duration_since(self.base).as_nanos();
        self.nanos.store(
            u64::try_from(nanos).expect("test instant fits"),
            Ordering::SeqCst,
        );
    }

    fn after(&self, duration: Duration) -> Instant {
        self.base.checked_add(duration).expect("test instant fits")
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.base
            .checked_add(Duration::from_nanos(self.nanos.load(Ordering::SeqCst)))
            .expect("test clock instant fits")
    }
}

fn extract_updates(posts: &[UiEvent]) -> Vec<UpdateEvent> {
    posts
        .iter()
        .filter_map(|event| match event {
            UiEvent::Update(update) => Some(update.clone()),
            _ => None,
        })
        .collect()
}

fn configure_updates(
    rig: &mut Rig,
    clock: &FakeClock,
    rate: u32,
    max_delta: Duration,
) -> ck_window::UpdateControl {
    let settings = UpdateSettings::new(rate, max_delta).expect("valid update settings");
    let control = settings.control();
    control.set(true);
    rig.settings = LoopSettings::default().with_updates(settings);
    rig.backend.deadline_supported = true;
    let clock = clock.clone();
    rig.backend.deadline_hook = Some(Box::new(move |deadline| clock.set(deadline)));
    lock(&rig.presenter.reports).push_back(PresenterReport::FirstFrameQueued);
    control
}

fn quit_after_updates(rig: &mut Rig, count: usize) {
    let ui = Arc::clone(&rig.ui);
    let quit = Arc::clone(&rig.quit);
    let notifier = Arc::clone(&rig.notifier);
    rig.backend.hook = Some(Box::new(move |_| {
        if extract_updates(&ui.posted()).len() >= count {
            quit.store(true, Ordering::SeqCst);
            notifier.wake();
        }
    }));
}

/// The fake clock follows deadlines while no update is outstanding, but stops once `freeze_after_updates` have been posted.
/// Before that, it waits for the test to move it while an update is outstanding, as a held UI would hold the real clock's progress.
fn hold_the_clock_for_updates(rig: &mut Rig, clock: &FakeClock, freeze_after_updates: usize) {
    let ui = Arc::clone(&rig.ui);
    let clock = clock.clone();
    rig.backend.deadline_hook = Some(Box::new(move |deadline| {
        let updates = extract_updates(&ui.posted()).len();
        let answered = ui.answered_updates.load(Ordering::SeqCst);
        if updates < freeze_after_updates && updates <= answered {
            clock.set(deadline);
        }
    }));
}

fn wait_for_update(ui: &crate::fakes::UiHandle, ordinal: usize) -> UpdateEvent {
    let deadline = Instant::now() + DEADLINE;
    loop {
        if let Some(update) = extract_updates(&ui.posted()).get(ordinal - 1).cloned() {
            return update;
        }
        assert!(Instant::now() < deadline, "update {ordinal} was not posted");
        thread::yield_now();
    }
}

// ---------------------------------------------------------------------------------------------
// The input tick (milestone 8, slice 0): its own cursor on the update grid, independent of the UI
// ---------------------------------------------------------------------------------------------

/// Quits the loop at the first pump that finds `count` input ticks consumed.
fn quit_after_ticks(rig: &mut Rig, count: usize) {
    let ui = Arc::clone(&rig.ui);
    let quit = Arc::clone(&rig.quit);
    let notifier = Arc::clone(&rig.notifier);
    rig.backend.hook = Some(Box::new(move |_| {
        if ui.ticks().len() >= count {
            quit.store(true, Ordering::SeqCst);
            notifier.wake();
        }
    }));
}

fn left_press() -> NativeEvent {
    NativeEvent::Key {
        key: ck_window::Key::ArrowLeft,
        down: true,
        repeat: false,
    }
}
