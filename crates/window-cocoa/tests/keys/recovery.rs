use ck_input::{Key, Mapper};
use ck_window::{NativeEvent, Wait};

use crate::Fixture;
use crate::support::{self, Pumped};

use super::{
    CONTROL, L_CONTROL, bindings, deliver, down, feed, fill, modifier, only_resync, pump_all,
    record_only, state, up, watching,
};

// ---------------------------------------------------------------------------------------------
// Bounded recording and reconciliation
// ---------------------------------------------------------------------------------------------

/// 300 transitions before one pump: no ordered transition of the span is delivered, one resync, the overflow
/// reported, and the mapper's final held state equals the native one - a key still physically held stays held, a key
/// released during the overflow is released.
pub(crate) fn bounded_recording_resyncs_to_the_native_state() {
    let mut fixture = Fixture::open(300, 200);
    let mut mapper = watching();
    down(Key::KeyJ);
    down(Key::KeyH);
    let pumped = deliver(&mut fixture);
    feed(&mut mapper, &pumped);
    assert!(state(&mut mapper, "jay").0 && state(&mut mapper, "aitch").0);
    // J is released inside the overflow, H stays down; 300 marked transitions of an unrelated key.
    up(Key::KeyJ);
    for _ in 0..150 {
        down(Key::KeyZ);
        up(Key::KeyZ);
    }
    record_only();
    let native = support::native_keys();
    assert!(native.overflow && native.ring_length == 256, "{native:?}");
    assert!(
        native.pressed_latched(Key::KeyZ) && native.released_latched(Key::KeyZ),
        "the discarded transitions are in the latches: {native:?}"
    );
    assert!(
        !native.pressed_latched(Key::KeyJ) && native.released_latched(Key::KeyJ),
        "J's release was the oldest transition and was discarded: {native:?}"
    );
    let total_before = pumped.overflow_total;
    let pumped = pump_all(&mut fixture);
    let states = only_resync(&pumped);
    assert!(pumped.overflow_total >= total_before + 45, "{pumped:?}");
    assert!(states.is_held(Key::KeyH) && !states.is_held(Key::KeyJ) && !states.is_held(Key::KeyZ));
    assert!(states.was_pressed(Key::KeyZ) && states.was_released(Key::KeyZ));
    feed(&mut mapper, &pumped);
    assert!(
        state(&mut mapper, "aitch").0,
        "still physically held: stays held"
    );
    assert!(
        !state(&mut mapper, "jay").0,
        "released during the overflow: released"
    );
    assert!(mapper.snapshot().overflow);
    let native = support::native_keys();
    assert!(
        native.is_held(Key::KeyH) && !native.is_held(Key::KeyJ),
        "the native held state is what the resync reported"
    );
    assert!(
        native.latches_clear() && !native.overflow && native.ring_length == 0,
        "{native:?}"
    );
    assert!(
        deliver(&mut fixture).input.is_empty(),
        "nothing of the span comes again"
    );
    up(Key::KeyH);
    let _ = deliver(&mut fixture);
}

/// An Escape tap entirely in the discarded span, then unrelated transitions: one close press reaches the mapper and
/// the overflow is reported; a non-close tap there latches `pressed` and `released` for its action.
pub(crate) fn a_tap_in_the_discarded_span_is_latched_and_escape_still_closes() {
    let mut fixture = Fixture::open(300, 200);
    let mut mapper = watching();
    down(Key::Escape);
    up(Key::Escape);
    record_only();
    fill(&fixture);
    let pumped = pump_all(&mut fixture);
    only_resync(&pumped);
    feed(&mut mapper, &pumped);
    assert_eq!(
        mapper.take_close_presses(),
        1,
        "a complete Escape tap still requests a close"
    );
    let snapshot = mapper.snapshot();
    assert!(snapshot.overflow, "{snapshot:?}");
    // A non-close tap.
    down(Key::KeyR);
    up(Key::KeyR);
    record_only();
    fill(&fixture);
    let pumped = pump_all(&mut fixture);
    only_resync(&pumped);
    feed(&mut mapper, &pumped);
    assert_eq!(mapper.take_close_presses(), 0);
    let (held, pressed, released) = state(&mut mapper, "reload_texture");
    assert!(
        !held && pressed && released,
        "reload_texture latched: {pressed} {released}"
    );
}

/// Which schedule of the reconciliation a case runs.
#[derive(Clone, Copy)]
enum Schedule {
    /// `ControlLeft` held and delivered; its release, then enough transitions to overflow, then a `KeyR` tap that
    /// would survive in the ring.
    StaleModifier,
    /// `KeyR` down and up, then `ControlLeft` down and held, all in the discarded span.
    OrderUnknown,
}

/// Runs a schedule against `mapper` and returns what the pump handed over (one resync).
fn run_schedule(fixture: &mut Fixture, mapper: &mut Mapper, schedule: Schedule) -> Pumped {
    match schedule {
        Schedule::StaleModifier => {
            modifier(Key::ControlLeft, CONTROL | L_CONTROL);
            feed(mapper, &deliver(fixture));
            modifier(Key::ControlLeft, 0);
            record_only();
            fill(fixture);
            down(Key::KeyR);
            up(Key::KeyR);
            record_only();
        }
        Schedule::OrderUnknown => {
            down(Key::KeyR);
            up(Key::KeyR);
            modifier(Key::ControlLeft, CONTROL | L_CONTROL);
            record_only();
            fill(fixture);
        }
    }
    let pumped = pump_all(fixture);
    only_resync(&pumped);
    feed(mapper, &pumped);
    pumped
}

/// Schedule A: `ControlLeft` was delivered before the lost span, then released in it alongside a `KeyR` tap. The lost Control release
/// makes the tap's modifier state unprovable, so rule 4 drops it instead of starting either binding.
pub(crate) fn schedule_a_a_stale_modifier_is_not_replayed() {
    let mut fixture = Fixture::open(300, 200);
    let mut mapper = watching();
    let _ = run_schedule(&mut fixture, &mut mapper, Schedule::StaleModifier);
    let chord = state(&mut mapper, "chord");
    assert_eq!(chord, (false, false, false), "Control+KeyR is not pressed");
    // Control was not steady through the lost span, so CK-315 rule 4 cannot prove this was a plain KeyR tap.
    assert_eq!(
        state(&mut mapper, "reload_texture"),
        (false, false, false),
        "the KeyR tap is unproven"
    );
    assert!(!state(&mut mapper, "control").0, "ControlLeft was released");
    assert!(
        !support::native_keys().any_held(),
        "nothing is held afterwards"
    );
}

/// Schedule B: `KeyR` and `ControlLeft` both change inside the lost span. Rule 4 cannot prove the modifier state at the tap or invent a
/// chord from their final overlap; the unprefixed `ControlLeft` action can still start because its own family is excluded.
pub(crate) fn schedule_b_an_unknown_order_invents_no_chord() {
    let mut fixture = Fixture::open(300, 200);
    let mut mapper = watching();
    let _ = run_schedule(&mut fixture, &mut mapper, Schedule::OrderUnknown);
    assert_eq!(state(&mut mapper, "chord"), (false, false, false));
    // The Control family changed in the span, so the plain KeyR tap cannot be proven (CK-315 rule 4).
    assert_eq!(
        state(&mut mapper, "reload_texture"),
        (false, false, false),
        "the KeyR tap is unproven"
    );
    // ControlLeft itself is held; its own family is excluded at its press (CK-315 rules 2 and 4).
    assert!(state(&mut mapper, "control").0, "ControlLeft is held");
    assert!(support::native_keys().is_held(Key::ControlLeft));
    modifier(Key::ControlLeft, 0);
    let _ = deliver(&mut fixture);
}

/// With `close = ["Control+KeyR"]`, neither ambiguous schedule closes. A Control key delivered before the lost span and held steadily
/// while `KeyR` is pressed inside it proves one chord close under rule 4.
pub(crate) fn a_prefixed_close_binding_closes_only_through_a_chord_held_now() {
    let mut fixture = Fixture::open(300, 200);
    let chord_close = || Mapper::new(bindings(&[("close", &["Control+KeyR"])]));
    for schedule in [Schedule::StaleModifier, Schedule::OrderUnknown] {
        let mut mapper = chord_close();
        let _ = run_schedule(&mut fixture, &mut mapper, schedule);
        assert_eq!(
            mapper.take_close_presses(),
            0,
            "no close from a chord that was not proven"
        );
        modifier(Key::ControlLeft, 0);
        let _ = deliver(&mut fixture);
    }
    // Both presses in the lost span leave only final overlap; the mask at KeyR's press is unproven (CK-315 rule 4).
    let mut mapper = chord_close();
    fill(&fixture);
    modifier(Key::ControlLeft, CONTROL | L_CONTROL);
    down(Key::KeyR);
    record_only();
    let pumped = pump_all(&mut fixture);
    only_resync(&pumped);
    feed(&mut mapper, &pumped);
    assert_eq!(
        mapper.take_close_presses(),
        0,
        "final overlap does not prove the mask at KeyR's press"
    );
    modifier(Key::ControlLeft, 0);
    let _ = deliver(&mut fixture);

    // Control is already known held by the mapper and stays steady through the overflow span; only KeyR is pressed in that span.
    let mut mapper = chord_close();
    modifier(Key::ControlLeft, CONTROL | L_CONTROL);
    feed(&mut mapper, &deliver(&mut fixture));
    fill(&fixture);
    down(Key::KeyR);
    record_only();
    let pumped = pump_all(&mut fixture);
    only_resync(&pumped);
    feed(&mut mapper, &pumped);
    // A steady modifier at KeyR's press proves exactly this prefixed binding (CK-315 rule 4).
    assert_eq!(mapper.take_close_presses(), 1, "one proven close");
    up(Key::KeyR);
    modifier(Key::ControlLeft, 0);
    let _ = deliver(&mut fixture);
}

/// Exactly once: a tap delivered by an ordinary pump is one close, and an overflow span without it does not close
/// again; the latches clear at the resync; after a resync an ordinary pump delivers nothing of the span.
pub(crate) fn every_transition_is_delivered_or_latched_exactly_once() {
    let mut fixture = Fixture::open(300, 200);
    let mut mapper = watching();
    down(Key::Escape);
    up(Key::Escape);
    let ordinary = deliver(&mut fixture);
    assert_eq!(
        ordinary.keys(),
        [(Key::Escape, true, false), (Key::Escape, false, false)]
    );
    feed(&mut mapper, &ordinary);
    assert_eq!(mapper.take_close_presses(), 1);
    // An overflow span with no Escape.
    fill(&fixture);
    let pumped = pump_all(&mut fixture);
    let states = only_resync(&pumped);
    assert!(!states.was_pressed(Key::Escape) && !states.was_released(Key::Escape));
    feed(&mut mapper, &pumped);
    assert_eq!(mapper.take_close_presses(), 0, "no second close");
    assert!(
        support::native_keys().latches_clear(),
        "Escape's latches, like every other, are clear"
    );
    // An ordinary pump after the resync: only what is recorded now.
    down(Key::KeyR);
    up(Key::KeyR);
    assert_eq!(
        deliver(&mut fixture).keys(),
        [(Key::KeyR, true, false), (Key::KeyR, false, false)],
        "nothing from the span appears again"
    );
    assert!(deliver(&mut fixture).input.is_empty());
}

/// A focus loss with a pending overflow: nothing held afterwards, `FocusLost` delivered first and alone, no resync for
/// keys from before the reset, and nothing resurrected.
pub(crate) fn focus_loss_with_a_pending_overflow_delivers_no_resync() {
    let mut fixture = Fixture::open(300, 200);
    down(Key::KeyJ);
    record_only();
    fill(&fixture);
    assert!(support::native_keys().overflow);
    support::resign_key();
    let native = support::native_keys();
    assert!(
        !native.any_held() && !native.overflow && native.ring_length == 0 && native.latches_clear()
    );
    let pumped = pump_all(&mut fixture);
    assert_eq!(pumped.input, [NativeEvent::FocusLost], "{pumped:?}");
    assert!(
        deliver(&mut fixture).input.is_empty(),
        "nothing is resurrected after it"
    );
}

/// An ordinary backlog is delivered in order over capped pumps without latching; an overflow during the backlog
/// discards the undelivered remainder into one whole resync.
pub(crate) fn recovery_over_capped_pumps() {
    let mut fixture = Fixture::open(300, 200);
    // 100 down / up pairs of one key recorded (200 transitions, no overflow), then pumps of cap 64.
    for _ in 0..100 {
        down(Key::KeyZ);
        up(Key::KeyZ);
    }
    record_only();
    let native = support::native_keys();
    assert!(!native.overflow && native.ring_length == 200, "{native:?}");
    let expected = |at: usize| (Key::KeyZ, at.is_multiple_of(2), false);
    let mut seen = Vec::new();
    for want in [64, 64, 64, 8] {
        let pumped = fixture.pump(Wait::Poll, 64);
        assert_eq!(pumped.keys().len(), want, "{pumped:?}");
        seen.extend(pumped.keys());
    }
    assert_eq!(seen.len(), 200);
    for (at, key) in seen.iter().enumerate() {
        assert_eq!(*key, expected(at), "delivered in order, #{at}");
    }
    assert!(
        support::native_keys().latches_clear(),
        "an ordinary backlog is not latched"
    );
    // The same backlog, with an overflow while 136 of it are still undelivered.
    for _ in 0..100 {
        down(Key::KeyZ);
        up(Key::KeyZ);
    }
    record_only();
    let first = fixture.pump(Wait::Poll, 64);
    assert_eq!(first.keys().len(), 64);
    assert_eq!(support::native_keys().ring_length, 136);
    fill(&fixture);
    let pumped = fixture.pump(Wait::Poll, 64);
    only_resync(&pumped);
    assert!(
        pumped.keys().is_empty(),
        "the undelivered remainder is not delivered in order"
    );
    assert!(fixture.pump(Wait::Poll, 64).input.is_empty());
    assert!(support::native_keys().latches_clear());
}
