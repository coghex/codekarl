//! The UI link and the shared UI VM handle (design §4, §5).
//!
//! **The handle is shared on the main thread only** ([`UiVm`], an `Rc<RefCell<VmOwner>>`): the runtime's
//! owner adapter (`vm::VmAdapter`) uses it during the start and stop phases and the run closure (through
//! [`CodekarlUi`]) during the run phase, never at the same time, and no other thread ever touches it.
//!
//! [`CodekarlUi`] adapts `ck-lua`'s posted calls to `ck-window`'s [`UiLink`]:
//!
//! - `Opened` is a posted call `opened` with no arguments, `CloseRequested { source }` is `close_request`
//!   with `"button"` or `"key"`;
//! - `Full` and a disconnection map to [`PostError::Full`] and [`PostError::Disconnected`];
//! - a `close_request` result `Returned` whose first value is `true` is [`Answer::Accept`], any other
//!   `Returned` is [`Answer::Decline`], `NotRegistered` is [`Answer::NotRegistered`] and `Failed` is
//!   [`Answer::Failed`] with the message `ui callback <name> failed: <message>` and the traceback (the same
//!   for `opened`, whose `Accept` and `Decline` the loop ignores);
//! - **`is_disconnected()`** (CK-62 §7.3) is true once `take_failure` has returned a failure (a host panic
//!   or a panic, which send no call result, or an error ended by cancellation: it is remembered and
//!   [`CodekarlUi::failure`] gives its text), once the handle is Ending or Finished, or once the handle
//!   reported a disconnection. The loop asks it on every pass, after taking answers and before deciding
//!   whether to wait; because the owner thread sends its terminal report before its wakes (CK-66 §2), a
//!   check made after any wake sees it.

use std::cell::{Cell, RefCell};
#[cfg(test)]
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use ck_lua::{CallId, VmOwner};
#[cfg(test)]
use ck_lua::{CallOutcome, ConfigValue};
#[cfg(test)]
use ck_window::{
    Answer, CloseSource, Edge, InputTick, PointerEvent, PostError, ScrollUnit, UiAnswer, UiLink,
    UpdateEvent,
};
use ck_window::{PointerPosition, UiEvent};

use crate::frame_api::FrameRegistration;
use crate::input_stash::InputStash;
#[cfg(test)]
use crate::vm::UI_CALL_LIMIT;
#[cfg(test)]
use crate::window_api::FRAME_UPDATE;

/// The shared handle of the UI VM.
pub(crate) type UiVm = Rc<RefCell<VmOwner>>;

/// Where the UI VM's spawn closure puts its handle, for the run closure to find (empty when there is no
/// `ui` VM, or before the VM is spawned).
pub(crate) type UiSlot = Rc<RefCell<Option<UiVm>>>;

mod delivery;
mod pointer;
mod protocol;

use pointer::{GestureOwner, key_at, route_pointer_with, view_event};
#[cfg(test)]
use pointer::{route_pointer, route_pointer_in};
pub(crate) use protocol::answer_of;
use protocol::{call_in, describe, name_of};
#[cfg(test)]
use protocol::{call_of, integer, update_table, update_table_in};

/// What the link remembers between passes.
#[derive(Default)]
struct State {
    /// The calls posted and not yet answered, oldest first (results arrive in the order the calls ran).
    pending: RefCell<VecDeque<(CallId, UiEvent)>>,
    /// The `game_time` calls posted and not yet answered (their results are taken and not given to the window loop).
    /// Each with the economy revision its snapshot carried (`0` for none).
    times: RefCell<Vec<(CallId, u64, u64)>>,
    /// The `game_hover` calls posted and not yet answered.
    hovers: RefCell<Vec<CallId>>,
    /// The `game_select` calls posted and not yet answered.
    selections: RefCell<Vec<CallId>>,
    /// Guarded-load outcomes waiting for a free callback place and the outcomes already posted.
    guarded_results: RefCell<VecDeque<crate::game::controls::GuardedLoadResult>>,
    guarded_calls: RefCell<Vec<CallId>>,
    /// The snapshot last delivered through `game_time`, to post the next only when something displayed differs.
    delivered: RefCell<Option<crate::game::slot::SimSnapshot>>,
    /// Hover last posted; outer `None` means callback registration changed and needs a fresh delivery.
    delivered_hover: RefCell<DeliveredHover>,
    /// Selection sequence last posted; cleared when no callback is registered.
    delivered_selection: Cell<Option<u64>>,
    /// Which latest-wins channel gets the next free non-lifecycle call place.
    next_update: Cell<UpdateChannel>,
    /// The text of the terminal failure `take_failure` returned, once.
    failure: RefCell<Option<String>>,
    /// A post reported that the VM ended.
    disconnected: Cell<bool>,
    /// The latest pointer position in window points, kept for the map's hover when a tick carries none (the stash holds the UI's, in UI
    /// units in a window opened in pixels).
    last_points: Cell<Option<PointerPosition>>,
    /// The metrics of the latest input tick: what converts the map's hover positions to the UI's units when they are delivered.
    last_metrics: Cell<Option<ck_window::WindowMetrics>>,
    /// The UI scale of the last input tick, so a live scale change ends any capture before routing again.
    last_scale_k: Cell<Option<u32>>,
    /// A scene scale changed but the UI has not yet published hit regions in the new units.
    awaiting_scene_layout: Cell<bool>,
    debug_layer: RefCell<Option<crate::debug_layer::DebugLayer>>,
    warned_debug_missing: Cell<bool>,
    /// The input the UI VM has not been given yet; cleared when a post carrying it was accepted.
    stash: RefCell<InputStash>,
    /// The `frame.on_update` registration generation the previous input tick saw.
    seen_generation: Cell<u64>,
    /// The owner of the current pointer gesture, independent of what input detail survived overflow.
    pointer_owner: RefCell<GestureOwner>,
    /// Whether the previous input tick saw the game-key block on, to end a captured gesture on the tick it turns on.
    keys_were_blocked: Cell<bool>,
    /// Keys held when find owned input remain suppressed until released.
    find_held: RefCell<std::collections::BTreeSet<String>>,
    find_was_blocked: Cell<bool>,
}

#[derive(Default)]
enum DeliveredHover {
    #[default]
    Unsent,
    /// The hover and the conversion it was delivered with: a hover the UI has in units is stale when the conversion changes (a display or
    /// scale change) though the map's own hover did not.
    Sent(
        Option<crate::map_app::Hover>,
        Option<ck_render_2d::ui_scale::UnitMap>,
    ),
}

impl DeliveredHover {
    /// Whether what the UI last got is still what it should have: the same map hover, converted the same way. A hover in UI units is stale
    /// when the conversion changed (a display or scale change) though the map's own hover did not; no hover has no conversion to be stale.
    fn is_current(
        &self,
        hover: Option<&crate::map_app::Hover>,
        units: Option<ck_render_2d::ui_scale::UnitMap>,
    ) -> bool {
        match self {
            Self::Unsent => false,
            Self::Sent(delivered, conversion) => {
                delivered.as_ref() == hover && (hover.is_none() || *conversion == units)
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
enum UpdateChannel {
    #[default]
    Time,
    Hover,
    Select,
}

impl UpdateChannel {
    fn next(self) -> Self {
        match self {
            Self::Time => Self::Hover,
            Self::Hover => Self::Select,
            Self::Select => Self::Time,
        }
    }
}

/// The UI link: cheap to clone, and every clone shares the handle and what the link remembers, so the
/// run closure keeps one for the late-failure steps while `ck_window::run` owns another.
#[derive(Clone)]
pub(crate) struct CodekarlUi {
    slot: UiSlot,
    state: Rc<State>,
    map: Option<crate::map_app::SharedController>,
    /// The scene publication source, even when this run has no map controller.
    scene: Option<Arc<ck_render_2d::SceneBridge>>,
    sim: Option<SimLink>,
    /// Whether the UI VM has a `frame_update` callback, as the setter's observer published it; `None` counts as registered.
    registration: Option<FrameRegistration>,
    debug_settings: Option<Arc<crate::settings::Runtime>>,
}

/// The simulation owner as the UI link sees it: where presses go, and what it published.
#[derive(Clone)]
pub(crate) struct SimLink {
    pub(crate) controls: crate::game::controls::SimControls,
    pub(crate) slot: Arc<crate::game::slot::SimSlot>,
    /// Whether the UI VM has registered a `game.on_time` callback.
    pub(crate) time_registered: Arc<std::sync::atomic::AtomicBool>,
    /// Whether the UI VM has registered a `game.on_hover` callback.
    pub(crate) hover_registered: Arc<std::sync::atomic::AtomicBool>,
    /// Whether the UI VM has registered a `game.on_select` callback.
    pub(crate) select_registered: Arc<std::sync::atomic::AtomicBool>,
    /// The economy views `game.place` reads: each snapshot's view goes in before the `game_time` call that carries its revision.
    pub(crate) views: Arc<crate::game_api::ViewCache>,
}

impl CodekarlUi {
    /// A link over whatever handle `slot` will hold.
    pub(crate) fn new(slot: UiSlot) -> Self {
        Self {
            slot,
            state: Rc::new(State::default()),
            map: None,
            scene: None,
            sim: None,
            registration: None,
            debug_settings: None,
        }
    }

    pub(crate) fn with_map(slot: UiSlot, map: crate::map_app::SharedController) -> Self {
        Self {
            slot,
            state: Rc::new(State::default()),
            map: Some(map),
            scene: None,
            sim: None,
            registration: None,
            debug_settings: None,
        }
    }

    /// Attach the scene publication source used for hit-region routing, including in map-less runs.
    pub(crate) fn with_scene_bridge(mut self, scene: Arc<ck_render_2d::SceneBridge>) -> Self {
        self.scene = Some(scene);
        self
    }

    /// This link reading the UI VM's `frame.on_update` registration from `registration`, which the setter's observer writes.
    pub(crate) fn with_registration(mut self, registration: FrameRegistration) -> Self {
        self.registration = Some(registration);
        self
    }

    pub(crate) fn with_debug_settings(
        mut self,
        settings: Option<Arc<crate::settings::Runtime>>,
    ) -> Self {
        self.debug_settings = settings;
        self
    }

    pub(crate) fn with_debug_layer(self, layer: Option<crate::debug_layer::DebugLayer>) -> Self {
        *self.state.debug_layer.borrow_mut() = layer;
        self
    }

    pub(crate) fn set_presented_times(
        &self,
        reader: Option<Arc<dyn Fn(u64) -> Vec<u64> + Send + Sync>>,
    ) {
        if let Some(layer) = self.state.debug_layer.borrow_mut().as_mut() {
            layer.set_frame_times(reader);
        }
    }

    pub(crate) fn end_debug_layer(&self) {
        if let Some(mut layer) = self.state.debug_layer.borrow_mut().take() {
            layer.end();
        }
    }

    pub(crate) fn warn_missing_debug_layer_if_enabled(&self) {
        let enabled = self
            .debug_settings
            .as_ref()
            .is_some_and(|settings| settings.debug().level > 0);
        if enabled
            && self.state.debug_layer.borrow().is_none()
            && !self.state.warned_debug_missing.replace(true)
        {
            crate::lifecycle::emit(
                ck_log::Level::Warn,
                "debug",
                format_args!("debug layer needs a font, resource service and native top layer"),
            );
        }
    }

    /// This link with the simulation owner attached: it carries the update's time presses to the owner, and ends the run when
    /// the owner records a terminal failure.
    pub(crate) fn with_sim(mut self, sim: SimLink) -> Self {
        self.sim = Some(sim);
        self
    }

    /// The pause menu's key block: its backdrop takes every new press, so the tick the block turns on (the first returned value) also ends
    /// a gesture someone had already captured, and while it is on the game's own actions stop reaching the map and the simulation (the
    /// second: the input without them; the UI still gets all of it).
    fn key_block(
        &self,
        input: &ck_window::InputSnapshot,
    ) -> (bool, Option<ck_window::InputSnapshot>) {
        let blocked = self
            .sim
            .as_ref()
            .is_some_and(|sim| sim.controls.keys_blocked());
        // Always store this tick's state: a short-circuit here would leave an old `true` behind when the block turns off.
        let was_blocked = self.state.keys_were_blocked.replace(blocked);
        let began = blocked && !was_blocked;
        (
            began,
            blocked.then(|| crate::game::controls::without_blocked_actions(input)),
        )
    }

    /// Sends the presses of `input` to the simulation owner, and writes the one record when the input layer discarded earlier transitions.
    fn send_controls(&self, input: &ck_window::InputSnapshot) {
        if let Some(sim) = &self.sim
            && sim.controls.send(input)
        {
            crate::lifecycle::emit(
                ck_log::Level::Warn,
                "sim",
                format_args!("{}", crate::game::controls::OVERFLOW_RECORD),
            );
        }
    }

    /// Whether the simulation owner recorded a terminal failure; the message becomes the link's own terminal failure, which
    /// ends the run through the ordinary UI-failure path.
    fn simulation_failed(&self) -> bool {
        let Some(message) = self.sim.as_ref().and_then(|sim| sim.slot.failure()) else {
            return false;
        };
        self.state.failure.borrow_mut().get_or_insert(message);
        true
    }

    /// The handle, if the UI VM was spawned.
    fn vm(&self) -> Option<UiVm> {
        self.slot.borrow().clone()
    }

    /// The text of the UI VM's terminal failure, if the link saw one.
    pub(crate) fn failure(&self) -> Option<String> {
        self.state.failure.borrow().clone()
    }

    /// The calls posted and not yet answered.
    pub(crate) fn outstanding(&self) -> usize {
        self.state.pending.borrow().len()
            + self.state.times.borrow().len()
            + self.state.hovers.borrow().len()
            + self.state.selections.borrow().len()
            + self.state.guarded_calls.borrow().len()
    }

    /// The names of the callbacks still running, oldest first.
    pub(crate) fn outstanding_names(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = self
            .state
            .pending
            .borrow()
            .iter()
            .map(|(_, event)| name_of(event))
            .collect();
        names.extend(
            self.state
                .times
                .borrow()
                .iter()
                .map(|_| crate::game_api::GAME_TIME),
        );
        names.extend(
            self.state
                .hovers
                .borrow()
                .iter()
                .map(|_| crate::game_api::GAME_HOVER),
        );
        names.extend(
            self.state
                .selections
                .borrow()
                .iter()
                .map(|_| crate::game_api::GAME_SELECT),
        );
        names.extend(
            self.state
                .guarded_calls
                .borrow()
                .iter()
                .map(|_| crate::game_api::GAME_SAVE_RESULT),
        );
        names
    }

    /// Takes every result that is already there, never waiting, and returns every failure among them, in
    /// order (the post-stop fold: any remaining result is taken here). A failing `game_time` call is one of them.
    pub(crate) fn take_remaining_failures(&self) -> Vec<String> {
        let mut failures = Vec::new();
        let mut link = self.clone();
        // Results only: nothing new is posted after the stop.
        while let Some(step) = link.take_late() {
            failures.extend(step);
        }
        failures
    }
}

impl CodekarlUi {
    /// Reads the `frame.on_update` registration once and applies a change of it to `stash`: when the generation differs from the one
    /// last seen, everything that was an event is dropped (each action's latest `held` stays), whether the new state is registered or
    /// not. Returns whether a callback is registered. Called by every tick and by every update post, so the boundary is the first of
    /// them that observes the new generation, and an update posted before the next tick (the control epoch restarts the UI cursor
    /// at once) can never carry what an earlier registration gathered. With no registration attached the callback counts as
    /// registered, always.
    fn observe_registration(&self, stash: &mut InputStash) -> bool {
        let Some(registration) = &self.registration else {
            return true;
        };
        let (generation, registered) = registration.state();
        if generation != self.state.seen_generation.get() {
            stash.clear();
            self.state.seen_generation.set(generation);
        }
        registered
    }
}

#[cfg(test)]
mod expedition_tests;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod fullscreen_tests;
#[cfg(test)]
mod glossary_reader_tests;
#[cfg(test)]
pub(crate) mod group_tests;
#[cfg(test)]
mod input_tick_tests;
#[cfg(test)]
mod list_tests;
#[cfg(test)]
mod listbar_tests;
#[cfg(test)]
pub(crate) mod location_tests;
#[cfg(test)]
mod menu_tests;
#[cfg(test)]
mod numberfield_tests;
#[cfg(test)]
mod save_screen_tests;
#[cfg(test)]
mod scrollbar_tests;
#[cfg(test)]
mod settings_development_tests;
#[cfg(test)]
mod settings_graphics_tests;
#[cfg(test)]
mod textfield_tests;
#[cfg(test)]
mod theme_tests;
#[cfg(test)]
mod typing_tests;
#[cfg(test)]
mod widget_witness_tests;

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use ck_lua::HostFunction;
    use ck_window::{ActionSnapshot, InputSnapshot, PixelSize, Transition, WindowMetrics};

    use super::*;
    use crate::game::slot::{PauseReason, SimSlot, SimSnapshot};
    use crate::game_api;
    use crate::testing::{Extras, Gate, Harness, WINDOW, frame_extension};

    fn returned(values: Vec<Option<ConfigValue>>) -> CallOutcome {
        CallOutcome::Returned(values)
    }

    const CLOSE: UiEvent = UiEvent::CloseRequested {
        source: CloseSource::Button,
    };

    // --- the paced update (`frame_update`)

    fn action(name: &str, held: bool, pressed: bool, released: bool) -> ActionSnapshot {
        ActionSnapshot {
            name: name.to_owned(),
            held,
            pressed,
            released,
        }
    }

    /// A paced update event (its input is the stash's, gathered by the ticks before it).
    fn update(sequence: u64) -> UiEvent {
        UiEvent::Update(UpdateEvent {
            sequence,
            elapsed: Duration::from_millis(500),
            dt: Duration::from_millis(250),
            metrics: known_metrics(),
        })
    }

    fn known_metrics() -> WindowMetrics {
        WindowMetrics {
            points: (100, 80),
            pixels: PixelSize {
                width: 200,
                height: 160,
            },
        }
    }

    /// A known snapshot: `move_left` held, `reload_texture` tapped, `move_up` unbound and untouched.
    fn known_input() -> InputSnapshot {
        InputSnapshot {
            sequence: 7,
            actions: vec![
                action("move_left", true, true, false),
                action("move_up", false, false, false),
                action("reload_texture", false, true, true),
            ],
            transitions: vec![
                Transition {
                    action: "move_left".to_owned(),
                    edge: Edge::Press,
                },
                Transition {
                    action: "reload_texture".to_owned(),
                    edge: Edge::Press,
                },
                Transition {
                    action: "reload_texture".to_owned(),
                    edge: Edge::Release,
                },
            ],
            overflow: true,
            pointer_events: Vec::new(),
            pointer_position: None,
            pointer_held: false,
            pointer_overflow: false,
            typed: Vec::new(),
            typed_lost: false,
            typed_epoch: 0,
            capture: None,
            reset: false,
            overflow_count: 3,
        }
    }

    /// The tick that gathered `known_input()`.
    fn known_tick() -> InputTick {
        InputTick {
            dt: Duration::from_millis(250),
            mode: ck_window::WindowMode::Windowed,
            metrics: known_metrics(),
            input: known_input(),
        }
    }

    fn hit_regions(keys: &[(&str, f64, f64, f64, f64)]) -> Arc<ck_render_2d::HitRegions> {
        let bridge = ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest);
        let mut writer = bridge.take_writer().expect("writer");
        for (key, x, y, width, height) in keys {
            writer
                .set_hit(
                    key,
                    Some(vec![ck_render_2d::PointRect::new(*x, *y, *width, *height)]),
                    None,
                )
                .expect("valid hit key");
        }
        assert!(writer.publish());
        bridge.hit_regions().expect("published regions")
    }

    fn pointer_input(
        events: Vec<PointerEvent>,
        position: Option<PointerPosition>,
        held: bool,
    ) -> InputSnapshot {
        let mut input = known_input();
        input.pointer_events = events;
        input.pointer_position = position;
        input.pointer_held = held;
        input
    }

    use callbacks_and_hover::answer;
    use frame_updates::{post_after_tick, snapshot_at};
    use game_time::{snapshot_with_view, timed};

    /// The tables Lua gets are the real ones: the shipped Ireland start, as the simulation builds its view, read through `game.place`.
    #[test]
    fn game_place_serves_the_shipped_start_through_the_real_extension() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("the scenario loads");
        let (state, _) = crate::testing::shared_shipped_economy(0);
        let rules = crate::game::economy::load_rules(&assets)
            .expect("the rules load")
            .expect("the shipped rules exist");
        let ids: Vec<String> = scenario
            .locations
            .iter()
            .map(|location| location.id.clone())
            .collect();
        let view = Arc::new(crate::game::view::build(
            Some(&rules),
            &state,
            &ids,
            ck_sim::Date {
                year: 768,
                month: 5,
                day: 1,
                hour: 0,
            },
        ));
        let armagh = view.place("armagh").expect("armagh is in the view");
        let mut timed = timed(
            "game.on_time(function(t) local p = game.place('armagh', t.economy_revision) \
             window.record('armagh', tostring(p.workers + p.dependents), tostring(#p.pops), tostring(#p.buildings), \
             tostring(#p.prices), tostring(p.pops[1].kind), tostring(p.buildings[1].kind)) end)",
            Extras::default(),
        );
        timed
            .slot
            .publish(snapshot_with_view(1, 1, Arc::clone(&view)));
        timed.pump_until(1);
        assert_eq!(
            timed.seen(),
            [format!(
                "armagh {} {} {} {} {} {}",
                armagh.workers + armagh.dependents,
                armagh.pops.len(),
                armagh.buildings.len(),
                armagh.prices.len(),
                armagh.pops[0].kind,
                armagh.buildings[0].kind
            )]
        );
        assert!(armagh.workers > 0 && !armagh.pops.is_empty() && !armagh.buildings.is_empty());
    }

    mod callbacks_and_hover;
    mod frame_updates;
    mod game_time;
    mod hover_and_resync;
    mod pointer_routing;
}
