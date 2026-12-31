//! The input tick in the application (milestone 8, slice 0): the map and the time controls take the input at the tick, with the UI VM held
//! mid-callback; the UI's share is the bounded stash, delivered by the next accepted post.
//!
//! A real UI VM is held by a test-only host function that waits on a gate the test opens. Nothing sleeps for a delay: every wait is on an
//! observed state, bounded.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ck_input::{Bindings, CaptureOutcome, CaptureResult, Mapper, POINTER_CAPACITY};
use ck_lua::{ConfigValue, HostFunction};
use ck_window::{
    ActionSnapshot, InputSnapshot, InputTick, PixelRequest, PixelSize, PointerEvent, PostError,
    ScrollUnit, SizeUnit, Transition, UiEvent, UiLink, UpdateEvent, WindowDesc, WindowMetrics,
};

use super::*;
use crate::frame_api::FrameRegistration;
use crate::game::controls::{Control, SimControls};
use crate::game::core::Message;
use crate::game::slot::SimSlot;
use crate::testing::{Extras, Gate, Harness, VM_WAIT, WINDOW, frame_extension};

fn action(name: &str, held: bool, pressed: bool, released: bool) -> ActionSnapshot {
    ActionSnapshot {
        name: name.to_owned(),
        held,
        pressed,
        released,
    }
}

fn edge(name: &str, edge: Edge) -> Transition {
    Transition {
        action: name.to_owned(),
        edge,
    }
}

pub(super) fn metrics() -> WindowMetrics {
    WindowMetrics {
        points: (400, 320),
        pixels: PixelSize {
            width: 800,
            height: 640,
        },
    }
}

/// The action names of the run, all idle.
const NAMES: [&str; 8] = [
    "map_pan_left",
    "map_pan_right",
    "map_zoom_in",
    "map_zoom_out",
    "other",
    "time_pause",
    "x",
    "y",
];

/// A snapshot with every action idle, to be edited.
pub(super) fn idle() -> InputSnapshot {
    InputSnapshot {
        sequence: 1,
        actions: NAMES
            .iter()
            .map(|name| action(name, false, false, false))
            .collect(),
        transitions: Vec::new(),
        overflow: false,
        reset: false,
        overflow_count: 0,
        pointer_events: Vec::new(),
        pointer_position: None,
        pointer_held: false,
        pointer_overflow: false,
        typed: Vec::new(),
        typed_lost: false,
        typed_epoch: 0,
        capture: None,
    }
}

/// Sets one action of `input`.
fn with(
    mut input: InputSnapshot,
    name: &str,
    held: bool,
    pressed: bool,
    released: bool,
) -> InputSnapshot {
    let entry = input
        .actions
        .iter_mut()
        .find(|entry| entry.name == name)
        .expect("a known action");
    entry.held = held;
    entry.pressed = pressed;
    entry.released = released;
    input
}

pub(super) fn tick(input: InputSnapshot) -> InputTick {
    InputTick {
        dt: Duration::from_millis(16),
        mode: ck_window::WindowMode::Windowed,
        metrics: metrics(),
        input,
    }
}

pub(super) fn update(sequence: u64) -> UiEvent {
    UiEvent::Update(UpdateEvent {
        sequence,
        elapsed: Duration::from_millis(16),
        dt: Duration::from_millis(16),
        metrics: metrics(),
    })
}

/// The next answer, within a bound.
pub(super) fn answer(link: &mut CodekarlUi) -> UiAnswer {
    let give_up = Instant::now() + VM_WAIT;
    loop {
        if let Some(answer) = link.take_answer() {
            return answer;
        }
        assert!(Instant::now() < give_up, "no answer in time");
        thread::sleep(Duration::from_millis(1));
    }
}

/// What a `frame_update` callback was given, in order.
pub(super) type Tables = Arc<Mutex<Vec<ConfigValue>>>;

pub(super) fn field<'a>(table: &'a ConfigValue, name: &str) -> &'a ConfigValue {
    let ConfigValue::Table(fields) = table else {
        panic!("a table: {table:?}");
    };
    &fields[name]
}

fn transitions_of(table: &ConfigValue) -> Vec<(String, String)> {
    let items = match field(table, "transitions") {
        ConfigValue::Array(items) => items.clone(),
        // An empty Lua table has no array form once it crosses the VM.
        ConfigValue::Table(fields) if fields.is_empty() => Vec::new(),
        other => panic!("an array: {other:?}"),
    };
    items
        .iter()
        .map(|item| {
            let (ConfigValue::String(name), ConfigValue::String(kind)) =
                (field(item, "action"), field(item, "kind"))
            else {
                panic!("strings");
            };
            (name.clone(), kind.clone())
        })
        .collect()
}

fn flags_of(table: &ConfigValue, name: &str) -> (bool, bool, bool) {
    let actions = field(table, "actions");
    let item = field(actions, name);
    let flag = |key: &str| matches!(field(item, key), ConfigValue::Bool(true));
    (flag("held"), flag("pressed"), flag("released"))
}

fn flag(table: &ConfigValue, name: &str) -> bool {
    matches!(field(table, name), ConfigValue::Bool(true))
}

/// A UI VM whose `frame_update` records its table and then holds on the gate; `entered` says a callback is running.
struct Held {
    harness: Harness,
    gate: Arc<Gate>,
    entered: Arc<AtomicBool>,
    tables: Tables,
}

fn held_ui() -> Held {
    let gate = Gate::new();
    let entered = Arc::new(AtomicBool::new(false));
    let tables: Tables = Arc::default();
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        let entered = Arc::clone(&entered);
        Arc::new(move |_| {
            entered.store(true, Ordering::SeqCst);
            gate.wait();
            Ok(Vec::new())
        })
    };
    let record: HostFunction = {
        let tables = Arc::clone(&tables);
        Arc::new(move |arguments| {
            if let Some(Some(value)) = arguments.first() {
                tables
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    let harness = Harness::new(
        "frame.on_update(function(f) window.record(f) window.hold() end)",
        Extras {
            functions: vec![("hold", hold), ("record", record)],
            extensions: vec![frame_extension()],
            ..Extras::default()
        },
    );
    Held {
        harness,
        gate,
        entered,
        tables,
    }
}

pub(super) fn wait_entered(entered: &AtomicBool) {
    let give_up = Instant::now() + Duration::from_secs(10);
    while !entered.load(Ordering::SeqCst) {
        assert!(Instant::now() < give_up, "the callback did not start");
        thread::yield_now();
    }
}

/// A link with the map controller of the hover fixture and a simulation whose controls the test can read.
fn mapped_link(
    held: &Held,
) -> (
    CodekarlUi,
    crate::map_app::SharedController,
    mpsc::Receiver<Message>,
    PointerPosition,
) {
    let mut controller = crate::map_app::tests::hover_controller();
    let pointer = crate::map_app::tests::hover_pointer(&mut controller);
    let map = crate::map_app::shared(controller);
    let (sender, receiver) = mpsc::channel();
    let link =
        CodekarlUi::with_map(held.harness.ui.slot.clone(), Arc::clone(&map)).with_sim(SimLink {
            views: Arc::default(),
            controls: SimControls::new(sender),
            slot: SimSlot::new(Arc::new(|| {})),
            time_registered: Arc::new(AtomicBool::new(false)),
            hover_registered: Arc::new(AtomicBool::new(false)),
            select_registered: Arc::new(AtomicBool::new(false)),
        });
    (link, map, receiver, pointer)
}

pub(super) fn camera_of(map: &crate::map_app::SharedController) -> Option<ck_map::Camera> {
    crate::map_app::lock(map).camera()
}

mod keyboard_blocks;
mod registration_epochs;
mod routing_and_hits;
mod stashing_and_overflow;
