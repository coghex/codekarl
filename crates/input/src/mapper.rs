mod helpers;

use super::{
    ActionSnapshot, ActionState, Bindings, CaptureCancelReason, CaptureOutcome, CaptureResult,
    CaptureSession, InputSnapshot, Key, KeyStates, POINTER_CAPACITY, PointerEvent, PointerPosition,
    PointerRecord, TRANSITION_CAPACITY, TYPED_CAPACITY, Transition, TransitionRecord, TypedEntry,
    TypedRecord,
};

/// The single-owner mapper for physical keys and named actions.
///
/// The per-binding state, action state and 256-entry transition ring are allocated at construction. Ordinary
/// [`Mapper::key`] transitions, [`Mapper::focus_lost`] and [`Mapper::resync`] do not allocate. Completing a capture
/// allocates its returned binding string. [`Mapper::resync`] replaces the key bitset and recovers only the binding
/// activations and lost taps that the final keys and loss latches prove.
pub struct Mapper {
    bindings: Bindings,
    keys: [u64; 2],
    held_bindings: Vec<Vec<bool>>,
    inhibited_bindings: Vec<Vec<bool>>,
    actions: Vec<ActionState>,
    transitions: [Option<TransitionRecord>; TRANSITION_CAPACITY],
    transition_head: usize,
    transition_len: usize,
    sequence: u128,
    acknowledged_sequence: u128,
    overflow_sequence: Option<u128>,
    reset_sequence: Option<u128>,
    overflow_count: u64,
    close_presses: u32,
    pointer_events: [Option<PointerRecord>; POINTER_CAPACITY],
    pointer_head: usize,
    pointer_len: usize,
    pointer_position: Option<PointerPosition>,
    pointer_held: bool,
    pointer_overflow_sequence: Option<u128>,
    last_snapshot_sequence: u128,
    typed: [Option<TypedRecord>; TYPED_CAPACITY],
    typed_head: usize,
    typed_len: usize,
    typed_lost_sequence: Option<u128>,
    typed_epoch: u64,
    capture: Option<CaptureSession>,
    capture_result: Option<(u128, CaptureResult)>,
}

impl Mapper {
    /// Creates a mapper with all keys up and the given validated bindings.
    #[must_use]
    pub fn new(bindings: Bindings) -> Self {
        let actions = vec![ActionState::default(); bindings.actions.len()];
        let held_bindings = bindings
            .actions
            .iter()
            .map(|action| vec![false; action.bindings.len()])
            .collect();
        let inhibited_bindings = bindings
            .actions
            .iter()
            .map(|action| vec![false; action.bindings.len()])
            .collect();
        Self {
            bindings,
            keys: [0; 2],
            held_bindings,
            inhibited_bindings,
            actions,
            transitions: [None; TRANSITION_CAPACITY],
            transition_head: 0,
            transition_len: 0,
            sequence: 0,
            acknowledged_sequence: 0,
            overflow_sequence: None,
            reset_sequence: None,
            overflow_count: 0,
            close_presses: 0,
            pointer_events: [None; POINTER_CAPACITY],
            pointer_head: 0,
            pointer_len: 0,
            pointer_position: None,
            pointer_held: false,
            pointer_overflow_sequence: None,
            last_snapshot_sequence: 0,
            typed: [None; TYPED_CAPACITY],
            typed_head: 0,
            typed_len: 0,
            typed_lost_sequence: None,
            typed_epoch: 0,
            capture: None,
            capture_result: None,
        }
    }

    /// Records one typed entry (CK-314) in fixed storage. At the bound the new entry is dropped, the earlier ones keep their order, and
    /// the loss is latched until the snapshot that reports it is acknowledged.
    pub fn typed(&mut self, entry: TypedEntry) {
        let sequence = self.next_sequence();
        if self.typed_len == TYPED_CAPACITY {
            self.typed_lost_sequence = Some(sequence);
            return;
        }
        let tail = (self.typed_head + self.typed_len) % TYPED_CAPACITY;
        self.typed[tail] = Some(TypedRecord { entry, sequence });
        self.typed_len += 1;
    }

    /// Records that a native layer dropped entries at its own bound.
    pub fn typed_lost(&mut self) {
        self.typed_lost_sequence = Some(self.next_sequence());
    }

    /// Starts text input from nothing (turned on or off, CK-314): every entry gathered and the loss flag go, and the epoch becomes
    /// `epoch`, the generation of the request being applied.
    pub fn reset_typed(&mut self, epoch: u64) {
        self.typed = [None; TYPED_CAPACITY];
        self.typed_head = 0;
        self.typed_len = 0;
        self.typed_lost_sequence = None;
        self.typed_epoch = epoch;
    }

    /// Applies one physical key transition. Repeats of a held key do nothing; a repeated down
    /// for an unheld key is treated as a press to recover from a missed initial event.
    pub fn key(&mut self, key: Key, down: bool, repeat: bool) {
        let was_down = self.key_is_down(key);
        if let Some(capture) = &mut self.capture
            && capture.owned_key == Some(key)
        {
            if !down {
                capture.owned_key = None;
                if capture.completed {
                    self.capture = None;
                }
            }
            return;
        }
        if down
            && !was_down
            && key.modifier().is_none()
            && self
                .capture
                .as_ref()
                .is_some_and(|capture| capture.owned_key.is_none())
        {
            let Some(id) = self.capture.as_ref().map(|capture| capture.id.clone()) else {
                return;
            };
            let binding = Self::binding_name(key, self.modifier_mask(key));
            if let Some(capture) = self.capture.as_mut() {
                capture.owned_key = Some(key);
                capture.completed = true;
            }
            self.finish_capture(id, CaptureOutcome::Binding(binding));
            return;
        }
        if repeat && down && was_down {
            return;
        }
        if was_down == down {
            return;
        }

        self.set_key(key, down);
        if !down {
            for (action_index, action) in self.bindings.actions.iter().enumerate() {
                for (binding_index, binding) in action.bindings.iter().enumerate() {
                    if binding.key == key {
                        self.inhibited_bindings[action_index][binding_index] = false;
                    }
                }
            }
        }
        if down {
            self.start_bindings_for(key);
        }
        self.recompute_actions();
    }

    /// Clears all held keys and records a release edge for every action that was held.
    ///
    /// `reset` remains latched until its reporting snapshot is acknowledged.
    pub fn focus_lost(&mut self) {
        self.cancel_capture_with(CaptureCancelReason::Focus);
        self.keys = [0; 2];
        for action in &mut self.inhibited_bindings {
            action.fill(false);
        }
        self.recompute_actions();
        if self.pointer_held
            && let Some(position) = self.pointer_position
        {
            self.pointer(PointerEvent::Up(position));
        }
        self.reset_sequence = Some(self.next_sequence());
    }

    /// Records an ordered pointer event in fixed storage. Adjacent moves and compatible scrolls coalesce unless
    /// the prior record has already been copied into an unacknowledged snapshot.
    pub fn pointer(&mut self, event: PointerEvent) {
        self.pointer_position = Some(event.position());
        match event {
            PointerEvent::Down(_) => self.pointer_held = true,
            PointerEvent::Up(_) => self.pointer_held = false,
            PointerEvent::Move(_)
            | PointerEvent::ButtonDown { .. }
            | PointerEvent::ButtonUp { .. }
            | PointerEvent::Scroll { .. } => {}
        }

        let tail_index = (self.pointer_head + self.pointer_len).wrapping_sub(1) % POINTER_CAPACITY;
        let may_coalesce = self.pointer_len > 0
            && self.pointer_events[tail_index]
                .is_some_and(|record| record.sequence > self.last_snapshot_sequence);
        if may_coalesce && let Some(previous) = self.pointer_events[tail_index].as_mut() {
            match (previous.event, event) {
                (PointerEvent::Move(_), PointerEvent::Move(_)) => {
                    previous.event = event;
                    return;
                }
                (
                    PointerEvent::Scroll {
                        position: old_position,
                        amount: old_amount,
                        unit: old_unit,
                    },
                    PointerEvent::Scroll {
                        position: new_position,
                        amount: new_amount,
                        unit: new_unit,
                    },
                ) if old_position == new_position
                    && old_unit == new_unit
                    && old_amount.signum() == new_amount.signum() =>
                {
                    previous.event = PointerEvent::Scroll {
                        position: new_position,
                        amount: old_amount.saturating_add(new_amount),
                        unit: new_unit,
                    };
                    return;
                }
                _ => {}
            }
        }

        if self.pointer_len == POINTER_CAPACITY {
            self.pointer_events[self.pointer_head] = None;
            self.pointer_head = (self.pointer_head + 1) % POINTER_CAPACITY;
            self.pointer_len -= 1;
            self.pointer_overflow_sequence = Some(self.next_sequence());
        }
        let tail = (self.pointer_head + self.pointer_len) % POINTER_CAPACITY;
        let sequence = self.next_sequence();
        self.pointer_events[tail] = Some(PointerRecord { event, sequence });
        self.pointer_len += 1;
    }

    /// Resynchronises pointer state after a native callback ring discarded ordered detail.
    pub fn pointer_overflow(&mut self, position: PointerPosition, held: bool) {
        self.pointer_position = Some(position);
        self.pointer_held = held;
        self.pointer_overflow_sequence = Some(self.next_sequence());
    }

    /// Resynchronises with the final physical key states of a native layer that discarded ordered detail, in one step
    /// and with no ordered event (`docs/scene-design.md` §10.2).
    ///
    /// - **Held state, only when proven.** A binding held before the span stays held only when its main key and a
    ///   held key of each required modifier family stayed steady. A new binding starts only when its main-key press
    ///   and every counted modifier key stayed steady, proving the exact modifier mask at that press. Ambiguous
    ///   activations are lost rather than inferred from final keys alone.
    /// - **Lost taps, unprefixed bindings only.** A press latch gives an unprefixed binding a tap only when every
    ///   counted modifier key stayed steady and none was held. A modifier used as the main key does not count its own
    ///   family. A prefixed binding never gets a tap from unordered latches.
    /// - **Action edges.** Held state is the OR of its active bindings. Edges follow changes to that state; a proven
    ///   lost tap may add a press (and a release when its main key is up). The close-press counter gains at most one
    ///   press per resync, when the `close` action got a press by either rule.
    /// - The snapshot reports `overflow`, and the overflow count grows by one (a resync is one loss of detail).
    pub fn resync(&mut self, states: &KeyStates) {
        let mut states = *states;
        if let Some(key) = self.capture.as_ref().and_then(|capture| capture.owned_key) {
            if !states.is_held(key) {
                if self
                    .capture
                    .as_ref()
                    .is_some_and(|capture| capture.completed)
                {
                    self.capture = None;
                } else if let Some(capture) = self.capture.as_mut() {
                    capture.owned_key = None;
                }
            }
            states.clear_key(key);
        }
        let old_keys = self.keys;
        self.keys = states.held;
        for index in 0..self.bindings.actions.len() {
            for position in 0..self.bindings.actions[index].bindings.len() {
                let binding = self.bindings.actions[index].bindings[position];
                if !states.is_held(binding.key) {
                    self.inhibited_bindings[index][position] = false;
                }
                let was_active = self.held_bindings[index][position];
                let kept =
                    was_active && Self::binding_kept_across_resync(binding, &old_keys, &states);
                let started = !kept && self.binding_started_by_resync(binding, &old_keys, &states);
                self.held_bindings[index][position] =
                    (kept || started) && !self.inhibited_bindings[index][position];
            }
        }
        let mut close_pressed = self.update_actions();
        for index in 0..self.bindings.actions.len() {
            // A tap lost inside the discarded span, on an unprefixed binding of this action.
            for position in 0..self.bindings.actions[index].bindings.len() {
                let binding = self.bindings.actions[index].bindings[position];
                if binding.modifiers != 0 || !self.lost_tap_is_proven(binding, &old_keys, &states) {
                    continue;
                }
                // Every latched edge is stamped with the sequence of this resync, even when an older, unacknowledged
                // edge of the action is still pending: an acknowledgement of a snapshot taken before the resync must
                // not clear the tap the resync latched.
                let sequence = self.next_sequence();
                self.actions[index].pressed_sequence = Some(sequence);
                if !states.is_held(binding.key) {
                    self.actions[index].released_sequence = Some(sequence);
                }
                if self.bindings.actions[index].name == "close" {
                    close_pressed = true;
                }
            }
        }
        if close_pressed {
            self.close_presses = self.close_presses.saturating_add(1);
        }
        self.overflow_sequence = Some(self.next_sequence());
        self.overflow_count = self.overflow_count.saturating_add(1);
    }

    /// Returns a coherent snapshot without consuming any edge or transition.
    #[must_use]
    pub fn snapshot(&mut self) -> InputSnapshot {
        self.sequence = self.sequence.wrapping_add(1);
        let sequence = self.sequence;
        self.last_snapshot_sequence = sequence;
        let actions = self
            .bindings
            .actions
            .iter()
            .zip(&self.actions)
            .map(|(binding, state)| ActionSnapshot {
                name: binding.name.clone(),
                held: state.held,
                pressed: state.pressed_sequence.is_some(),
                released: state.released_sequence.is_some(),
            })
            .collect();
        let transitions = (0..self.transition_len)
            .filter_map(|offset| {
                let index = (self.transition_head + offset) % TRANSITION_CAPACITY;
                self.transitions[index]
            })
            .map(|record| Transition {
                action: self.bindings.actions[record.action].name.clone(),
                edge: record.edge,
            })
            .collect();
        InputSnapshot {
            sequence,
            actions,
            transitions,
            overflow: self.overflow_sequence.is_some(),
            reset: self.reset_sequence.is_some(),
            overflow_count: self.overflow_count,
            pointer_events: (0..self.pointer_len)
                .filter_map(|offset| {
                    self.pointer_events[(self.pointer_head + offset) % POINTER_CAPACITY]
                })
                .map(|record| record.event)
                .collect(),
            pointer_position: self.pointer_position,
            pointer_held: self.pointer_held,
            pointer_overflow: self.pointer_overflow_sequence.is_some(),
            typed: (0..self.typed_len)
                .filter_map(|offset| self.typed[(self.typed_head + offset) % TYPED_CAPACITY])
                .map(|record| record.entry)
                .collect(),
            typed_lost: self.typed_lost_sequence.is_some(),
            typed_epoch: self.typed_epoch,
            capture: self
                .capture_result
                .as_ref()
                .map(|(_, result)| result.clone()),
        }
    }

    /// Acknowledges exactly the events no newer than a previously issued snapshot.
    ///
    /// An older, unknown, future, or already acknowledged sequence changes nothing.
    pub fn acknowledge(&mut self, sequence: u128) {
        if sequence == 0 || sequence > self.sequence || sequence <= self.acknowledged_sequence {
            return;
        }
        self.acknowledged_sequence = sequence;
        for state in &mut self.actions {
            if state
                .pressed_sequence
                .is_some_and(|stamp| stamp <= sequence)
            {
                state.pressed_sequence = None;
            }
            if state
                .released_sequence
                .is_some_and(|stamp| stamp <= sequence)
            {
                state.released_sequence = None;
            }
        }
        if self
            .overflow_sequence
            .is_some_and(|stamp| stamp <= sequence)
        {
            self.overflow_sequence = None;
        }
        if self.reset_sequence.is_some_and(|stamp| stamp <= sequence) {
            self.reset_sequence = None;
        }
        while self.transition_len > 0 {
            let Some(front) = self.transitions[self.transition_head] else {
                break;
            };
            if front.sequence > sequence {
                break;
            }
            self.transitions[self.transition_head] = None;
            self.transition_head = (self.transition_head + 1) % TRANSITION_CAPACITY;
            self.transition_len -= 1;
        }
        while self.pointer_len > 0 {
            let Some(front) = self.pointer_events[self.pointer_head] else {
                break;
            };
            if front.sequence > sequence {
                break;
            }
            self.pointer_events[self.pointer_head] = None;
            self.pointer_head = (self.pointer_head + 1) % POINTER_CAPACITY;
            self.pointer_len -= 1;
        }
        if self
            .pointer_overflow_sequence
            .is_some_and(|stamp| stamp <= sequence)
        {
            self.pointer_overflow_sequence = None;
        }
        while self.typed_len > 0 {
            let Some(front) = self.typed[self.typed_head] else {
                break;
            };
            if front.sequence > sequence {
                break;
            }
            self.typed[self.typed_head] = None;
            self.typed_head = (self.typed_head + 1) % TYPED_CAPACITY;
            self.typed_len -= 1;
        }
        if self
            .typed_lost_sequence
            .is_some_and(|stamp| stamp <= sequence)
        {
            self.typed_lost_sequence = None;
        }
        if self
            .capture_result
            .as_ref()
            .is_some_and(|(stamp, _)| *stamp <= sequence)
        {
            self.capture_result = None;
        }
    }

    /// Drains the saturating, lossless count of close-action presses.
    #[must_use]
    pub fn take_close_presses(&mut self) -> u32 {
        std::mem::take(&mut self.close_presses)
    }

    /// The cumulative saturating count of transition records discarded from the ring.
    #[must_use]
    pub const fn overflow_count(&self) -> u64 {
        self.overflow_count
    }

    /// The immutable binding configuration used by this mapper.
    #[must_use]
    pub const fn bindings(&self) -> &Bindings {
        &self.bindings
    }

    /// Arms capture; an existing request completes as cancelled with `replaced`.
    pub fn arm_capture(&mut self, id: String) {
        let inherited_key = if let Some(previous) = self.capture.take() {
            if !previous.completed {
                self.finish_capture(
                    previous.id,
                    CaptureOutcome::Cancelled(CaptureCancelReason::Replaced),
                );
            }
            previous.owned_key
        } else {
            None
        };
        self.capture = Some(CaptureSession {
            id,
            owned_key: inherited_key,
            completed: false,
        });
    }

    /// Cancels an active capture at the requester's direction.
    pub fn cancel_capture(&mut self) {
        self.cancel_capture_with(CaptureCancelReason::Requested);
    }

    /// Whether capture is armed or still owns the key it captured.
    #[must_use]
    pub fn capture_active(&self) -> bool {
        self.capture.is_some()
    }

    fn cancel_capture_with(&mut self, reason: CaptureCancelReason) {
        let Some(mut capture) = self.capture.take() else {
            return;
        };
        if !capture.completed {
            self.finish_capture(capture.id.clone(), CaptureOutcome::Cancelled(reason));
            capture.completed = true;
        }
        // A requested cancellation ends the request, not the physical key's ownership. Keep
        // draining a key captured by this request (or inherited when it was armed) until its
        // release. Focus loss is different: it already lifts held-key ownership in the mapper.
        if reason == CaptureCancelReason::Requested && capture.owned_key.is_some() {
            self.capture = Some(capture);
        }
    }

    /// Replaces the complete binding set at one input tick.
    pub fn replace_bindings(&mut self, bindings: Bindings) {
        let mut held_bindings = Vec::with_capacity(bindings.actions.len());
        let mut inhibited_bindings = Vec::with_capacity(bindings.actions.len());
        let mut actions = Vec::with_capacity(bindings.actions.len());
        for action in &bindings.actions {
            let old_index = self
                .bindings
                .actions
                .binary_search_by(|old| old.name.cmp(&action.name))
                .ok();
            let mut held = Vec::with_capacity(action.bindings.len());
            let mut inhibited = Vec::with_capacity(action.bindings.len());
            for binding in &action.bindings {
                let unchanged_active = old_index.is_some_and(|index| {
                    self.bindings.actions[index]
                        .bindings
                        .iter()
                        .position(|old| old == binding)
                        .is_some_and(|position| self.held_bindings[index][position])
                });
                held.push(unchanged_active);
                inhibited.push(!unchanged_active && self.key_is_down(binding.key));
            }
            held_bindings.push(held);
            inhibited_bindings.push(inhibited);
            actions.push(old_index.map_or_else(ActionState::default, |index| self.actions[index]));
        }
        self.bindings = bindings;
        self.held_bindings = held_bindings;
        self.inhibited_bindings = inhibited_bindings;
        self.actions = actions;
        self.recompute_actions();
    }
}
