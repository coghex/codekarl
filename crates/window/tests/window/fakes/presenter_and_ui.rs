//! Fake presenter and fake UI link handles for `ck-window` integration tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// The presenter
// ---------------------------------------------------------------------------------------------

/// How the fake render thread ends.
#[derive(Clone)]
pub(crate) enum End {
    /// `poll_end` says this at once.
    At(CleanupResult),
    /// `poll_end` never observes the thread finished.
    Never,
}

pub(crate) struct FakePresenter {
    pub(crate) log: Log,
    pub(crate) start: Result<(), String>,
    pub(crate) reports: Arc<Mutex<VecDeque<PresenterReport>>>,
    pub(crate) end: End,
    pub(crate) taken: Arc<AtomicUsize>,
    pub(crate) notifier: Option<Arc<Notifier>>,
    /// Called inside `start`, to let a test act at that point.
    pub(crate) on_start: Option<Box<dyn FnOnce()>>,
    /// Called inside `request_stop`, to let a test act at the moment the application's presenter takes its end timestamp.
    pub(crate) on_stop: Option<Box<dyn FnOnce()>>,
    /// Panics in `take_report` the n-th time it is called (from 1).
    pub(crate) panic_on_take: Option<usize>,
    /// Reports the render thread publishes while it stops: queued by `request_stop`.
    pub(crate) at_stop: Vec<PresenterReport>,
    /// Reports it publishes inside the `poll_end` call that first runs, before that call answers (so, for
    /// `End::At`, in the very call that first returns finished).
    pub(crate) at_end: Vec<PresenterReport>,
    /// Once a stop was requested and the queue is empty, `take_report` hands out a first-frame report
    /// every time: a malformed presenter whose queue never ends.
    pub(crate) endless_after_stop: bool,
    pub(crate) started_with: Arc<Mutex<Option<(u32, WindowDesc, PixelSize)>>>,
    stopped: bool,
}

impl FakePresenter {
    pub(crate) fn new(log: &Log) -> Self {
        Self {
            log: Arc::clone(log),
            start: Ok(()),
            reports: Arc::new(Mutex::new(VecDeque::new())),
            end: End::At(CleanupResult::Proven),
            taken: Arc::new(AtomicUsize::new(0)),
            notifier: None,
            on_start: None,
            on_stop: None,
            panic_on_take: None,
            at_stop: Vec::new(),
            at_end: Vec::new(),
            endless_after_stop: false,
            started_with: Arc::new(Mutex::new(None)),
            stopped: false,
        }
    }
}

impl Drop for FakePresenter {
    fn drop(&mut self) {
        note(&self.log, "drop presenter");
    }
}

impl Presenter for FakePresenter {
    type Handles = u32;

    fn start(
        &mut self,
        handles: u32,
        desc: &WindowDesc,
        pixel_size: PixelSize,
    ) -> Result<(), String> {
        note(&self.log, "presenter.start");
        *lock(&self.started_with) = Some((handles, desc.clone(), pixel_size));
        if let Some(on_start) = self.on_start.take() {
            on_start();
        }
        self.start.clone()
    }

    fn set_clear(&mut self, rgb: [f32; 3]) {
        note(&self.log, format!("presenter.set_clear {rgb:?}"));
    }

    fn set_size(&mut self, points: (u32, u32), pixels: PixelSize) {
        note(
            &self.log,
            format!(
                "presenter.set_size {}x{} points {}x{} pixels",
                points.0, points.1, pixels.width, pixels.height
            ),
        );
    }

    fn request_redraw(&mut self) {
        note(&self.log, "presenter.request_redraw");
    }

    fn set_draw_every_refresh(&mut self, enabled: bool) {
        note(
            &self.log,
            format!("presenter.set_draw_every_refresh {enabled}"),
        );
    }

    fn take_report(&mut self) -> Option<PresenterReport> {
        let call = self.taken.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(self.panic_on_take != Some(call), "injected presenter panic");
        let mut report = lock(&self.reports).pop_front();
        if report.is_none() && self.endless_after_stop && self.stopped {
            report = Some(PresenterReport::FirstFrameQueued);
        }
        if report.is_none() {
            // An empty look is not a "take"; the counter is of reports handed out.
            self.taken.fetch_sub(1, Ordering::SeqCst);
        } else {
            note(&self.log, "presenter.report");
        }
        report
    }

    fn request_stop(&mut self) {
        note(&self.log, "presenter.request_stop");
        if let Some(act) = self.on_stop.take() {
            act();
        }
        self.stopped = true;
        lock(&self.reports).extend(self.at_stop.drain(..));
    }

    fn poll_end(&mut self, within: Duration) -> Option<CleanupResult> {
        note(&self.log, "presenter.poll_end");
        lock(&self.reports).extend(self.at_end.drain(..));
        match &self.end {
            End::At(result) => Some(result.clone()),
            End::Never => {
                thread::sleep(within.min(Duration::from_millis(2)));
                None
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The UI link
// ---------------------------------------------------------------------------------------------

/// Shared with the test, so it can read and steer the link while the loop owns it.
pub(crate) struct UiHandle {
    /// Every event accepted by `post`, in order.
    pub(crate) posts: Mutex<Vec<UiEvent>>,
    /// While set, every `post` is answered `Full`: the UI VM is busy and has no slot free. It frees one
    /// when it produces a result, which a test models with [`UiHandle::release_capacity`].
    pub(crate) blocked: AtomicBool,
    pub(crate) post_attempts: AtomicUsize,
    /// Number of update posts that should be refused before capacity is available.
    pub(crate) full_update_posts: AtomicUsize,
    /// Number of close posts that should be refused before capacity is available.
    pub(crate) full_close_posts: AtomicUsize,
    pub(crate) disconnected: AtomicBool,
    pub(crate) disconnect_on_post: AtomicBool,
    pub(crate) answers: Mutex<VecDeque<UiAnswer>>,
    /// Answers to give, in order, to each `CloseRequested` that is posted.
    pub(crate) close_answers: Mutex<VecDeque<Answer>>,
    /// Answers to give, in order, to each paced update that is posted.
    pub(crate) update_answers: Mutex<VecDeque<Answer>>,
    pub(crate) answers_taken: AtomicUsize,
    /// Answers taken for paced updates (an update is outstanding while more were posted than answered).
    pub(crate) answered_updates: AtomicUsize,
    /// Every input tick the link consumed, in order.
    pub(crate) ticks: Mutex<Vec<InputTick>>,
    /// While set, the next `input` call fails with this message (and records no tick).
    pub(crate) input_failure: Mutex<Option<String>>,
    notifier: Arc<Notifier>,
    log: Log,
}

impl UiHandle {
    pub(crate) fn new(notifier: &Arc<Notifier>, log: &Log) -> Arc<Self> {
        Arc::new(Self {
            posts: Mutex::new(Vec::new()),
            blocked: AtomicBool::new(false),
            post_attempts: AtomicUsize::new(0),
            full_update_posts: AtomicUsize::new(0),
            full_close_posts: AtomicUsize::new(0),
            disconnected: AtomicBool::new(false),
            disconnect_on_post: AtomicBool::new(false),
            answers: Mutex::new(VecDeque::new()),
            close_answers: Mutex::new(VecDeque::new()),
            update_answers: Mutex::new(VecDeque::new()),
            answers_taken: AtomicUsize::new(0),
            answered_updates: AtomicUsize::new(0),
            ticks: Mutex::new(Vec::new()),
            input_failure: Mutex::new(None),
            notifier: Arc::clone(notifier),
            log: Arc::clone(log),
        })
    }

    /// Queues an answer and wakes the loop, as the UI link's result wake does.
    pub(crate) fn answer(&self, event: UiEvent, answer: Answer) {
        lock(&self.answers).push_back(UiAnswer { event, answer });
        self.notifier.wake();
    }

    /// The UI VM produced a result: a slot is free, and the result wake reaches the notifier.
    pub(crate) fn release_capacity(&self) {
        self.blocked.store(false, Ordering::SeqCst);
        self.notifier.wake();
    }

    pub(crate) fn posted(&self) -> Vec<UiEvent> {
        lock(&self.posts).clone()
    }

    /// The input ticks consumed so far.
    pub(crate) fn ticks(&self) -> Vec<InputTick> {
        lock(&self.ticks).clone()
    }
}

pub(crate) struct FakeUi(pub(crate) Arc<UiHandle>);

impl UiLink for FakeUi {
    fn post(&mut self, event: UiEvent) -> Result<(), PostError> {
        let ui = &self.0;
        ui.post_attempts.fetch_add(1, Ordering::SeqCst);
        if ui.disconnect_on_post.load(Ordering::SeqCst) {
            return Err(PostError::Disconnected);
        }
        if ui.blocked.load(Ordering::SeqCst) {
            return Err(PostError::Full);
        }
        let scripted_full = match &event {
            UiEvent::CloseRequested { .. } => Some(&ui.full_close_posts),
            UiEvent::Update(_) => Some(&ui.full_update_posts),
            UiEvent::Opened => None,
        };
        if scripted_full.is_some_and(|remaining| {
            remaining
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    left.checked_sub(1)
                })
                .is_ok()
        }) {
            return Err(PostError::Full);
        }
        lock(&ui.posts).push(event.clone());
        note(&ui.log, format!("ui.post {event:?}"));
        let scripted = match &event {
            UiEvent::CloseRequested { .. } => lock(&ui.close_answers).pop_front(),
            UiEvent::Update(_) => lock(&ui.update_answers).pop_front(),
            UiEvent::Opened => None,
        };
        if let Some(answer) = scripted {
            ui.answer(event, answer);
        }
        Ok(())
    }

    fn input(&mut self, tick: &InputTick) -> Result<(), String> {
        if let Some(message) = lock(&self.0.input_failure).take() {
            return Err(message);
        }
        lock(&self.0.ticks).push(tick.clone());
        note(&self.0.log, format!("ui.input dt={:?}", tick.dt));
        Ok(())
    }

    fn take_answer(&mut self) -> Option<UiAnswer> {
        let answer = lock(&self.0.answers).pop_front();
        if let Some(taken) = &answer {
            self.0.answers_taken.fetch_add(1, Ordering::SeqCst);
            if matches!(taken.event, UiEvent::Update(_)) {
                self.0.answered_updates.fetch_add(1, Ordering::SeqCst);
            }
        }
        answer
    }

    fn is_disconnected(&self) -> bool {
        self.0.disconnected.load(Ordering::SeqCst)
    }
}
