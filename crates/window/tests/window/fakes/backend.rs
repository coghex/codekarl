//! Fake window backend modeling capped and draining pump contracts.

use super::*;

// ---------------------------------------------------------------------------------------------
// The backend
// ---------------------------------------------------------------------------------------------

/// A `pump` call as the loop made it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PumpCall {
    /// Which pump this is, from 1.
    pub(crate) index: usize,
    pub(crate) wait: Wait,
    pub(crate) cap: usize,
    /// A timed wait's absolute monotonic deadline.
    pub(crate) deadline: Option<Instant>,
}

pub(crate) struct FakeBackend {
    pub(crate) log: Log,
    pub(crate) native: Arc<Native>,
    /// Scripted batches: one is delivered per pump (a capped pump leaves the rest at the front).
    pub(crate) script: VecDeque<Vec<NativeEvent>>,
    /// A draining backend delivers the whole batch whatever the cap.
    pub(crate) draining: bool,
    pub(crate) deadline_supported: bool,
    pub(crate) deadline_hook: Option<Box<dyn FnMut(Instant)>>,
    pub(crate) create: Result<(), String>,
    pub(crate) hook: Option<PumpHook>,
    /// Report the coherent mode geometry and emulate fullscreen drawable-only resizes.
    pub(crate) report_mode_sizes: bool,
    current_mode: Option<ck_window::ModeLayout>,
    pub(crate) notifier: Option<Arc<Notifier>>,
    pub(crate) pumps: Arc<Mutex<Vec<PumpCall>>>,
    /// How many events each pump delivered.
    pub(crate) delivered: Arc<Mutex<Vec<usize>>>,
    in_pump: Arc<AtomicBool>,
    /// A `pump(UntilEvent)` that waited the whole bound without any event or wake.
    pub(crate) timed_out: Arc<AtomicBool>,
    pub(crate) created_with: Arc<Mutex<Option<WindowDesc>>>,
}

impl FakeBackend {
    pub(crate) fn new(log: &Log) -> Self {
        Self {
            log: Arc::clone(log),
            native: Arc::new(Native::default()),
            script: VecDeque::new(),
            draining: false,
            deadline_supported: false,
            deadline_hook: None,
            create: Ok(()),
            hook: None,
            report_mode_sizes: false,
            current_mode: None,
            notifier: None,
            pumps: Arc::new(Mutex::new(Vec::new())),
            delivered: Arc::new(Mutex::new(Vec::new())),
            in_pump: Arc::new(AtomicBool::new(false)),
            timed_out: Arc::new(AtomicBool::new(false)),
            created_with: Arc::new(Mutex::new(None)),
        }
    }

    fn teardown_call(&self, what: &str) {
        assert!(
            !self.in_pump.load(Ordering::SeqCst),
            "{what} was called from inside pump"
        );
        let state = self.notifier.as_ref().map_or_else(String::new, |notifier| {
            format!(" notifier={:?}", notifier.state())
        });
        note(&self.log, format!("backend.{what}{state}"));
    }
}

impl Drop for FakeBackend {
    fn drop(&mut self) {
        note(&self.log, "drop backend");
    }
}

impl Backend for FakeBackend {
    type Handles = u32;

    fn main_screen(&mut self) -> ScreenSnapshot {
        note(&self.log, "backend.main_screen");
        ScreenSnapshot::unlimited()
    }

    fn create_window(&mut self, desc: &WindowDesc) -> Result<CreatedWindow<u32>, String> {
        note(&self.log, "backend.create_window");
        *lock(&self.created_with) = Some(desc.clone());
        match &self.create {
            Ok(()) => Ok(CreatedWindow {
                handles: 7,
                pixel_size: PixelSize {
                    width: desc.width * 2,
                    height: desc.height * 2,
                },
            }),
            Err(message) => Err(message.clone()),
        }
    }

    fn resize_window(&mut self, points: (u32, u32)) {
        note(&self.log, format!("backend.resize_window {points:?}"));
    }

    fn resize_window_pixels(&mut self, points: (u32, u32), pixels: PixelSize) {
        let Some(layout) = self.current_mode else {
            note(
                &self.log,
                format!("backend.resize_window_pixels {points:?} {pixels:?}"),
            );
            return;
        };
        match layout.mode.resize_action() {
            ck_window::ResizeAction::Window => self.resize_window(points),
            ck_window::ResizeAction::Ignore => {
                note(&self.log, "backend.resize_ignored_windowed_fullscreen");
            }
            ck_window::ResizeAction::Drawable => {
                let resized = ck_window::WindowMode::Fullscreen.layout(
                    layout.outer_points,
                    layout.outer_points,
                    (pixels.width, pixels.height),
                );
                note(
                    &self.log,
                    format!(
                        "backend.resize_drawable {:?} -> {:?}",
                        layout.pixels, resized.pixels
                    ),
                );
                self.current_mode = Some(resized);
                if self.report_mode_sizes {
                    self.script.push_back(vec![NativeEvent::SizeChanged {
                        points: resized.points,
                        pixels,
                    }]);
                }
            }
        }
    }

    fn set_mode(&mut self, layout: ck_window::ModeLayout) {
        self.current_mode = Some(layout);
        note(&self.log, format!("backend.set_mode {layout:?}"));
        if self.report_mode_sizes {
            self.script.push_back(vec![NativeEvent::SizeChanged {
                points: layout.points,
                pixels: PixelSize {
                    width: layout.pixels.0,
                    height: layout.pixels.1,
                },
            }]);
        }
    }

    fn wake_target(&self) -> Arc<dyn NativeWake> {
        note(&self.log, "backend.wake_target");
        Arc::clone(&self.native) as Arc<dyn NativeWake>
    }

    fn pump(&mut self, events: &mut dyn FnMut(NativeEvent), wait: Wait, cap: usize) {
        self.pump_inner(events, wait, cap, None);
    }

    fn supports_deadline(&self) -> bool {
        self.deadline_supported
    }

    fn pump_until(&mut self, events: &mut dyn FnMut(NativeEvent), deadline: Instant, cap: usize) {
        assert!(
            self.deadline_supported,
            "timed wait used without capability"
        );
        if let Some(hook) = &mut self.deadline_hook {
            hook(deadline);
        }
        self.pump_inner(events, Wait::UntilEvent, cap, Some(deadline));
    }

    fn set_text_input(&mut self, enabled: bool) {
        note(&self.log, format!("backend.set_text_input {enabled}"));
    }

    fn destroy_window(&mut self) {
        self.teardown_call("destroy_window");
    }

    fn terminate(&mut self) {
        self.teardown_call("terminate");
    }
}

impl FakeBackend {
    fn pump_inner(
        &mut self,
        events: &mut dyn FnMut(NativeEvent),
        wait: Wait,
        cap: usize,
        deadline: Option<Instant>,
    ) {
        let index = {
            let mut pumps = lock(&self.pumps);
            let index = pumps.len() + 1;
            pumps.push(PumpCall {
                index,
                wait,
                cap,
                deadline,
            });
            index
        };
        self.in_pump.store(true, Ordering::SeqCst);
        note(&self.log, format!("backend.pump enter #{index} {wait:?}"));
        if let Some(hook) = &mut self.hook {
            hook(&PumpCall {
                index,
                wait,
                cap,
                deadline,
            });
        }
        let mut delivered = 0;
        // Scripted events first: a batch per pump, capped unless the backend drains.
        if let Some(batch) = self.script.pop_front() {
            let take = if self.draining {
                batch.len()
            } else {
                batch.len().min(cap)
            };
            let (now, later) = batch.split_at(take);
            for event in now {
                events(*event);
                delivered += 1;
            }
            if !later.is_empty() {
                self.script.push_front(later.to_vec());
            }
        }
        // Events a test pushed, under the same rule.
        loop {
            let next = {
                let mut state = lock(&self.native.state);
                if !self.draining && delivered >= cap {
                    None
                } else {
                    state.pushed.pop_front()
                }
            };
            let Some(event) = next else { break };
            events(event);
            delivered += 1;
        }
        if wait == Wait::UntilEvent && delivered == 0 {
            if deadline.is_some() {
                let mut state = lock(&self.native.state);
                if state.queued_wake {
                    state.queued_wake = false;
                } else if let Some(event) = state.pushed.pop_front() {
                    drop(state);
                    events(event);
                    delivered += 1;
                }
            } else {
                self.sleep_until_event_or_wake(events, &mut delivered);
            }
        }
        lock(&self.delivered).push(delivered);
        note(&self.log, format!("backend.pump exit #{index}"));
        self.in_pump.store(false, Ordering::SeqCst);
    }

    /// `pump(UntilEvent)` with nothing delivered: returns at once if a wake is queued (sticky), else sleeps
    /// until an event or a wake, for at most [`BOUND`].
    fn sleep_until_event_or_wake(
        &self,
        events: &mut dyn FnMut(NativeEvent),
        delivered: &mut usize,
    ) {
        let give_up = Instant::now() + BOUND;
        let mut announced = false;
        let mut state = lock(&self.native.state);
        loop {
            if state.queued_wake {
                state.queued_wake = false;
                return;
            }
            if let Some(event) = state.pushed.pop_front() {
                drop(state);
                events(event);
                *delivered += 1;
                return;
            }
            if !announced {
                announced = true;
                note(&self.log, "backend.pump sleeping");
                *lock(&self.native.sleeping) += 1;
                self.native.slept.notify_all();
            }
            let left = give_up.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.timed_out.store(true, Ordering::SeqCst);
                return;
            }
            state = self
                .native
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}
