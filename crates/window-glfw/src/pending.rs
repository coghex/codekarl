//! The bounded callback state GLFW's pump hands over.
//!
//! Callbacks only update fixed-size state and never call GLFW. The callback and pump both run on the
//! process's main thread, but `RefCell` keeps the callback boundary explicit without making the state
//! `Sync` or introducing locks.

use std::cell::{Cell, RefCell};

use ck_input::{Key, KeyStates, PointerEvent, PointerPosition, TRANSITION_CAPACITY};
use ck_window::{NativeEvent, Wait};

/// GLFW names these tokens for US-layout positions on every supported platform (glfw3.h, Keyboard keys).
const KEY_MAP: [(i32, Key); ck_input::KEY_COUNT] = [
    (crate::ffi::KEY_A, Key::KeyA),
    (crate::ffi::KEY_B, Key::KeyB),
    (crate::ffi::KEY_C, Key::KeyC),
    (crate::ffi::KEY_D, Key::KeyD),
    (crate::ffi::KEY_E, Key::KeyE),
    (crate::ffi::KEY_F, Key::KeyF),
    (crate::ffi::KEY_G, Key::KeyG),
    (crate::ffi::KEY_H, Key::KeyH),
    (crate::ffi::KEY_I, Key::KeyI),
    (crate::ffi::KEY_J, Key::KeyJ),
    (crate::ffi::KEY_K, Key::KeyK),
    (crate::ffi::KEY_L, Key::KeyL),
    (crate::ffi::KEY_M, Key::KeyM),
    (crate::ffi::KEY_N, Key::KeyN),
    (crate::ffi::KEY_O, Key::KeyO),
    (crate::ffi::KEY_P, Key::KeyP),
    (crate::ffi::KEY_Q, Key::KeyQ),
    (crate::ffi::KEY_R, Key::KeyR),
    (crate::ffi::KEY_S, Key::KeyS),
    (crate::ffi::KEY_T, Key::KeyT),
    (crate::ffi::KEY_U, Key::KeyU),
    (crate::ffi::KEY_V, Key::KeyV),
    (crate::ffi::KEY_W, Key::KeyW),
    (crate::ffi::KEY_X, Key::KeyX),
    (crate::ffi::KEY_Y, Key::KeyY),
    (crate::ffi::KEY_Z, Key::KeyZ),
    (crate::ffi::KEY_0, Key::Digit0),
    (crate::ffi::KEY_1, Key::Digit1),
    (crate::ffi::KEY_2, Key::Digit2),
    (crate::ffi::KEY_3, Key::Digit3),
    (crate::ffi::KEY_4, Key::Digit4),
    (crate::ffi::KEY_5, Key::Digit5),
    (crate::ffi::KEY_6, Key::Digit6),
    (crate::ffi::KEY_7, Key::Digit7),
    (crate::ffi::KEY_8, Key::Digit8),
    (crate::ffi::KEY_9, Key::Digit9),
    (crate::ffi::KEY_F1, Key::F1),
    (crate::ffi::KEY_F2, Key::F2),
    (crate::ffi::KEY_F3, Key::F3),
    (crate::ffi::KEY_F4, Key::F4),
    (crate::ffi::KEY_F5, Key::F5),
    (crate::ffi::KEY_F6, Key::F6),
    (crate::ffi::KEY_F7, Key::F7),
    (crate::ffi::KEY_F8, Key::F8),
    (crate::ffi::KEY_F9, Key::F9),
    (crate::ffi::KEY_F10, Key::F10),
    (crate::ffi::KEY_F11, Key::F11),
    (crate::ffi::KEY_F12, Key::F12),
    (crate::ffi::KEY_UP, Key::ArrowUp),
    (crate::ffi::KEY_DOWN, Key::ArrowDown),
    (crate::ffi::KEY_LEFT, Key::ArrowLeft),
    (crate::ffi::KEY_RIGHT, Key::ArrowRight),
    (crate::ffi::KEY_ESCAPE, Key::Escape),
    (crate::ffi::KEY_SPACE, Key::Space),
    (crate::ffi::KEY_ENTER, Key::Enter),
    (crate::ffi::KEY_TAB, Key::Tab),
    (crate::ffi::KEY_BACKSPACE, Key::Backspace),
    (crate::ffi::KEY_DELETE, Key::Delete),
    (crate::ffi::KEY_HOME, Key::Home),
    (crate::ffi::KEY_END, Key::End),
    (crate::ffi::KEY_PAGE_UP, Key::PageUp),
    (crate::ffi::KEY_PAGE_DOWN, Key::PageDown),
    (crate::ffi::KEY_MINUS, Key::Minus),
    (crate::ffi::KEY_EQUAL, Key::Equal),
    (crate::ffi::KEY_LEFT_BRACKET, Key::BracketLeft),
    (crate::ffi::KEY_RIGHT_BRACKET, Key::BracketRight),
    (crate::ffi::KEY_BACKSLASH, Key::Backslash),
    (crate::ffi::KEY_SEMICOLON, Key::Semicolon),
    (crate::ffi::KEY_APOSTROPHE, Key::Quote),
    (crate::ffi::KEY_COMMA, Key::Comma),
    (crate::ffi::KEY_PERIOD, Key::Period),
    (crate::ffi::KEY_SLASH, Key::Slash),
    (crate::ffi::KEY_GRAVE_ACCENT, Key::Backquote),
    (crate::ffi::KEY_LEFT_SHIFT, Key::ShiftLeft),
    (crate::ffi::KEY_RIGHT_SHIFT, Key::ShiftRight),
    (crate::ffi::KEY_LEFT_CONTROL, Key::ControlLeft),
    (crate::ffi::KEY_RIGHT_CONTROL, Key::ControlRight),
    (crate::ffi::KEY_LEFT_ALT, Key::AltLeft),
    (crate::ffi::KEY_RIGHT_ALT, Key::AltRight),
    (crate::ffi::KEY_LEFT_SUPER, Key::MetaLeft),
    (crate::ffi::KEY_RIGHT_SUPER, Key::MetaRight),
];

pub(crate) fn key_from_glfw(token: i32) -> Option<Key> {
    if token == crate::ffi::KEY_UNKNOWN {
        return None;
    }
    KEY_MAP
        .iter()
        .find_map(|(candidate, key)| (*candidate == token).then_some(*key))
}

/// What caused the close request that is waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseSource {
    /// The window's close button (GLFW's close callback).
    Button,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Transition {
    key: Key,
    down: bool,
    repeat: bool,
}

/// Key/focus state kept separate from the small window-state cells.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "callback state preserves independent exact key and pointer held/loss conditions"
)]
struct InputPending {
    held: [bool; ck_input::KEY_COUNT],
    ring: [Option<Transition>; TRANSITION_CAPACITY],
    head: usize,
    len: usize,
    latches: KeyStates,
    overflow: bool,
    focus_lost: bool,
    focus_gain_at: Option<usize>,
    focus_gain_after_lost: bool,
    pointers: [Option<PointerEvent>; 64],
    pointer_head: usize,
    pointer_len: usize,
    pointer_position: Option<PointerPosition>,
    pointer_held: bool,
    pointer_overflow: bool,
}

impl Default for InputPending {
    fn default() -> Self {
        Self {
            held: [false; ck_input::KEY_COUNT],
            ring: [None; TRANSITION_CAPACITY],
            head: 0,
            len: 0,
            latches: KeyStates::new(),
            overflow: false,
            focus_lost: false,
            focus_gain_at: None,
            focus_gain_after_lost: false,
            pointers: [None; 64],
            pointer_head: 0,
            pointer_len: 0,
            pointer_position: None,
            pointer_held: false,
            pointer_overflow: false,
        }
    }
}

impl InputPending {
    fn record_key(&mut self, key: Key, down: bool, repeat: bool) {
        let index = key as usize;
        let was_down = self.held[index];
        if repeat {
            if !down || !was_down {
                return;
            }
        } else if was_down == down {
            return;
        }
        self.held[index] = down;
        if self.overflow {
            if !repeat {
                latch(&mut self.latches, key, down);
            }
            return;
        }
        if self.len == TRANSITION_CAPACITY {
            let discarded = self.ring[self.head]
                .take()
                .expect("a full ring has a transition at its head");
            if !discarded.repeat {
                latch(&mut self.latches, discarded.key, discarded.down);
            }
            self.head = (self.head + 1) % TRANSITION_CAPACITY;
            self.len -= 1;
            self.overflow = true;
            if let Some(position) = &mut self.focus_gain_at
                && *position > 0
            {
                *position -= 1;
                self.focus_gain_after_lost = true;
            }
        }
        let tail = (self.head + self.len) % TRANSITION_CAPACITY;
        self.ring[tail] = Some(Transition { key, down, repeat });
        self.len += 1;
    }

    fn focus_lost(&mut self) {
        self.held.fill(false);
        self.ring = [None; TRANSITION_CAPACITY];
        self.head = 0;
        self.len = 0;
        self.latches = KeyStates::new();
        self.overflow = false;
        self.focus_lost = true;
        self.focus_gain_at = None;
        self.focus_gain_after_lost = false;
        self.pointers = [None; 64];
        self.pointer_head = 0;
        self.pointer_len = 0;
        self.pointer_held = false;
        self.pointer_overflow = false;
    }

    fn focus_gained(&mut self) {
        if self.focus_gain_at.is_none() {
            self.focus_gain_at = Some(self.len);
            // If overflow has already discarded pre-gain detail, the gain follows that lost prefix.
            self.focus_gain_after_lost = self.overflow;
        }
    }

    fn is_pending(&self) -> bool {
        self.len > 0
            || self.overflow
            || self.focus_lost
            || self.focus_gain_at.is_some()
            || self.pointer_len > 0
            || self.pointer_overflow
    }

    fn take(&mut self) -> Vec<NativeEvent> {
        let mut out = Vec::with_capacity(self.len + 3);
        if std::mem::take(&mut self.focus_lost) {
            out.push(NativeEvent::FocusLost);
        }

        if self.overflow {
            while self.len > 0 {
                let transition = self.ring[self.head]
                    .take()
                    .expect("a queued position has a transition");
                if !transition.repeat {
                    latch(&mut self.latches, transition.key, transition.down);
                }
                self.head = (self.head + 1) % TRANSITION_CAPACITY;
                self.len -= 1;
            }
            let states = self.states();
            let gain_before_resync = self.focus_gain_at == Some(0) && !self.focus_gain_after_lost;
            if gain_before_resync {
                out.push(NativeEvent::FocusGained);
            }
            out.push(NativeEvent::KeyResync(states));
            if self.focus_gain_at.is_some() && !gain_before_resync {
                out.push(NativeEvent::FocusGained);
            }
        } else {
            let gain_at = self.focus_gain_at;
            for position in 0..=self.len {
                if gain_at == Some(position) {
                    out.push(NativeEvent::FocusGained);
                }
                if position < self.len {
                    let transition = self.ring[self.head]
                        .take()
                        .expect("a queued position has a transition");
                    out.push(NativeEvent::Key {
                        key: transition.key,
                        down: transition.down,
                        repeat: transition.repeat,
                    });
                    self.head = (self.head + 1) % TRANSITION_CAPACITY;
                }
            }
            self.len = 0;
            self.head = 0;
        }

        self.latches = KeyStates::new();
        self.overflow = false;
        self.focus_gain_at = None;
        self.focus_gain_after_lost = false;
        for offset in 0..self.pointer_len {
            if let Some(event) = self.pointers[(self.pointer_head + offset) % 64] {
                out.push(NativeEvent::Pointer(event));
            }
        }
        if self.pointer_overflow
            && let Some(position) = self.pointer_position
        {
            out.push(NativeEvent::PointerOverflow {
                position,
                held: self.pointer_held,
            });
        }
        self.pointers = [None; 64];
        self.pointer_head = 0;
        self.pointer_len = 0;
        self.pointer_overflow = false;
        out
    }

    fn pointer(&mut self, event: PointerEvent) {
        let position = match event {
            PointerEvent::Down(p) | PointerEvent::Move(p) | PointerEvent::Up(p) => p,
            PointerEvent::ButtonDown { position, .. }
            | PointerEvent::ButtonUp { position, .. }
            | PointerEvent::Scroll { position, .. } => position,
        };
        self.pointer_position = Some(position);
        match event {
            PointerEvent::Down(_) => self.pointer_held = true,
            PointerEvent::Up(_) => self.pointer_held = false,
            _ => {}
        }
        if self.pointer_len == 64 {
            self.pointers[self.pointer_head] = None;
            self.pointer_head = (self.pointer_head + 1) % 64;
            self.pointer_len -= 1;
            self.pointer_overflow = true;
        }
        let tail = (self.pointer_head + self.pointer_len) % 64;
        self.pointers[tail] = Some(event);
        self.pointer_len += 1;
    }

    fn states(&self) -> KeyStates {
        let mut states = self.latches;
        for key in Key::ALL {
            if self.held[key as usize] {
                states.set_held(key);
            }
        }
        states
    }
}

fn latch(states: &mut KeyStates, key: Key, down: bool) {
    if down {
        states.set_pressed(key);
    } else {
        states.set_released(key);
    }
}

/// The pending state: close, latest pixel size, size query, redraw, focus/minimise, and bounded key input.
#[derive(Debug, Default)]
pub(crate) struct Pending {
    close: Cell<Option<CloseSource>>,
    absorbed: Cell<u32>,
    size: Cell<Option<(u32, u32)>>,
    query_size: Cell<bool>,
    display: Cell<bool>,
    minimized: Cell<Option<bool>>,
    input: RefCell<InputPending>,
}

/// What one pump takes out of the pending state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Taken {
    pub(crate) close: Option<CloseSource>,
    pub(crate) absorbed: u32,
    pub(crate) size: Option<(u32, u32)>,
    pub(crate) query_size: bool,
    pub(crate) display: bool,
    pub(crate) minimized: Option<bool>,
    pub(crate) input: Vec<NativeEvent>,
}

impl Pending {
    /// Records a close-button request. A request already waiting keeps its source and absorbs later presses.
    pub(crate) fn record_close(&self) {
        if self.close.get().is_none() {
            self.close.set(Some(CloseSource::Button));
        } else {
            self.absorbed.set(self.absorbed.get().saturating_add(1));
        }
    }

    /// Records a key transition if it changes held state, or a repeat for a held key.
    pub(crate) fn record_key(&self, key: Key, down: bool, repeat: bool) {
        self.input.borrow_mut().record_key(key, down, repeat);
    }

    pub(crate) fn record_pointer(&self, event: PointerEvent) {
        self.input.borrow_mut().pointer(event);
    }

    /// Records focus loss and resets all older key detail; later callbacks remain ordered after it.
    pub(crate) fn record_focus_lost(&self) {
        self.input.borrow_mut().focus_lost();
    }

    /// Records one pending focus gain at its position among retained key records.
    pub(crate) fn record_focus_gained(&self) {
        self.input.borrow_mut().focus_gained();
    }

    /// Records the latest iconify state for this drain.
    pub(crate) fn record_minimized(&self, minimized: bool) {
        self.minimized.set(Some(minimized));
    }

    /// Records the latest framebuffer size (the callback's own values).
    pub(crate) fn record_size(&self, width: u32, height: u32) {
        self.size.set(Some((width, height)));
    }

    /// Records that the content scale changed: the pump reads the size once GLFW has returned.
    pub(crate) fn record_scale_changed(&self) {
        self.query_size.set(true);
    }

    /// Records that the window needs to be drawn again.
    pub(crate) fn record_display(&self) {
        self.display.set(true);
    }

    /// Whether anything is waiting to be handed over.
    pub(crate) fn is_pending(&self) -> bool {
        self.close.get().is_some()
            || self.size.get().is_some()
            || self.query_size.get()
            || self.display.get()
            || self.minimized.get().is_some()
            || self.input.borrow().is_pending()
    }

    /// Takes everything and clears the state.
    pub(crate) fn take(&self) -> Taken {
        Taken {
            close: self.close.take(),
            absorbed: self.absorbed.take(),
            size: self.size.take(),
            query_size: self.query_size.take(),
            display: self.display.take(),
            minimized: self.minimized.take(),
            input: self.input.borrow_mut().take(),
        }
    }
}

/// The wait a pump really makes: a blocking pump with state already waiting does not block.
pub(crate) fn effective_wait(wait: Wait, pending: bool) -> Wait {
    if pending { Wait::Poll } else { wait }
}

/// Convert a deadline to GLFW's required positive finite seconds, clamping very long waits.
pub(crate) fn timeout_seconds(
    deadline: std::time::Instant,
    now: std::time::Instant,
) -> Option<f64> {
    let remaining = deadline.saturating_duration_since(now);
    if remaining.is_zero() {
        None
    } else {
        Some(
            remaining
                .min(std::time::Duration::from_secs(86_400))
                .as_secs_f64(),
        )
    }
}

#[cfg(test)]
mod tests;
