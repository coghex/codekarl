//! Portable physical-key names, validated action bindings, and a bounded pure input mapper.
//!
//! This crate owns no native keys, window APIs, settings files, logging, dependencies, or unsafe code.
//! A [`Mapper`] is a single-owner state machine; its key-event methods use fixed storage and allocate
//! nothing. Snapshots copy a coherent view and only [`Mapper::acknowledge`] consumes reported edges.

#![deny(unsafe_code)]

mod bindings;
mod key;
mod mapper;
#[cfg(test)]
mod tests;

pub use bindings::{ActionBindings, Binding, Bindings, BindingsError};
pub use key::Key;
pub use mapper::Mapper;

const CONTROL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const META: u8 = 8;
const DEFAULT_ACTIONS: [(&str, &[&str]); 6] = [
    ("move_left", &["KeyA", "ArrowLeft"]),
    ("move_right", &["KeyD", "ArrowRight"]),
    ("move_up", &["KeyW", "ArrowUp"]),
    ("move_down", &["KeyS", "ArrowDown"]),
    ("close", &["Escape"]),
    ("reload_texture", &["KeyR"]),
];

/// Maximum number of supported physical keys in this milestone.
pub const KEY_COUNT: usize = 81;

/// Capacity of the ordered action-transition ring.
pub const TRANSITION_CAPACITY: usize = 256;

/// Capacity of the ordered pointer-event ring.
pub const POINTER_CAPACITY: usize = 64;

/// Capacity of the ordered typed-entry ring (CK-314): at most this many entries between two acknowledged snapshots.
pub const TYPED_CAPACITY: usize = 256;

/// One typed entry (CK-314): a character the system committed for a key (a Unicode scalar value, never a control character), or one of
/// the nine edit commands. Typed entries are one ordered list, apart from the physical keys and the pointer events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypedEntry {
    /// A committed character.
    Char(char),
    /// Delete backward.
    Backspace,
    /// Enter (insert newline).
    Enter,
    /// Tab.
    Tab,
    /// Shift+Tab, kept distinct from Tab even if Shift is released before the UI consumes it.
    Backtab,
    /// Move left.
    Left,
    /// Move right.
    Right,
    /// Delete forward.
    Delete,
    /// Move up.
    Up,
    /// Move down.
    Down,
}

#[derive(Clone, Copy, Debug)]
struct TypedRecord {
    entry: TypedEntry,
    sequence: u128,
}

/// Pointer positions and scroll amounts are measured in 1/256 of a point or unit.
pub const POINTER_FRACTION: i32 = 256;

/// A pointer position in the window-content coordinate system (top-left origin, y down), in 1/256 points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PointerPosition {
    /// Horizontal position in 1/256 points.
    pub x: i32,
    /// Vertical position in 1/256 points.
    pub y: i32,
}

impl PointerPosition {
    /// Converts finite point coordinates to the mapper's fixed point representation.
    #[must_use]
    pub fn from_points(x: f64, y: f64) -> Option<Self> {
        fn fixed(value: f64) -> Option<i32> {
            if !value.is_finite() {
                return None;
            }
            let scaled = (value * f64::from(POINTER_FRACTION)).round();
            if scaled < f64::from(i32::MIN) || scaled > f64::from(i32::MAX) {
                return None;
            }
            // Bounds are checked and the value was rounded to an integer above.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the finite rounded value is range-checked against i32"
            )]
            Some(scaled as i32)
        }
        Some(Self {
            x: fixed(x)?,
            y: fixed(y)?,
        })
    }
}

/// The unit supplied by a scroll source. GLFW always reports lines; Cocoa preserves precise point deltas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScrollUnit {
    /// A conventional mouse-wheel line.
    Lines,
    /// A precise trackpad delta in points.
    Points,
}

/// A mouse button other than the left button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerButton {
    /// The middle mouse button.
    Middle,
    /// The right mouse button.
    Right,
}

/// One ordered mouse event, with its own position so a later move cannot change a scroll anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerEvent {
    /// The left button went down.
    Down(PointerPosition),
    /// The pointer moved.
    Move(PointerPosition),
    /// The left button went up.
    Up(PointerPosition),
    /// A non-left button went down. It does not affect the left-button held state.
    ButtonDown {
        /// The non-left button.
        button: PointerButton,
        /// Position of this button event.
        position: PointerPosition,
    },
    /// A non-left button went up. It does not affect the left-button held state.
    ButtonUp {
        /// The non-left button.
        button: PointerButton,
        /// Position of this button event.
        position: PointerPosition,
    },
    /// A vertical scroll amount in 1/256 of the selected unit.
    Scroll {
        /// Cursor position at this scroll event.
        position: PointerPosition,
        /// Signed amount in 1/256 units.
        amount: i32,
        /// Whether the amount is a line or point delta.
        unit: ScrollUnit,
    },
}

impl PointerEvent {
    fn position(self) -> PointerPosition {
        match self {
            Self::Down(position)
            | Self::Move(position)
            | Self::Up(position)
            | Self::ButtonDown { position, .. }
            | Self::ButtonUp { position, .. }
            | Self::Scroll { position, .. } => position,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PointerRecord {
    event: PointerEvent,
    sequence: u128,
}

/// The kind of action transition recorded in a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The action became held.
    Press,
    /// The action stopped being held.
    Release,
}

/// One ordered action edge in an input snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    /// The action name.
    pub action: String,
    /// The edge direction.
    pub edge: Edge,
}

/// One action's coherent state in an input snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionSnapshot {
    /// The action name.
    pub name: String,
    /// Whether any binding is currently satisfied.
    pub held: bool,
    /// Whether a press occurred since the last acknowledged snapshot.
    pub pressed: bool,
    /// Whether a release occurred since the last acknowledged snapshot.
    pub released: bool,
}

/// An immutable copy of the mapper state at one sequence watermark.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "snapshot flags are independent latched input conditions"
)]
pub struct InputSnapshot {
    /// Monotonic snapshot identifier used by [`Mapper::acknowledge`].
    pub sequence: u128,
    /// Per-action held state and latched edges, sorted by action name.
    pub actions: Vec<ActionSnapshot>,
    /// Ordered transition detail still retained by the bounded ring.
    pub transitions: Vec<Transition>,
    /// Whether transition detail has overflowed since the last acknowledgement.
    pub overflow: bool,
    /// Whether focus loss occurred since the last acknowledgement.
    pub reset: bool,
    /// Cumulative, saturating count of discarded transition records.
    pub overflow_count: u64,
    /// Ordered pointer detail retained for this snapshot.
    pub pointer_events: Vec<PointerEvent>,
    /// Latest known pointer position, even when the detail ring overflowed.
    pub pointer_position: Option<PointerPosition>,
    /// Whether the left button is held now.
    pub pointer_held: bool,
    /// Whether pointer detail overflowed since the last acknowledged snapshot.
    pub pointer_overflow: bool,
    /// The typed entries not yet acknowledged, in the order typed (at most [`TYPED_CAPACITY`]).
    pub typed: Vec<TypedEntry>,
    /// Whether entries were dropped at the bound since the last acknowledged snapshot.
    pub typed_lost: bool,
    /// The text-input epoch: the generation of the latest request that turned typing on or off and was applied
    /// ([`Mapper::reset_typed`]). Entries gathered under an older epoch were discarded by that reset.
    pub typed_epoch: u64,
    /// One key-capture result not yet acknowledged by the UI.
    pub capture: Option<CaptureResult>,
}

/// The outcome of one key-capture request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureResult {
    /// The identifier supplied by the requester.
    pub id: String,
    /// The captured binding or cancellation reason.
    pub outcome: CaptureOutcome,
}

/// A key-capture outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureOutcome {
    /// Canonical physical binding string, including modifier prefixes.
    Binding(String),
    /// Why the request ended without a binding.
    Cancelled(CaptureCancelReason),
}

/// Why a key-capture request was cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureCancelReason {
    /// A newer capture replaced it.
    Replaced,
    /// The requester cancelled it.
    Requested,
    /// Focus was lost or the window became unavailable.
    Focus,
}

#[derive(Clone, Debug)]
struct CaptureSession {
    id: String,
    owned_key: Option<Key>,
    completed: bool,
}

/// The final physical state of every supported key, with the taps a native layer could not deliver in order, as one
/// resynchronisation input for [`Mapper::resync`] (`docs/scene-design.md` §10.2).
///
/// `held` is exact: the keys down now. `pressed` and `released` are the per-key **loss latches**: a key is in `pressed`
/// if a press of it was in a discarded transition, in `released` if a release was. They are evidence of taps, never of
/// order. One bit per key in each of three sets, in fixed storage; bits beyond [`KEY_COUNT`] are ignored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct KeyStates {
    held: [u64; 2],
    pressed: [u64; 2],
    released: [u64; 2],
}

impl KeyStates {
    /// Every key up and no latch set.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            held: [0; 2],
            pressed: [0; 2],
            released: [0; 2],
        }
    }

    fn clear_key(&mut self, key: Key) {
        let index = key.index();
        let bit = !(1_u64 << (index % 64));
        self.held[index / 64] &= bit;
        self.pressed[index / 64] &= bit;
        self.released[index / 64] &= bit;
    }

    /// The three sets as the words a native layer keeps them in (bit `n % 64` of word `n / 64` is the key whose
    /// position in [`Key::ALL`] is `n`); bits beyond the supported keys are cleared.
    #[must_use]
    pub const fn from_words(held: [u64; 2], pressed: [u64; 2], released: [u64; 2]) -> Self {
        let mask = [u64::MAX, (1_u64 << (KEY_COUNT - 64)) - 1];
        Self {
            held: [held[0] & mask[0], held[1] & mask[1]],
            pressed: [pressed[0] & mask[0], pressed[1] & mask[1]],
            released: [released[0] & mask[0], released[1] & mask[1]],
        }
    }

    /// Marks `key` held now.
    pub fn set_held(&mut self, key: Key) {
        Self::set(&mut self.held, key);
    }

    /// Marks `key` as pressed in a discarded transition.
    pub fn set_pressed(&mut self, key: Key) {
        Self::set(&mut self.pressed, key);
    }

    /// Marks `key` as released in a discarded transition.
    pub fn set_released(&mut self, key: Key) {
        Self::set(&mut self.released, key);
    }

    /// Whether `key` is held now.
    #[must_use]
    pub const fn is_held(&self, key: Key) -> bool {
        Self::get(&self.held, key)
    }

    /// Whether a press of `key` was in a discarded transition.
    #[must_use]
    pub const fn was_pressed(&self, key: Key) -> bool {
        Self::get(&self.pressed, key)
    }

    /// Whether a release of `key` was in a discarded transition.
    #[must_use]
    pub const fn was_released(&self, key: Key) -> bool {
        Self::get(&self.released, key)
    }

    const fn get(words: &[u64; 2], key: Key) -> bool {
        let index = key.index();
        words[index / 64] & (1_u64 << (index % 64)) != 0
    }

    fn set(words: &mut [u64; 2], key: Key) {
        let index = key.index();
        words[index / 64] |= 1_u64 << (index % 64);
    }
}

#[derive(Clone, Copy, Debug)]
struct TransitionRecord {
    action: usize,
    edge: Edge,
    sequence: u128,
}

#[derive(Clone, Copy, Debug, Default)]
struct ActionState {
    held: bool,
    pressed_sequence: Option<u128>,
    released_sequence: Option<u128>,
}
