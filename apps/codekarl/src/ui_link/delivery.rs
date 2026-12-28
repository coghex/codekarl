//! Event delivery, simulation/hover/select updates and `UiLink` implementation for `CodekarlUi`.

use std::sync::Arc;

use ck_lua::{CallOutcome, VmError, VmState};
use ck_window::{Answer, Edge, InputTick, PointerPosition, PostError, UiAnswer, UiEvent, UiLink};

use super::{
    CodekarlUi, DeliveredHover, GestureOwner, UpdateChannel, answer_of, call_in, describe, key_at,
    route_pointer_with, view_event,
};
use crate::vm::UI_CALL_LIMIT;

impl CodekarlUi {
    /// Posts the latest simulation snapshot as `game_time`, when a callback is registered, something displayed differs from
    /// the last snapshot delivered and there is a free call place outside the one reserved for lifecycle posts. Otherwise
    /// nothing is posted and the next pass tries again; an older snapshot is never posted once a newer one exists.
    fn deliver_time(&self) -> bool {
        let Some(sim) = &self.sim else {
            return false;
        };
        if !sim
            .time_registered
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            // A callback registered later gets the state at that time.
            *self.state.delivered.borrow_mut() = None;
            return false;
        }
        let Some(snapshot) = sim.slot.latest() else {
            return false;
        };
        if self
            .state
            .delivered
            .borrow()
            .as_ref()
            .is_some_and(|delivered| !snapshot.differs_from(delivered))
        {
            return false;
        }
        if self.outstanding() >= UI_CALL_LIMIT - 1 {
            return false;
        }
        let Some(vm) = self.vm() else {
            return false;
        };
        // The call's own view is in the cache, pinned by the call, before the call is posted: the call can read it with `game.place`
        // until a later call completes.
        let pinned = snapshot.economy.as_ref().map(|view| {
            sim.views.post(snapshot.economy_revision, Arc::clone(view));
            sim.views
                .note_world(snapshot.economy_revision, snapshot.world);
            snapshot.economy_revision
        });
        sim.views
            .post_events(snapshot.events_revision, Arc::clone(&snapshot.events));
        let posted = vm.borrow_mut().post(
            crate::game_api::GAME_TIME,
            vec![crate::game_api::time_table(&snapshot)],
        );
        if let Ok(id) = posted {
            self.state.times.borrow_mut().push((
                id,
                snapshot.economy_revision,
                snapshot.events_revision,
            ));
            *self.state.delivered.borrow_mut() = Some(snapshot);
            return true;
        }
        sim.views.unpost_events(snapshot.events_revision);
        // No call exists: nothing pins the view it was to be read by.
        if let Some(revision) = pinned {
            sim.views.unpost(revision);
        }
        false
    }

    /// The conversion of the map's hover positions (window points) to UI units, for a window opened in pixels, from the latest tick's metrics.
    fn hover_units(&self) -> Option<ck_render_2d::ui_scale::UnitMap> {
        self.unit_map(self.state.last_metrics.get()?)
    }

    /// The conversion of window points to UI units for `metrics`, when the window was opened in pixels (its UI is in UI units at the scale
    /// the drawable allows); `None` when it was opened in points.
    fn unit_map(
        &self,
        metrics: ck_window::WindowMetrics,
    ) -> Option<ck_render_2d::ui_scale::UnitMap> {
        let k = self.scene.as_ref()?.ui_scale(metrics.pixels)?;
        Some(ck_render_2d::ui_scale::UnitMap {
            pixels: metrics.pixels,
            points: metrics.points,
            k,
        })
    }

    /// Posts only a changed latest hover, outside the lifecycle-reserved call place.
    pub(super) fn deliver_hover(&self) -> bool {
        let (Some(map), Some(sim)) = (&self.map, &self.sim) else {
            return false;
        };
        if !sim
            .hover_registered
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            *self.state.delivered_hover.borrow_mut() = DeliveredHover::Unsent;
            return false;
        }
        let hover = crate::map_app::lock(map).hover();
        let units = self.hover_units();
        if self
            .state
            .delivered_hover
            .borrow()
            .is_current(hover.as_ref(), units)
            || !self.state.hovers.borrow().is_empty()
            || self.outstanding() >= UI_CALL_LIMIT - 1
        {
            return false;
        }
        let Some(vm) = self.vm() else {
            return false;
        };
        if let Ok(id) = vm.borrow_mut().post(
            crate::game_api::GAME_HOVER,
            crate::game_api::hover_arguments(hover.as_ref(), units),
        ) {
            self.state.hovers.borrow_mut().push(id);
            *self.state.delivered_hover.borrow_mut() = DeliveredHover::Sent(hover, units);
            return true;
        }
        false
    }

    /// Posts only the current selection when its sequence has not been delivered to the registered callback.
    pub(super) fn deliver_select(&self) -> bool {
        let (Some(map), Some(sim)) = (&self.map, &self.sim) else {
            return false;
        };
        if !sim
            .select_registered
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            self.state.delivered_selection.set(None);
            return false;
        }
        let Some(selection) = crate::map_app::lock(map).selection() else {
            return false;
        };
        if self.state.delivered_selection.get() == Some(selection.seq)
            || !self.state.selections.borrow().is_empty()
            || self.outstanding() >= UI_CALL_LIMIT - 1
        {
            return false;
        }
        let Some(vm) = self.vm() else {
            return false;
        };
        if let Ok(id) = vm.borrow_mut().post(
            crate::game_api::GAME_SELECT,
            crate::game_api::select_arguments(&selection),
        ) {
            self.state.selections.borrow_mut().push(id);
            self.state.delivered_selection.set(Some(selection.seq));
            return true;
        }
        false
    }

    /// Posts one completed guarded-load result without waiting on the simulation owner.
    fn deliver_guarded_result(&self) -> bool {
        let Some(sim) = &self.sim else {
            return false;
        };
        while let Some(result) = sim.controls.take_guarded_result() {
            self.state.guarded_results.borrow_mut().push_back(result);
        }
        if !sim.controls.save_result_registered()
            || self.outstanding() >= UI_CALL_LIMIT - 1
            || self.state.guarded_results.borrow().is_empty()
        {
            return false;
        }
        let Some(vm) = self.vm() else {
            return false;
        };
        let result = self
            .state
            .guarded_results
            .borrow()
            .front()
            .cloned()
            .expect("the queue was checked above");
        match vm.borrow_mut().post(
            crate::game_api::GAME_SAVE_RESULT,
            crate::game_api::guarded_result_arguments(&result),
        ) {
            Ok(id) => {
                self.state.guarded_results.borrow_mut().pop_front();
                self.state.guarded_calls.borrow_mut().push(id);
                true
            }
            Err(VmError::Full { .. }) => false,
            Err(_) => {
                self.state.disconnected.set(true);
                false
            }
        }
    }

    /// Gives each changed latest-wins channel a chance at each available place. When only one place
    /// is free, the channel that did not get the previous successful delivery goes first.
    pub(super) fn deliver_updates(&self) {
        self.deliver_guarded_result();
        let first = self.state.next_update.get();
        let mut channel = first;
        for _ in 0..3 {
            let accepted = match channel {
                UpdateChannel::Time => self.deliver_time(),
                UpdateChannel::Hover => self.deliver_hover(),
                UpdateChannel::Select => self.deliver_select(),
            };
            if accepted {
                self.state.next_update.set(channel.next());
            }
            channel = channel.next();
        }
    }

    /// The next result that is not a successful `game_time` call (those are taken here and dropped): an answer for the window loop,
    /// or the failure of a `game_time` call.
    fn take_next(&mut self) -> Option<Taken> {
        let vm = self.vm()?;
        loop {
            let result = vm.borrow_mut().take_result()?;
            let timed = {
                let mut times = self.state.times.borrow_mut();
                times
                    .iter()
                    .position(|(id, _, _)| *id == result.id)
                    .map(|position| times.remove(position))
            };
            if let Some((_, revision, events_revision)) = timed {
                if let Some(sim) = &self.sim {
                    sim.views.complete_events(events_revision);
                }
                // This call has completed: older views that no pending call pins are retired.
                if revision != 0
                    && let Some(sim) = &self.sim
                {
                    sim.views.complete(revision);
                }
                if let CallOutcome::Failed { message, traceback } = result.outcome {
                    return Some(Taken::TimeFailed(format!(
                        "ui callback {} failed: {message}\n{traceback}",
                        crate::game_api::GAME_TIME
                    )));
                }
                continue;
            }
            let hovered = {
                let mut hovers = self.state.hovers.borrow_mut();
                hovers
                    .iter()
                    .position(|id| *id == result.id)
                    .map(|position| hovers.remove(position))
            };
            if hovered.is_some() {
                if let CallOutcome::Failed { message, traceback } = result.outcome {
                    return Some(Taken::HoverFailed(format!(
                        "ui callback {} failed: {message}\n{traceback}",
                        crate::game_api::GAME_HOVER
                    )));
                }
                continue;
            }
            let selected = {
                let mut selections = self.state.selections.borrow_mut();
                selections
                    .iter()
                    .position(|id| *id == result.id)
                    .map(|position| selections.remove(position))
            };
            if selected.is_some() {
                if let CallOutcome::Failed { message, traceback } = result.outcome {
                    return Some(Taken::SelectFailed(format!(
                        "ui callback {} failed: {message}\n{traceback}",
                        crate::game_api::GAME_SELECT
                    )));
                }
                continue;
            }
            let guarded = {
                let mut calls = self.state.guarded_calls.borrow_mut();
                calls
                    .iter()
                    .position(|id| *id == result.id)
                    .map(|position| calls.remove(position))
            };
            if guarded.is_some() {
                if let CallOutcome::Failed { message, traceback } = result.outcome {
                    return Some(Taken::SaveResultFailed(format!(
                        "ui callback {} failed: {message}\n{traceback}",
                        crate::game_api::GAME_SAVE_RESULT
                    )));
                }
                continue;
            }
            let mut pending = self.state.pending.borrow_mut();
            let position = pending.iter().position(|(id, _)| *id == result.id)?;
            let (_, event) = pending.remove(position)?;
            drop(pending);
            let answer = answer_of(&event, result.outcome);
            return Some(Taken::Answer(UiAnswer { event, answer }));
        }
    }

    /// The next answer for the window loop. A failing `game_time` call is the link's terminal failure here, which ends the run
    /// through the ordinary UI-failure path.
    fn next_answer(&mut self) -> Option<UiAnswer> {
        loop {
            match self.take_next()? {
                Taken::Answer(answer) => return Some(answer),
                Taken::TimeFailed(message)
                | Taken::HoverFailed(message)
                | Taken::SelectFailed(message)
                | Taken::SaveResultFailed(message) => {
                    self.state.failure.borrow_mut().get_or_insert(message);
                }
            }
        }
    }

    /// One step of the late paths (the drain after the loop and the post-stop fold), which never post anything new: `None` when no
    /// result is left, else `Some` of the failures the step took (none, or the one of an answer or of a `game_time` call).
    pub(crate) fn take_late(&mut self) -> Option<Vec<String>> {
        Some(match self.take_next()? {
            Taken::Answer(UiAnswer {
                answer: Answer::Failed { message },
                ..
            })
            | Taken::TimeFailed(message)
            | Taken::HoverFailed(message)
            | Taken::SelectFailed(message)
            | Taken::SaveResultFailed(message) => vec![message],
            Taken::Answer(_) => Vec::new(),
        })
    }
}

/// What the link took from the VM's results.
enum Taken {
    /// An answer to an event of the window loop.
    Answer(UiAnswer),
    /// A `game_time` call failed: the message with its traceback.
    TimeFailed(String),
    /// A `game_hover` call failed.
    HoverFailed(String),
    /// A `game_select` call failed.
    SelectFailed(String),
    /// A `game_save_result` callback failed.
    SaveResultFailed(String),
}

impl UiLink for CodekarlUi {
    fn post(&mut self, event: UiEvent) -> Result<(), PostError> {
        if self.simulation_failed() {
            return Err(PostError::Disconnected);
        }
        let Some(vm) = self.vm() else {
            return Err(PostError::Disconnected);
        };
        // The reserved slot (design §9): an update is refused, without a call to the VM, while the calls
        // outstanding are at least the limit less one, so there is always a slot left for `opened`, `close_request`
        // and the other lifecycle posts, which use the whole limit. Continuous updates cannot occupy every slot.
        if matches!(event, UiEvent::Update(_)) && self.outstanding() >= UI_CALL_LIMIT - 1 {
            return Err(PostError::Full);
        }
        if matches!(event, UiEvent::Update(_)) {
            self.observe_registration(&mut self.state.stash.borrow_mut());
        }
        let view = match &event {
            UiEvent::Update(update) => self
                .scene
                .as_ref()
                .and_then(|scene| scene.ui_scale(update.metrics.pixels))
                .map(|k| ck_render_2d::ui_scale::view_units(update.metrics.pixels, k)),
            _ => None,
        };
        let (callback, arguments) = match call_in(&event, &self.state.stash.borrow(), view) {
            Ok(call) => call,
            Err(message) => {
                // Nothing was posted: the failure is the link's terminal one, as a VM failure is, and the loop
                // ends the run through the ordinary disconnected path.
                *self.state.failure.borrow_mut() = Some(message);
                return Err(PostError::Disconnected);
            }
        };
        let posted = vm.borrow_mut().post(callback, arguments);
        match posted {
            Ok(id) => {
                // Only the VM's acceptance clears the stash: a refused post leaves it for the next one. The map and the time
                // controls took this input at its tick, so a retried post can never repeat them.
                if matches!(event, UiEvent::Update(_)) {
                    self.state.stash.borrow_mut().clear();
                    if let Some(layer) = self.state.debug_layer.borrow_mut().as_mut() {
                        layer.accepted_update();
                    }
                }
                self.state.pending.borrow_mut().push_back((id, event));
                Ok(())
            }
            Err(VmError::Full { .. }) => Err(PostError::Full),
            // `Disconnected`, and `State` (the handle is no longer Started): the VM has ended for us.
            Err(_) => {
                self.state.disconnected.set(true);
                Err(PostError::Disconnected)
            }
        }
    }

    /// One input tick, on the main thread, never waiting: the map controller and the time controls take it, and the UI's share goes
    /// to the stash (trimmed as the `frame.on_update` registration says).
    #[expect(
        clippy::too_many_lines,
        reason = "the scale-boundary transition must route one coherent input tick"
    )]
    fn input(&mut self, tick: &InputTick) -> Result<(), String> {
        let find_blocked = self
            .sim
            .as_ref()
            .is_some_and(|sim| sim.controls.take_find_keyboard_block());
        let regions = if let Some(scene) = &self.scene {
            scene.hit_regions()
        } else {
            self.map
                .as_ref()
                .and_then(|map| crate::map_app::lock(map).hit_regions())
        };
        // In a window opened in pixels the UI works in UI units: the scale follows the drawable, and one conversion serves the Lua events, the
        // hit tests and the hover. The map's own input stays in points.
        let units = self.unit_map(tick.metrics);
        if let Some(map) = &self.map {
            crate::map_app::lock(map).set_ui_units(units);
        }
        let scale_k = self
            .scene
            .as_ref()
            .and_then(|scene| scene.ui_scale(tick.metrics.pixels));
        let previous_scale_k = self.state.last_scale_k.replace(scale_k);
        let scale_changed = previous_scale_k.is_some_and(|old| Some(old) != scale_k);
        let awaiting_scene_layout = if scale_changed && self.scene.is_some() {
            self.state.awaiting_scene_layout.set(true);
            true
        } else if self.state.awaiting_scene_layout.get() && regions.is_some() {
            self.state.awaiting_scene_layout.set(false);
            false
        } else {
            self.state.awaiting_scene_layout.get()
        };
        let mut input = tick.input.clone();
        if scale_changed {
            // A held gesture belongs to the old unit map. Cancel it and discard this tick's detailed pointer events;
            // the held state remains, so it cannot be captured again until release.
            input.reset = true;
            input.pointer_events.clear();
        } else if awaiting_scene_layout {
            // The old hit regions were retired at the scale boundary. A press before the new layout publishes
            // belongs to neither that old UI nor the map's differently scaled pointer space.
            input.pointer_events.clear();
        }
        self.state.last_metrics.set(Some(tick.metrics));
        let previous_ui = self
            .state
            .stash
            .borrow()
            .pointer()
            .map(|pointer| pointer.position);
        let previous_points = self.state.last_points.get();
        let latest_points = input.pointer_position.or(previous_points);
        self.state.last_points.set(latest_points);
        let latest_position = tick
            .input
            .pointer_position
            .map(|position| units.map_or(position, |map| map.position(position)))
            .or(previous_ui);
        let (block_began, mut game_input) = self.key_block(&input);
        let find_began = find_blocked && !self.state.find_was_blocked.get();
        self.state.find_was_blocked.set(find_blocked);
        let block_began = block_began || find_began;
        {
            let mut held = self.state.find_held.borrow_mut();
            let game_key = |name: &str| {
                ["game_find", "window_fullscreen", "debug_layer"].contains(&name)
                    || crate::game::controls::is_blocked_action(name)
            };
            if find_blocked {
                held.extend(
                    input
                        .actions
                        .iter()
                        .filter(|a| a.held && game_key(&a.name))
                        .map(|a| a.name.clone()),
                );
                input = crate::game::controls::without_blocked_actions(&input);
                input
                    .transitions
                    .retain(|transition| !game_key(&transition.action));
                for action in &mut input.actions {
                    if game_key(&action.name) {
                        action.held = false;
                        action.pressed = false;
                        action.released = false;
                    }
                }
            } else if !held.is_empty() {
                input.transitions.retain(|transition| {
                    if held.contains(&transition.action) {
                        if transition.edge == Edge::Release {
                            held.remove(&transition.action);
                        }
                        false
                    } else {
                        true
                    }
                });
                for action in &mut input.actions {
                    if held.contains(&action.name) {
                        if !action.held {
                            held.remove(&action.name);
                        }
                        action.held = false;
                        action.pressed = false;
                        action.released = false;
                    }
                }
            }
        }
        if game_input.is_some() {
            game_input = Some(crate::game::controls::without_blocked_actions(&input));
        } else if find_blocked || !self.state.find_held.borrow().is_empty() {
            game_input = Some(input.clone());
        }
        if input.capture.is_none()
            && input
                .actions
                .iter()
                .any(|action| action.name == "debug_layer" && action.pressed)
            && let Some(settings) = &self.debug_settings
        {
            settings.step_debug_level();
        }
        if let Some(settings) = &self.debug_settings {
            let debug = settings.debug();
            if let Some(layer) = self.state.debug_layer.borrow_mut().as_mut() {
                layer.update(debug, tick.metrics, scale_k);
            } else if debug.level > 0 && !self.state.warned_debug_missing.replace(true) {
                crate::lifecycle::emit(
                    ck_log::Level::Warn,
                    "debug",
                    format_args!("debug layer needs a font, resource service and native top layer"),
                );
            }
        }
        let mut owner = self.state.pointer_owner.borrow_mut();
        let pointer_viewport =
            (tick.mode == ck_window::WindowMode::Fullscreen).then_some(tick.metrics.points);
        let mut routed = route_pointer_with(
            &mut owner,
            &input,
            regions.as_deref(),
            units,
            block_began,
            pointer_viewport,
        );
        let viewport = pointer_viewport.map(|(width, height)| {
            let edge = PointerPosition {
                x: i32::try_from(i64::from(width) * 256).unwrap_or(i32::MAX),
                y: i32::try_from(i64::from(height) * 256).unwrap_or(i32::MAX),
            };
            units.map_or(edge, |map| map.position(edge))
        });
        let latest_over = latest_position
            .and_then(|position| key_at(regions.as_deref(), position, viewport))
            .map(str::to_owned);
        let map_owns_gesture = matches!(*owner, GestureOwner::Map);
        let suppress_hover = input.reset
            || input.pointer_held
            || matches!(*owner, GestureOwner::Ui(_))
            || latest_over.is_some();
        if let Some(map) = &self.map {
            if let Some(snapshot) = self.sim.as_ref().and_then(|sim| sim.slot.latest()) {
                crate::map_app::lock(map).set_layers(snapshot.layers)?;
            }
            let mut map_tick = tick.clone();
            map_tick.input = input.clone();
            if let Some(filtered) = &game_input {
                map_tick.input.actions.clone_from(&filtered.actions);
            }
            map_tick.input.pointer_events.clear();
            map_tick.input.pointer_position =
                map_owns_gesture.then_some(input.pointer_position).flatten();
            map_tick.input.pointer_held = map_owns_gesture && input.pointer_held;
            map_tick.input.pointer_overflow = map_owns_gesture && input.pointer_overflow;
            let hover_position = if !suppress_hover && !map_owns_gesture {
                latest_points
            } else {
                None
            };
            let mut controller = crate::map_app::lock(map);
            controller.update_routed(
                &map_tick,
                &routed.map,
                hover_position,
                suppress_hover,
                input.pointer_overflow,
            )?;
            let clicks = controller.take_empty_clicks();
            for ((index, position), clicked) in routed.map_releases.iter().zip(clicks).rev() {
                if clicked {
                    routed
                        .ui
                        .insert(*index, view_event("map_click", *position, None));
                }
            }
        }
        if map_owns_gesture && input.pointer_overflow && !input.pointer_held {
            *owner = GestureOwner::Idle;
        }
        self.send_controls(game_input.as_ref().unwrap_or(&input));
        let mut stash = self.state.stash.borrow_mut();
        // A registration since the previous look at it (a tick or a post): what was gathered before it is never delivered.
        let registered = self.observe_registration(&mut stash);
        if registered {
            stash.absorb(&input);
            stash.absorb_pointer(
                latest_position.map(|position| crate::input_stash::PointerView {
                    position,
                    held: input.pointer_held,
                    over: latest_over,
                }),
                routed.ui,
                input.pointer_overflow,
            );
        } else {
            // No callback: the stash follows only each action's held state, and everything that was an event is dropped.
            stash.follow_held(&input);
            stash.absorb_pointer(
                latest_position.map(|position| crate::input_stash::PointerView {
                    position,
                    held: input.pointer_held,
                    over: latest_over,
                }),
                [],
                false,
            );
        }
        Ok(())
    }

    fn take_answer(&mut self) -> Option<UiAnswer> {
        if self.simulation_failed() {
            return None;
        }
        self.deliver_updates();
        let answer = self.next_answer();
        // Intake can drain hidden game_time/game_hover results before returning a frame answer. Those results may
        // free the non-lifecycle places even when `answer` is Some; re-arm waiting deliveries after every drain.
        self.deliver_updates();
        answer
    }

    fn is_disconnected(&self) -> bool {
        if self.simulation_failed()
            || self.state.failure.borrow().is_some()
            || self.state.disconnected.get()
        {
            return true;
        }
        let Some(vm) = self.vm() else {
            return false;
        };
        let mut vm = vm.borrow_mut();
        if let Some(error) = vm.take_failure() {
            *self.state.failure.borrow_mut() = Some(describe(error));
            return true;
        }
        matches!(vm.state(), VmState::Ending | VmState::Finished) || vm.is_finished()
    }
}
