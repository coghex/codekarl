use ck_input::Key;
use ck_window::NativeEvent;

use crate::Fixture;
use crate::support::{self, KeyboardEvent};

use super::{
    CONTROL, FAMILIES, L_CONTROL, R_CONTROL, code, deliver, down, feed, modifier, pump_all,
    record_only, state, up, watching,
};

// ---------------------------------------------------------------------------------------------
// The table and the normalisation
// ---------------------------------------------------------------------------------------------

/// The native table agrees with ck-input: 81 entries, one per key and one per code, each key's number its place in
/// `Key::ALL` and its name `Key::name`; the modifiers are the codes the specification names.
pub(crate) fn key_table_matches_ck_input() {
    let table = support::key_table();
    assert_eq!(table.len(), ck_input::KEY_COUNT);
    let mut codes: Vec<u16> = table.iter().map(|(code, _, _)| *code).collect();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), ck_input::KEY_COUNT, "one code per key");
    let mut numbers: Vec<u8> = table.iter().map(|(_, key, _)| *key).collect();
    numbers.sort_unstable();
    assert_eq!(
        numbers,
        (0..u8::try_from(ck_input::KEY_COUNT).expect("81")).collect::<Vec<_>>(),
        "one number per key"
    );
    for (code, number, name) in &table {
        let key = Key::ALL[usize::from(*number)];
        assert_eq!(key.name(), name, "code {code}: number {number}");
        assert_eq!(Key::from_name(name), Some(key));
    }
    for (expected, key) in [
        (56, Key::ShiftLeft),
        (60, Key::ShiftRight),
        (59, Key::ControlLeft),
        (62, Key::ControlRight),
        (58, Key::AltLeft),
        (61, Key::AltRight),
        (55, Key::MetaLeft),
        (54, Key::MetaRight),
        (53, Key::Escape),
        (0, Key::KeyA),
        (36, Key::Enter),
    ] {
        assert_eq!(code(key), expected, "{key:?}");
    }
}

/// Every table entry produces its `Key` (down, repeat, up); a modifier's entries are the side-aware cases below.
pub(crate) fn every_table_key_produces_its_key() {
    let mut fixture = Fixture::open(300, 200);
    let modifiers = [54, 55, 56, 58, 59, 60, 61, 62];
    for (code, number, _) in support::key_table() {
        if modifiers.contains(&code) {
            continue;
        }
        let key = Key::ALL[usize::from(number)];
        assert!(support::post_key(code, 0, false, ""));
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(key, true, false)],
            "{key:?} down"
        );
        assert!(support::post_key(code, 0, true, ""));
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(key, true, true)],
            "{key:?} repeat"
        );
        up(key);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(key, false, false)],
            "{key:?} up"
        );
    }
    assert!(!support::native_keys().any_held());
}

/// A code outside the table produces nothing, and none of it reaches the beep path or leaves anything held.
pub(crate) fn unmapped_codes_produce_nothing_and_no_beep() {
    let mut fixture = Fixture::open(300, 200);
    let beeps = support::no_responder_count();
    let seen = support::key_downs_seen();
    // Keypad Enter (76), a code past the table (127) and Caps Lock (57, a modifier-change code the set does not have).
    assert!(support::post_key(76, 0, false, "\r"));
    assert!(support::post_key(127, 0, false, "x"));
    assert!(support::post_keyboard_event(KeyboardEvent::KeyUp, 76, 0));
    assert!(support::post_keyboard_event(
        KeyboardEvent::ModifierChange,
        57,
        1 << 16
    ));
    let pumped = deliver(&mut fixture);
    assert!(pumped.input.is_empty(), "{pumped:?}");
    assert_eq!(
        support::key_downs_seen(),
        seen + 2,
        "the two key-downs reached the view"
    );
    assert_eq!(support::no_responder_count(), beeps, "no beep");
    assert!(!support::native_keys().any_held());
}

/// Every modifier, both sides: down and up are the side's own `Key`. The sequences are the side bits' job: left
/// released while right stays held, right released, and the reverse order.
pub(crate) fn modifiers_are_side_aware() {
    let mut fixture = Fixture::open(300, 200);
    for f in &FAMILIES {
        let name = f.name;
        // Left down, right down, left released (right still held), right released.
        modifier(f.left, f.aggregate | f.left_bit);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.left, true, false)],
            "{name} left down"
        );
        modifier(f.right, f.aggregate | f.left_bit | f.right_bit);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.right, true, false)],
            "{name} right down"
        );
        modifier(f.left, f.aggregate | f.right_bit);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.left, false, false)],
            "{name} left up"
        );
        let native = support::native_keys();
        assert!(
            native.is_held(f.right) && !native.is_held(f.left),
            "{name}: right stays held"
        );
        modifier(f.right, 0);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.right, false, false)],
            "{name} right up"
        );
        assert!(!support::native_keys().any_held(), "{name}");
        // The reverse order.
        modifier(f.right, f.aggregate | f.right_bit);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.right, true, false)],
            "{name} right down"
        );
        modifier(f.left, f.aggregate | f.left_bit | f.right_bit);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.left, true, false)],
            "{name} left down"
        );
        modifier(f.right, f.aggregate | f.left_bit);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.right, false, false)],
            "{name} right up"
        );
        let native = support::native_keys();
        assert!(
            native.is_held(f.left) && !native.is_held(f.right),
            "{name}: left stays held"
        );
        modifier(f.left, 0);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.left, false, false)],
            "{name} left up"
        );
        assert!(!support::native_keys().any_held(), "{name}");
    }
}

/// A mixed-side prefixed binding: `ControlLeft` held, then `ControlRight` held, left released: `Control+KeyR` stays
/// held through the right one. (Deciding from the aggregate Control bit would release it at the left's release.)
pub(crate) fn a_mixed_side_chord_stays_held() {
    let mut fixture = Fixture::open(300, 200);
    let mut mapper = watching();
    modifier(Key::ControlLeft, CONTROL | L_CONTROL);
    modifier(Key::ControlRight, CONTROL | L_CONTROL | R_CONTROL);
    modifier(Key::ControlLeft, CONTROL | R_CONTROL);
    down(Key::KeyR);
    let pumped = deliver(&mut fixture);
    assert_eq!(
        pumped.keys(),
        [
            (Key::ControlLeft, true, false),
            (Key::ControlRight, true, false),
            (Key::ControlLeft, false, false),
            (Key::KeyR, true, false)
        ]
    );
    feed(&mut mapper, &pumped);
    assert!(
        state(&mut mapper, "chord").0,
        "Control+KeyR is held by the right Control"
    );
    modifier(Key::ControlRight, 0);
    feed(&mut mapper, &deliver(&mut fixture));
    assert!(!state(&mut mapper, "chord").0);
    up(Key::KeyR);
    let _ = deliver(&mut fixture);
}

/// With no side bits in the event (some virtual or remote input) the code toggles the side's state, and whenever the
/// family's own bit is clear both sides are released.
pub(crate) fn modifiers_without_side_bits_toggle_and_release_with_the_family() {
    let mut fixture = Fixture::open(300, 200);
    for f in &FAMILIES {
        let name = f.name;
        modifier(f.left, f.aggregate);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.left, true, false)],
            "{name}"
        );
        modifier(f.right, f.aggregate);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.right, true, false)],
            "{name}"
        );
        // Left toggles off while the family bit is still set (right is held).
        modifier(f.left, f.aggregate);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.left, false, false)],
            "{name}"
        );
        assert!(support::native_keys().is_held(f.right), "{name}");
        // The family bit clear: right is released.
        modifier(f.right, 0);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.right, false, false)],
            "{name}"
        );
        assert!(!support::native_keys().any_held(), "{name}");
        // Both held, then a release event whose family bit is clear releases both, whichever side it names.
        modifier(f.left, f.aggregate);
        modifier(f.right, f.aggregate);
        let _ = deliver(&mut fixture);
        modifier(f.left, 0);
        assert_eq!(
            deliver(&mut fixture).keys(),
            [(f.left, false, false), (f.right, false, false)],
            "{name}: a missed release can never outlive the family's own"
        );
        assert!(!support::native_keys().any_held(), "{name}");
    }
}

// ---------------------------------------------------------------------------------------------
// Focus
// ---------------------------------------------------------------------------------------------

/// Resign and become key reach the delegate and are delivered as `FocusLost` / `FocusGained`; a loss clears every
/// native held key and is delivered before anything recorded after it.
pub(crate) fn focus_events_and_the_reset() {
    let mut fixture = Fixture::open(300, 200);
    support::resign_key();
    assert!(support::native_keys().focus_lost_pending);
    assert_eq!(deliver(&mut fixture).input, [NativeEvent::FocusLost]);
    assert!(!support::native_keys().focus_lost_pending, "delivered once");
    assert!(deliver(&mut fixture).input.is_empty());
    support::become_key();
    assert_eq!(deliver(&mut fixture).input, [NativeEvent::FocusGained]);

    // J starts with no modifiers; ControlLeft is pressed afterward, so both unprefixed actions are held. At ControlLeft's press,
    // its own family is excluded (rules 2–3). The focus loss must clear both native and mapper state.
    let mut mapper = watching();
    down(Key::KeyJ);
    modifier(Key::ControlLeft, CONTROL | L_CONTROL);
    feed(&mut mapper, &deliver(&mut fixture));
    assert!(state(&mut mapper, "control").0 && state(&mut mapper, "jay").0);
    assert!(support::native_keys().any_held());
    support::resign_key();
    assert!(
        !support::native_keys().any_held(),
        "the native held bitset was cleared"
    );
    // A key recorded after the loss is delivered after it.
    down(Key::KeyH);
    record_only();
    let pumped = pump_all(&mut fixture);
    assert_eq!(
        pumped.input,
        [
            NativeEvent::FocusLost,
            NativeEvent::Key {
                key: Key::KeyH,
                down: true,
                repeat: false
            }
        ]
    );
    feed(&mut mapper, &pumped);
    assert!(!state(&mut mapper, "control").0 && !state(&mut mapper, "jay").0);
    assert!(
        state(&mut mapper, "aitch").0,
        "the key after the loss is a new press"
    );
    up(Key::KeyH);
    let _ = deliver(&mut fixture);
}
