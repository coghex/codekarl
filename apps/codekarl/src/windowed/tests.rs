//! The windowed run, with real Lua VMs and the fake backend and presenter (`crate::fakes`): the end
//! mapping, the lazy backend and the resource latch, the late callback failures, and the UI link's
//! disconnection rules (the final-wake regression is proven with gates, not sleeps).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError};
use std::thread;

use ck_lua::HostFunction;
use ck_window::{
    Backend, CreatedWindow, ModeLayout, NativeEvent, NativeWake, PixelSize, ScreenSnapshot,
    UiEvent, Wait, WindowDesc, WindowMode,
};

use super::*;
use crate::fakes::{
    BackendScript, End, FakeBackend, FakePresenter, PresenterScript, Recorder, vector_recorder,
};
use crate::testing::{Extras, Gate, Harness, WINDOW};

#[derive(Debug, PartialEq, Eq)]
enum ForwardedCall {
    SetMode(ModeLayout),
    ResizePoints((u32, u32)),
    ResizePixels((u32, u32), PixelSize),
    SetTextInput(bool),
}

struct RecordingBackend(Rc<RefCell<Vec<ForwardedCall>>>);

impl Backend for RecordingBackend {
    type Handles = ();

    fn main_screen(&mut self) -> ScreenSnapshot {
        ScreenSnapshot::unlimited()
    }

    fn create_window(&mut self, _desc: &WindowDesc) -> Result<CreatedWindow<()>, String> {
        Ok(CreatedWindow {
            handles: (),
            pixel_size: PixelSize {
                width: 1,
                height: 1,
            },
        })
    }

    fn wake_target(&self) -> Arc<dyn NativeWake> {
        struct Wake;
        impl NativeWake for Wake {
            fn wake(&self) {}
        }
        Arc::new(Wake)
    }

    fn pump(&mut self, _events: &mut dyn FnMut(NativeEvent), _wait: Wait, _cap: usize) {}

    fn resize_window(&mut self, points: (u32, u32)) {
        self.0
            .borrow_mut()
            .push(ForwardedCall::ResizePoints(points));
    }

    fn resize_window_pixels(&mut self, points: (u32, u32), pixels: PixelSize) {
        self.0
            .borrow_mut()
            .push(ForwardedCall::ResizePixels(points, pixels));
    }

    fn set_mode(&mut self, layout: ModeLayout) {
        self.0.borrow_mut().push(ForwardedCall::SetMode(layout));
    }

    fn set_text_input(&mut self, enabled: bool) {
        self.0
            .borrow_mut()
            .push(ForwardedCall::SetTextInput(enabled));
    }

    fn destroy_window(&mut self) {}

    fn terminate(&mut self) {}
}

/// What a run did.
struct Outcome {
    end: RunEnd,
    events: Vec<String>,
    latch_during_make: Option<bool>,
}

/// Runs the windowed code over the fakes.
fn run_with(
    harness: &Harness,
    backend: BackendScript,
    presenter: PresenterScript,
    latch: &ResourceLatch,
    drain: Duration,
) -> Outcome {
    run_hooked(harness, backend, presenter, latch, drain, |_| {})
}

fn run_hooked(
    harness: &Harness,
    backend: BackendScript,
    presenter: PresenterScript,
    latch: &ResourceLatch,
    drain: Duration,
    hook: impl FnOnce(&mut FakeBackend),
) -> Outcome {
    run_hooked_in(
        &harness.env(),
        harness,
        backend,
        presenter,
        latch,
        drain,
        hook,
    )
}

/// `run_hooked` with the run environment the caller made (its loop settings, for one).
fn run_hooked_in(
    env: &RunEnv,
    harness: &Harness,
    backend: BackendScript,
    presenter: PresenterScript,
    latch: &ResourceLatch,
    drain: Duration,
    hook: impl FnOnce(&mut FakeBackend),
) -> Outcome {
    let (record, events) = vector_recorder();
    let seen = Cell::new(None);
    let make = {
        let record: Recorder = Arc::clone(&record);
        let seen = &seen;
        move || {
            seen.set(Some(latch.is_set()));
            let mut made = FakeBackend::new(backend, record);
            hook(&mut made);
            Ok(made)
        }
    };
    let presenter = FakePresenter::new(Arc::clone(&harness.notifier), presenter, record);
    let end = run_window(env, make, presenter, latch, drain);
    let events = events
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    Outcome {
        end,
        events,
        latch_during_make: seen.get(),
    }
}

fn ok_run(harness: &Harness, latch: &ResourceLatch) -> Outcome {
    run_with(
        harness,
        BackendScript::default(),
        PresenterScript::default(),
        latch,
        DRAIN,
    )
}

fn failed(end: &RunEnd) -> &str {
    match end {
        RunEnd::Failed(message) => message,
        other => panic!("expected a failed run, got {other:?}"),
    }
}

/// A host function that blocks until the gate opens.
fn wait_for(gate: &Arc<Gate>) -> HostFunction {
    let gate = Arc::clone(gate);
    Arc::new(move |_| {
        gate.wait();
        Ok(Vec::new())
    })
}

mod close_and_panic;
mod drain_and_teardown;
mod frame_updates;
mod lifecycle_and_failures;

use self::close_and_panic::panic_function;
use self::frame_updates::updating_env;
