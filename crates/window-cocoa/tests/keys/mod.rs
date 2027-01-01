//! Normalised keys and focus, side-aware modifiers and the bounded recording with its reconciliation (CK-121), all
//! driven by **marked** synthetic events through the real dispatch (`sendEvent:`), the content view's responder
//! methods and the pump. `drain_events` dispatches what is queued without handing anything over, so a case can hold the
//! pump until the point it states. These are cases of `window_cocoa.rs` (they run in its worker processes, quiet and
//! with the owner typing).

mod recovery;
mod table;
mod typing;

use std::sync::OnceLock;

use ck_input::{Bindings, Key, KeyStates, Mapper};
use ck_window::{NativeEvent, Wait};

use crate::Fixture;
use crate::support::{self, KeyboardEvent, Pumped};

pub(crate) use recovery::{
    a_prefixed_close_binding_closes_only_through_a_chord_held_now,
    a_tap_in_the_discarded_span_is_latched_and_escape_still_closes,
    bounded_recording_resyncs_to_the_native_state,
    every_transition_is_delivered_or_latched_exactly_once,
    focus_loss_with_a_pending_overflow_delivers_no_resync, recovery_over_capped_pumps,
    schedule_a_a_stale_modifier_is_not_replayed, schedule_b_an_unknown_order_invents_no_chord,
};
pub(crate) use table::{
    a_mixed_side_chord_stays_held, every_table_key_produces_its_key, focus_events_and_the_reset,
    key_table_matches_ck_input, modifiers_are_side_aware,
    modifiers_without_side_bits_toggle_and_release_with_the_family,
    unmapped_codes_produce_nothing_and_no_beep,
};
pub(crate) use typing::{
    a_focus_gain_and_a_resync_keep_the_order_of_their_first_records,
    a_focus_gain_keeps_its_place_among_the_keys_recorded_around_it,
    discarded_repeats_are_no_presses,
    input_recorded_while_a_pump_dispatches_waits_for_the_next_pump,
    recorded_keys_and_focus_do_not_let_a_pump_sleep, typing_reaches_no_window,
};

/// The family bits of `NSEvent.modifierFlags` (`NSEventModifierFlagShift`, `Control`, `Option`, `Command`).
const SHIFT: u64 = 1 << 17;
const CONTROL: u64 = 1 << 18;
const OPTION: u64 = 1 << 19;
const COMMAND: u64 = 1 << 20;
/// The device-dependent side bits (`IOKit`'s `hidsystem/IOLLEvent.h`, `NX_DEVICE*KEYMASK`).
const L_CONTROL: u64 = 0x0000_0001;
const L_SHIFT: u64 = 0x0000_0002;
const R_SHIFT: u64 = 0x0000_0004;
const L_COMMAND: u64 = 0x0000_0008;
const R_COMMAND: u64 = 0x0000_0010;
const L_OPTION: u64 = 0x0000_0020;
const R_OPTION: u64 = 0x0000_0040;
const R_CONTROL: u64 = 0x0000_2000;

/// One modifier family: its two keys, its family bit and its two side bits.
struct Family {
    name: &'static str,
    left: Key,
    right: Key,
    aggregate: u64,
    left_bit: u64,
    right_bit: u64,
}

const FAMILIES: [Family; 4] = [
    Family {
        name: "Shift",
        left: Key::ShiftLeft,
        right: Key::ShiftRight,
        aggregate: SHIFT,
        left_bit: L_SHIFT,
        right_bit: R_SHIFT,
    },
    Family {
        name: "Control",
        left: Key::ControlLeft,
        right: Key::ControlRight,
        aggregate: CONTROL,
        left_bit: L_CONTROL,
        right_bit: R_CONTROL,
    },
    Family {
        name: "Option",
        left: Key::AltLeft,
        right: Key::AltRight,
        aggregate: OPTION,
        left_bit: L_OPTION,
        right_bit: R_OPTION,
    },
    Family {
        name: "Command",
        left: Key::MetaLeft,
        right: Key::MetaRight,
        aggregate: COMMAND,
        left_bit: L_COMMAND,
        right_bit: R_COMMAND,
    },
];

/// The macOS virtual key code of `key`, from the native table.
fn code(key: Key) -> u16 {
    static TABLE: OnceLock<Vec<(u16, u8, String)>> = OnceLock::new();
    TABLE
        .get_or_init(support::key_table)
        .iter()
        .find(|(_, _, name)| name == key.name())
        .map_or_else(
            || panic!("{} is not in the key table", key.name()),
            |(code, _, _)| *code,
        )
}

fn down(key: Key) {
    assert!(support::post_key(code(key), 0, false, ""), "{key:?}");
}

fn up(key: Key) {
    assert!(
        support::post_keyboard_event(KeyboardEvent::KeyUp, code(key), 0),
        "{key:?}"
    );
}

fn modifier(key: Key, flags: u64) {
    assert!(
        support::post_keyboard_event(KeyboardEvent::ModifierChange, code(key), flags),
        "{key:?}"
    );
}

/// The ordinary way: dispatch everything queued, then pump (the cap is the loop's default, 64).
fn deliver(fixture: &mut Fixture) -> Pumped {
    fixture.drain()
}

/// Dispatches everything queued and **does not hand it over**: it is recorded natively and waits for the next pump.
fn record_only() {
    support::drain_events();
}

/// One pump with a cap large enough for anything the ring holds.
fn pump_all(fixture: &mut Fixture) -> Pumped {
    fixture.pump(Wait::Poll, 1000)
}

/// 150 key-down / key-up pairs of an unrelated key: 300 transitions, enough to overflow the ring of 256.
fn fill(fixture: &Fixture) {
    let _ = fixture;
    assert!(support::record_keys(150, code(Key::KeyZ)));
}

fn only_resync(pumped: &Pumped) -> KeyStates {
    match pumped.input.as_slice() {
        [NativeEvent::KeyResync(states)] => *states,
        other => panic!("exactly one resync was expected, not {other:?}"),
    }
}

/// Feeds what a pump handed over to a mapper, as the loop does.
fn feed(mapper: &mut Mapper, pumped: &Pumped) {
    for event in &pumped.input {
        match event {
            NativeEvent::Key { key, down, repeat } => mapper.key(*key, *down, *repeat),
            NativeEvent::KeyResync(states) => mapper.resync(states),
            NativeEvent::FocusLost => mapper.focus_lost(),
            _ => {}
        }
    }
}

fn bindings(entries: &[(&str, &[&str])]) -> Bindings {
    Bindings::from_entries(entries.iter().map(|(action, keys)| {
        (
            (*action).to_owned(),
            keys.iter().map(|key| (*key).to_owned()).collect(),
        )
    }))
    .expect("valid bindings")
}

/// The default bindings plus the actions the schedules look at.
fn watching() -> Mapper {
    Mapper::new(bindings(&[
        ("chord", &["Control+KeyR"]),
        ("control", &["ControlLeft"]),
        ("jay", &["KeyJ"]),
        ("aitch", &["KeyH"]),
    ]))
}

/// The state of the named action in a snapshot: `(held, pressed, released)`.
fn state(mapper: &mut Mapper, name: &str) -> (bool, bool, bool) {
    let snapshot = mapper.snapshot();
    let action = snapshot
        .actions
        .iter()
        .find(|action| action.name == name)
        .unwrap_or_else(|| panic!("no action {name}"));
    (action.held, action.pressed, action.released)
}
