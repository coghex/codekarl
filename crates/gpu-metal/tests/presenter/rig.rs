use super::{
    Arc, AtomicBool, AtomicU64, AtomicUsize, Backend, CleanupResult, CocoaBackend, Duration,
    Instant, MetalPresenter, Mutex, Observer, Ordering, PresenterReport, TestHooks, WindowDesc,
    c_void, ck_t_install_input_filter, ck_t_set_rig_layer, ck_t_start_typist, presented, thread,
    typing,
};

pub(super) const BOUND: Duration = Duration::from_secs(10);

pub(super) struct Rig {
    pub(super) backend: CocoaBackend,
    pub(super) layer: *mut c_void,
    pub(super) pixels: (u32, u32),
    /// Set when a presenter may still be using the layer (an unproven end): the window is then left to
    /// the process's end.
    pub(super) keep_alive: bool,
}

impl Rig {
    pub(super) fn open() -> Self {
        let mut backend = CocoaBackend::new().expect("the backend is created on the main thread");
        // SAFETY: main thread; installs one local monitor, once, before the first window.
        unsafe { ck_t_install_input_filter() };
        if typing() {
            // SAFETY: main thread, after the filter; starts one thread that only posts events.
            unsafe { ck_t_start_typist() };
        }
        let created = backend
            .create_window(&WindowDesc {
                title: "Codekarl presenter test".to_owned(),
                width: 200,
                height: 150,
                clear: [0.0; 3],
                ..WindowDesc::default()
            })
            .expect("the window is created (a desktop session is required)");
        let mut rig = Self {
            layer: created.handles.layer(),
            pixels: (created.pixel_size.width, created.pixel_size.height),
            backend,
            keep_alive: false,
        };
        // SAFETY: the Cocoa window owns this live layer for the rig's lifetime; the test-support archive
        // only compares the pointer while reporting this worker's diagnostics.
        unsafe { ck_t_set_rig_layer(rig.layer) };
        rig.pump_for(Duration::from_millis(300));
        rig
    }

    /// One pass of the loop: close events are ignored, never acted on.
    pub(super) fn pump_once(&mut self) {
        self.backend
            .pump(&mut |_event| {}, ck_window::Wait::Poll, 64);
        thread::sleep(Duration::from_millis(2));
    }

    pub(super) fn pump_for(&mut self, within: Duration) {
        let end = Instant::now() + within;
        while Instant::now() < end {
            self.pump_once();
        }
    }

    /// Pumps until `done` holds; `false` when `within` passed first.
    pub(super) fn pump_until(&mut self, within: Duration, mut done: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + within;
        loop {
            if done() {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            self.pump_once();
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if !self.keep_alive {
            self.backend.destroy_window();
            self.backend.terminate();
        }
    }
}

/// What a case watches of a presenter.
pub(super) struct Probes {
    pub(super) wakes: Arc<AtomicUsize>,
    pub(super) frames: Arc<AtomicU64>,
    pub(super) observer: Arc<Observer>,
    pub(super) log: Arc<Mutex<Vec<[f32; 3]>>>,
    pub(super) started: Arc<AtomicBool>,
}

impl Probes {
    pub(super) fn new() -> Self {
        Self {
            wakes: Arc::new(AtomicUsize::new(0)),
            frames: Arc::new(AtomicU64::new(0)),
            observer: Arc::new(Observer::new()),
            log: Arc::new(Mutex::new(Vec::new())),
            started: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn hooks(&self) -> TestHooks {
        TestHooks {
            frames: Some(Arc::clone(&self.frames)),
            observer: Some(Arc::clone(&self.observer)),
            clear_log: Some(Arc::clone(&self.log)),
            thread_started: Some(Arc::clone(&self.started)),
            ..TestHooks::default()
        }
    }

    pub(super) fn wake(&self) -> Arc<dyn Fn() + Send + Sync> {
        let wakes = Arc::clone(&self.wakes);
        Arc::new(move || {
            wakes.fetch_add(1, Ordering::SeqCst);
        })
    }

    pub(super) fn frames(&self) -> u64 {
        self.frames.load(Ordering::SeqCst)
    }

    pub(super) fn start(
        &self,
        rig: &Rig,
        hooks: TestHooks,
    ) -> Result<MetalPresenter, ck_gpu_metal::Error> {
        // SAFETY: `rig.layer` is the live `CAMetalLayer` of the rig's window, which `Rig` keeps (it
        // is destroyed only when the rig drops, after every presenter of a case ended `Proven`, or it
        // is left alone by `keep_alive`).
        unsafe {
            MetalPresenter::start_with_test_hooks(
                rig.layer,
                rig.pixels,
                [0.1, 0.2, 0.3],
                self.wake(),
                hooks,
            )
        }
    }

    pub(super) fn start_ok(&self, rig: &Rig, hooks: TestHooks) -> MetalPresenter {
        self.start(rig, hooks).expect("the presenter starts")
    }
}

/// Collects the reports a presenter made, pumping the window meanwhile.
pub(super) fn reports_until(
    rig: &mut Rig,
    presenter: &MetalPresenter,
    reports: &mut Vec<PresenterReport>,
    wanted: usize,
) -> bool {
    rig.pump_until(BOUND, || {
        while let Some(report) = presenter.take_report() {
            reports.push(report);
        }
        reports.len() >= wanted
    })
}

/// Stops the presenter and waits (bounded, pumping) for its end.
pub(super) fn end(rig: &mut Rig, presenter: &mut MetalPresenter) -> CleanupResult {
    presenter.request_stop();
    let mut result = None;
    assert!(
        rig.pump_until(BOUND, || {
            result = presenter.poll_end(Duration::ZERO);
            result.is_some()
        }),
        "the presenter never ended"
    );
    result.expect("a result")
}

/// Lets the pending presentations arrive before a case that is not about the stop stops its presenter (bounded, pumping): the
/// teardown proves every presented handler against its own deadline, and the display can answer the window's first drawable later
/// than that when the owner is active (CK-173). A presentation that never arrives fails here, named; the `Proven` assertion that
/// follows is unchanged. Cases about the teardown with presentations pending (a held or delayed token, a short budget) do not use it.
pub(super) fn await_presented(rig: &mut Rig, observer: &Observer) {
    let mut last = presented::Counts {
        acquired: 0,
        answered: 0,
    };
    let answered = rig.pump_until(BOUND, || {
        // Answered first: a drawable acquired in between only makes the look more cautious.
        let answered = observer.presented_handlers_run();
        last = presented::Counts {
            acquired: observer.drawables_acquired(),
            answered,
        };
        presented::presentation(last) == presented::Presentation::Answered
    });
    assert!(answered, "{}", presented::never_answered(last, BOUND));
}

pub(super) fn near(a: u8, b: u8) -> bool {
    a.abs_diff(b) <= 1
}
