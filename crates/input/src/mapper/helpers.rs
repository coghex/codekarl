use super::super::{
    ALT, Binding, CONTROL, CaptureOutcome, CaptureResult, Edge, Key, KeyStates, META, SHIFT,
    TRANSITION_CAPACITY, TransitionRecord,
};
use super::Mapper;

impl Mapper {
    pub(super) fn finish_capture(&mut self, id: String, outcome: CaptureOutcome) {
        self.capture_result = Some((self.next_sequence(), CaptureResult { id, outcome }));
    }

    pub(super) fn binding_name(key: Key, modifiers: u8) -> String {
        let mut parts = Vec::new();
        if modifiers & CONTROL != 0 {
            parts.push("Control");
        }
        if modifiers & ALT != 0 {
            parts.push("Alt");
        }
        if modifiers & SHIFT != 0 {
            parts.push("Shift");
        }
        if modifiers & META != 0 {
            parts.push("Meta");
        }
        parts.push(key.name());
        parts.join("+")
    }

    pub(super) fn next_sequence(&self) -> u128 {
        self.sequence.wrapping_add(1)
    }

    pub(super) fn key_is_down(&self, key: Key) -> bool {
        Self::key_is_down_in(&self.keys, key)
    }

    fn key_is_down_in(keys: &[u64; 2], key: Key) -> bool {
        let index = key.index();
        keys[index / 64] & (1_u64 << (index % 64)) != 0
    }

    pub(super) fn set_key(&mut self, key: Key, down: bool) {
        let index = key.index();
        let bit = 1_u64 << (index % 64);
        if down {
            self.keys[index / 64] |= bit;
        } else {
            self.keys[index / 64] &= !bit;
        }
    }

    fn modifier_is_down(&self, modifier: u8) -> bool {
        match modifier {
            CONTROL => self.key_is_down(Key::ControlLeft) || self.key_is_down(Key::ControlRight),
            ALT => self.key_is_down(Key::AltLeft) || self.key_is_down(Key::AltRight),
            SHIFT => self.key_is_down(Key::ShiftLeft) || self.key_is_down(Key::ShiftRight),
            META => self.key_is_down(Key::MetaLeft) || self.key_is_down(Key::MetaRight),
            _ => false,
        }
    }

    fn modifier_keys(modifier: u8) -> [Key; 2] {
        match modifier {
            CONTROL => [Key::ControlLeft, Key::ControlRight],
            ALT => [Key::AltLeft, Key::AltRight],
            SHIFT => [Key::ShiftLeft, Key::ShiftRight],
            META => [Key::MetaLeft, Key::MetaRight],
            _ => unreachable!("validated modifier family"),
        }
    }

    pub(super) fn modifier_mask(&self, main_key: Key) -> u8 {
        let ignored_family = main_key.modifier().unwrap_or(0);
        [CONTROL, ALT, SHIFT, META]
            .into_iter()
            .filter(|family| *family != ignored_family && self.modifier_is_down(*family))
            .fold(0, |mask, family| mask | family)
    }

    fn counted_modifier_families_are_steady(
        binding: Binding,
        old_keys: &[u64; 2],
        states: &KeyStates,
    ) -> bool {
        let ignored_family = binding.key.modifier().unwrap_or(0);
        [CONTROL, ALT, SHIFT, META]
            .into_iter()
            .filter(|family| *family != ignored_family)
            .flat_map(Self::modifier_keys)
            .all(|key| {
                Self::key_is_down_in(old_keys, key) == states.is_held(key)
                    && !states.was_pressed(key)
                    && !states.was_released(key)
            })
    }

    pub(super) fn binding_kept_across_resync(
        binding: Binding,
        old_keys: &[u64; 2],
        states: &KeyStates,
    ) -> bool {
        let main_key_is_steady = Self::key_is_down_in(old_keys, binding.key)
            == states.is_held(binding.key)
            && !states.was_pressed(binding.key)
            && !states.was_released(binding.key);
        if !main_key_is_steady || !states.is_held(binding.key) {
            return false;
        }
        [CONTROL, ALT, SHIFT, META]
            .into_iter()
            .filter(|family| binding.modifiers & family != 0)
            .all(|family| {
                Self::modifier_keys(family).into_iter().any(|key| {
                    states.is_held(key)
                        && Self::key_is_down_in(old_keys, key)
                        && !states.was_pressed(key)
                        && !states.was_released(key)
                })
            })
    }

    pub(super) fn binding_started_by_resync(
        &self,
        binding: Binding,
        old_keys: &[u64; 2],
        states: &KeyStates,
    ) -> bool {
        states.is_held(binding.key)
            && (!Self::key_is_down_in(old_keys, binding.key) || states.was_pressed(binding.key))
            && Self::counted_modifier_families_are_steady(binding, old_keys, states)
            && self.modifier_mask(binding.key) == binding.modifiers
    }

    pub(super) fn lost_tap_is_proven(
        &self,
        binding: Binding,
        old_keys: &[u64; 2],
        states: &KeyStates,
    ) -> bool {
        states.was_pressed(binding.key)
            && Self::counted_modifier_families_are_steady(binding, old_keys, states)
            && [CONTROL, ALT, SHIFT, META]
                .into_iter()
                .filter(|family| *family != binding.key.modifier().unwrap_or(0))
                .all(|family| !self.modifier_is_down(family))
    }

    pub(super) fn start_bindings_for(&mut self, key: Key) {
        for index in 0..self.bindings.actions.len() {
            for position in 0..self.bindings.actions[index].bindings.len() {
                let binding = self.bindings.actions[index].bindings[position];
                if binding.key == key
                    && self.modifier_mask(key) == binding.modifiers
                    && !self.inhibited_bindings[index][position]
                {
                    self.held_bindings[index][position] = true;
                }
            }
        }
    }

    fn binding_is_held(&self, binding: Binding) -> bool {
        self.key_is_down(binding.key)
            && (binding.modifiers & CONTROL == 0 || self.modifier_is_down(CONTROL))
            && (binding.modifiers & ALT == 0 || self.modifier_is_down(ALT))
            && (binding.modifiers & SHIFT == 0 || self.modifier_is_down(SHIFT))
            && (binding.modifiers & META == 0 || self.modifier_is_down(META))
    }

    pub(super) fn recompute_actions(&mut self) {
        if self.update_actions() {
            self.close_presses = self.close_presses.saturating_add(1);
        }
    }

    pub(super) fn update_actions(&mut self) -> bool {
        let mut close_pressed = false;
        for index in 0..self.bindings.actions.len() {
            for position in 0..self.bindings.actions[index].bindings.len() {
                if self.held_bindings[index][position] {
                    let binding = self.bindings.actions[index].bindings[position];
                    if !self.binding_is_held(binding) {
                        self.held_bindings[index][position] = false;
                    }
                }
            }
            let now_held = self.held_bindings[index].iter().any(|active| *active);
            let was_held = self.actions[index].held;
            if now_held != was_held {
                self.actions[index].held = now_held;
                let edge = if now_held { Edge::Press } else { Edge::Release };
                let sequence = self.next_sequence();
                if now_held {
                    self.actions[index].pressed_sequence = Some(sequence);
                    if self.bindings.actions[index].name == "close" {
                        close_pressed = true;
                    }
                } else {
                    self.actions[index].released_sequence = Some(sequence);
                }
                self.push_transition(TransitionRecord {
                    action: index,
                    edge,
                    sequence,
                });
            }
        }
        close_pressed
    }

    pub(super) fn push_transition(&mut self, record: TransitionRecord) {
        if self.transition_len == TRANSITION_CAPACITY {
            self.transitions[self.transition_head] = None;
            self.transition_head = (self.transition_head + 1) % TRANSITION_CAPACITY;
            self.transition_len -= 1;
            self.overflow_sequence = Some(record.sequence);
            self.overflow_count = self.overflow_count.saturating_add(1);
        }
        let tail = (self.transition_head + self.transition_len) % TRANSITION_CAPACITY;
        self.transitions[tail] = Some(record);
        self.transition_len += 1;
    }
}
