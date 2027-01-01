use std::time::Duration;

use ck_input::Key;
use ck_window::{NativeEvent, Wait};

use crate::support::{self, KeyboardEvent, Pumped, Scheduled};
use crate::{ESCAPE, Fixture};

use super::{
    CONTROL, L_CONTROL, R_SHIFT, SHIFT, code, deliver, down, feed, only_resync, pump_all,
    record_only, state, up, watching,
};

// ---------------------------------------------------------------------------------------------
// Typing
// ---------------------------------------------------------------------------------------------

/// The owner's typing (unmarked key-downs, repeats, key-ups, modifier changes, Escape among them) reaches nothing: the
/// filter's counter rises, no `Key` event, held key, close or beep appears, with or without the typist thread.
pub(crate) fn typing_reaches_no_window() {
    let mut fixture = Fixture::open(300, 200);
    let dropped = support::filtered_keys();
    let beeps = support::no_responder_count();
    let seen = support::key_downs_seen();
    assert!(support::post_unmarked_key(ESCAPE, 0, false, "\u{1b}"));
    assert!(support::post_unmarked_key(ESCAPE, 0, true, "\u{1b}"));
    assert!(support::post_unmarked_keyboard_event(
        KeyboardEvent::KeyUp,
        ESCAPE,
        0
    ));
    assert!(support::post_unmarked_keyboard_event(
        KeyboardEvent::ModifierChange,
        code(Key::ControlLeft),
        CONTROL | L_CONTROL
    ));
    assert!(support::post_unmarked_keyboard_event(
        KeyboardEvent::ModifierChange,
        code(Key::ShiftRight),
        SHIFT | R_SHIFT
    ));
    let mut total = Pumped::default();
    let until =
        std::time::Instant::now() + Duration::from_millis(if crate::typing() { 400 } else { 50 });
    while std::time::Instant::now() < until {
        total.merge(deliver(&mut fixture));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        total.input.is_empty(),
        "no Key or focus event from typing: {total:?}"
    );
    assert_eq!(total.close_source, 0);
    assert!(!support::native_keys().any_held());
    assert!(
        support::filtered_keys() >= dropped + 5,
        "the filter dropped them"
    );
    assert_eq!(
        support::key_downs_seen(),
        seen,
        "none reached the content view"
    );
    assert_eq!(support::no_responder_count(), beeps, "no beep");
}

/// Recorded keys are pending state: with no native event queued, a pump that is asked to wait returns at once with
/// them (the wake of the recording and every incidental event are taken off the queue, so only the pending-state
/// branch can end the wait), and a focus loss, which is not a ring entry, counts too.
pub(crate) fn recorded_keys_and_focus_do_not_let_a_pump_sleep() {
    let mut fixture = Fixture::open(300, 200);
    for focus in [false, true] {
        if focus {
            support::resign_key();
        } else {
            assert!(support::record_keys(1, code(Key::KeyZ)));
        }
        assert!(
            support::discard_wake_events() >= 1,
            "the recording posted a wake, which the test removes to test the pending-state branch"
        );
        for _ in 0..3 {
            support::drain_events();
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = support::discard_wake_events();
        support::post_marker_after(Duration::from_secs(4), 9);
        let marker0 = support::markers_dispatched();
        let started = std::time::Instant::now();
        let pumped = fixture.pump(Wait::UntilEvent, 64);
        assert!(!pumped.input.is_empty(), "{pumped:?}");
        assert!(
            started.elapsed() < Duration::from_millis(1500),
            "a pump with recorded keys or focus does not sleep ({:?})",
            started.elapsed()
        );
        assert_eq!(support::markers_dispatched(), marker0);
        let _ = fixture.drain();
    }
}

/// An auto-repeat is no press, also when it is the transition that was discarded: 300 repeats of a key already held
/// overflow the ring, and the resync neither reports a press of it nor makes the mapper see a new one.
pub(crate) fn discarded_repeats_are_no_presses() {
    let mut fixture = Fixture::open(300, 200);
    let mut mapper = watching();
    down(Key::KeyJ);
    feed(&mut mapper, &deliver(&mut fixture));
    let snapshot = mapper.snapshot();
    mapper.acknowledge(snapshot.sequence);
    assert_eq!(state(&mut mapper, "jay"), (true, false, false));
    for _ in 0..300 {
        assert!(support::post_key(code(Key::KeyJ), 0, true, ""));
    }
    record_only();
    assert!(support::native_keys().overflow);
    let pumped = pump_all(&mut fixture);
    let states = only_resync(&pumped);
    assert!(states.is_held(Key::KeyJ), "still held");
    assert!(
        !states.was_pressed(Key::KeyJ),
        "a discarded repeat is no press"
    );
    feed(&mut mapper, &pumped);
    assert_eq!(
        state(&mut mapper, "jay"),
        (true, false, false),
        "held, and no new press for the mapper"
    );
    up(Key::KeyJ);
    let _ = deliver(&mut fixture);
}

/// What a pump handed over, as short words: `KeyA+` / `KeyA-` for a key down / up, `Lost`, `Gained`, `Resync`.
fn trace(pumped: &Pumped) -> Vec<String> {
    pumped
        .input
        .iter()
        .map(|event| match event {
            NativeEvent::Key { key, down, .. } => {
                format!("{key:?}{}", if *down { "+" } else { "-" })
            }
            NativeEvent::FocusLost => "Lost".to_owned(),
            NativeEvent::FocusGained => "Gained".to_owned(),
            NativeEvent::KeyResync(_) => "Resync".to_owned(),
            other => format!("{other:?}"),
        })
        .collect()
}

/// A fixture with nothing pending (a gain from opening the window, owner typing already dropped).
fn settled() -> Fixture {
    let mut fixture = Fixture::open(300, 200);
    let _ = deliver(&mut fixture);
    let _ = pump_all(&mut fixture);
    fixture
}

fn pump_cap(fixture: &mut Fixture, cap: usize) -> Vec<String> {
    trace(&fixture.pump(Wait::Poll, cap))
}

/// Input recorded by a callback while a pump dispatches belongs to the next pump: with an entry backlog (even a
/// capped one) the pump hands over only what was recorded before it, in order, and what dispatch recorded - keys, a
/// focus loss, an overflow - stays pending and follows.
pub(crate) fn input_recorded_while_a_pump_dispatches_waits_for_the_next_pump() {
    let mut fixture = settled();
    let dispatched = support::markers_dispatched();

    // Keys: A before the pump, B recorded by a timer inside it.
    assert!(support::record_keys(1, code(Key::KeyA)));
    support::post_recording(Scheduled::KeyPairs(1, code(Key::KeyB)));
    assert_eq!(pump_cap(&mut fixture, 1000), ["KeyA+", "KeyA-"]);
    assert_eq!(
        support::markers_dispatched(),
        dispatched + 1,
        "the recording event was dispatched inside the pump"
    );
    assert_eq!(support::native_keys().ring_length, 2, "B waits, recorded");
    assert!(support::native_keys().any_held() || support::native_keys().ring_length == 2);
    assert_eq!(pump_cap(&mut fixture, 1000), ["KeyB+", "KeyB-"]);
    assert!(pump_cap(&mut fixture, 1000).is_empty());

    // A capped backlog with new input arriving during the pump: order is kept across the pumps.
    assert!(support::record_keys(3, code(Key::KeyZ)));
    support::post_recording(Scheduled::KeyPairs(1, code(Key::KeyB)));
    assert_eq!(
        pump_cap(&mut fixture, 4),
        ["KeyZ+", "KeyZ-", "KeyZ+", "KeyZ-"]
    );
    assert_eq!(
        pump_cap(&mut fixture, 4),
        ["KeyZ+", "KeyZ-", "KeyB+", "KeyB-"]
    );
    assert!(pump_cap(&mut fixture, 4).is_empty());

    // A focus loss recorded during the pump does not replace the detail handed over by it, and follows it.
    assert!(support::record_keys(1, code(Key::KeyA)));
    support::post_recording(Scheduled::FocusLost);
    assert_eq!(pump_cap(&mut fixture, 1000), ["KeyA+", "KeyA-"]);
    assert!(support::native_keys().focus_lost_pending);
    assert_eq!(pump_cap(&mut fixture, 1000), ["Lost"]);

    // An overflow caused during the pump is not folded into the pump's own hand-over.
    assert!(support::record_keys(1, code(Key::KeyA)));
    support::post_recording(Scheduled::KeyPairs(200, code(Key::KeyZ)));
    assert_eq!(pump_cap(&mut fixture, 1000), ["KeyA+", "KeyA-"]);
    assert!(support::native_keys().overflow);
    assert_eq!(pump_cap(&mut fixture, 1000), ["Resync"]);
    assert!(pump_cap(&mut fixture, 1000).is_empty());
}

/// A focus gain keeps its place among the keys recorded around it, whole and across caps, and with a resync.
pub(crate) fn a_focus_gain_keeps_its_place_among_the_keys_recorded_around_it() {
    let mut fixture = settled();
    let record = |key: Key| assert!(support::record_keys(1, code(key)));

    // Loss, key, gain, key: the gain sits between the keys, after the loss.
    support::resign_key();
    record(Key::KeyH);
    support::become_key();
    record(Key::KeyJ);
    assert_eq!(
        pump_cap(&mut fixture, 1000),
        ["Lost", "KeyH+", "KeyH-", "Gained", "KeyJ+", "KeyJ-"]
    );

    // The same, across pumps of two entries.
    support::resign_key();
    record(Key::KeyH);
    support::become_key();
    record(Key::KeyJ);
    assert_eq!(pump_cap(&mut fixture, 2), ["Lost", "KeyH+"]);
    assert_eq!(pump_cap(&mut fixture, 2), ["KeyH-", "Gained"]);
    assert_eq!(pump_cap(&mut fixture, 2), ["KeyJ+", "KeyJ-"]);
    assert!(pump_cap(&mut fixture, 2).is_empty());

    // A gain before every key, and after every key.
    support::become_key();
    record(Key::KeyH);
    assert_eq!(pump_cap(&mut fixture, 1000), ["Gained", "KeyH+", "KeyH-"]);
    record(Key::KeyH);
    support::become_key();
    assert_eq!(pump_cap(&mut fixture, 1000), ["KeyH+", "KeyH-", "Gained"]);

    // A gain with nothing around it is delivered alone, and one cap of 1 delivers one entry per pump.
    support::become_key();
    record(Key::KeyH);
    assert_eq!(pump_cap(&mut fixture, 1), ["Gained"]);
    assert_eq!(pump_cap(&mut fixture, 1), ["KeyH+"]);
    assert_eq!(pump_cap(&mut fixture, 1), ["KeyH-"]);
    assert!(pump_cap(&mut fixture, 1).is_empty());
}

/// With an overflow the resync stands where its first lost record stood: after a gain recorded before all lost
/// detail, before a gain recorded after some of it. The gain itself is never discarded.
pub(crate) fn a_focus_gain_and_a_resync_keep_the_order_of_their_first_records() {
    let mut fixture = settled();
    let record = |pairs: u32, key: Key| assert!(support::record_keys(pairs, code(key)));

    // The gain, then enough keys to overflow: nothing lost precedes it.
    support::become_key();
    record(150, Key::KeyZ);
    assert_eq!(pump_cap(&mut fixture, 1000), ["Gained", "Resync"]);
    assert!(pump_cap(&mut fixture, 1000).is_empty());
    support::become_key();
    record(150, Key::KeyZ);
    assert_eq!(pump_cap(&mut fixture, 1), ["Gained"]);
    assert_eq!(pump_cap(&mut fixture, 1), ["Resync"]);
    assert!(pump_cap(&mut fixture, 1).is_empty());

    // Keys, an overflow, then the gain: detail was lost before it.
    record(150, Key::KeyZ);
    support::become_key();
    assert_eq!(pump_cap(&mut fixture, 1000), ["Resync", "Gained"]);
    record(150, Key::KeyZ);
    support::become_key();
    assert_eq!(pump_cap(&mut fixture, 1), ["Resync"]);
    assert_eq!(pump_cap(&mut fixture, 1), ["Gained"]);
    assert!(pump_cap(&mut fixture, 1).is_empty());

    // Keys, the gain, then the overflow that discards the keys recorded before the gain.
    record(10, Key::KeyZ);
    support::become_key();
    record(150, Key::KeyZ);
    assert_eq!(pump_cap(&mut fixture, 1000), ["Resync", "Gained"]);
    assert!(pump_cap(&mut fixture, 1000).is_empty());

    // A loss still wins over everything pending, the gain included, and is not discarded.
    support::become_key();
    record(150, Key::KeyZ);
    support::resign_key();
    assert_eq!(pump_cap(&mut fixture, 1000), ["Lost"]);
    assert!(pump_cap(&mut fixture, 1000).is_empty());
}
