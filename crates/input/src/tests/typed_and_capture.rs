//! Typed entry rings, key capture lifecycle/cancellation, and whole binding replacement tests.

use super::*;

#[test]
fn typed_entries_keep_their_order_are_reported_in_snapshots_and_acknowledged_by_watermark() {
    let mut mapper = Mapper::new(bindings(&[]));
    mapper.typed(TypedEntry::Char('a'));
    mapper.typed(TypedEntry::Backspace);
    mapper.typed(TypedEntry::Char('b'));
    let first = mapper.snapshot();
    assert_eq!(
        first.typed,
        [
            TypedEntry::Char('a'),
            TypedEntry::Backspace,
            TypedEntry::Char('b')
        ]
    );
    // An entry typed after the snapshot is not in it, and an acknowledgement takes only what the snapshot held.
    mapper.typed(TypedEntry::Enter);
    mapper.acknowledge(first.sequence);
    let second = mapper.snapshot();
    assert_eq!(second.typed, [TypedEntry::Enter]);
    mapper.acknowledge(second.sequence);
    assert!(mapper.snapshot().typed.is_empty(), "delivered once");
}

#[test]
fn the_257th_typed_entry_is_dropped_the_loss_is_latched_until_its_snapshot_is_acknowledged() {
    let mut mapper = Mapper::new(bindings(&[]));
    for index in 0..=TYPED_CAPACITY {
        mapper.typed(TypedEntry::Char(
            char::from_u32(0x100 + u32::try_from(index).unwrap()).unwrap(),
        ));
    }
    let snapshot = mapper.snapshot();
    assert_eq!(snapshot.typed.len(), TYPED_CAPACITY);
    assert!(snapshot.typed_lost);
    assert_eq!(snapshot.typed[0], TypedEntry::Char('\u{100}'));
    assert_eq!(
        snapshot.typed[TYPED_CAPACITY - 1],
        TypedEntry::Char(char::from_u32(0x100 + 255).unwrap()),
        "the earlier entries keep their order; the later one was dropped"
    );
    // A loss after a snapshot was taken is not cleared by acknowledging that snapshot.
    mapper.acknowledge(snapshot.sequence);
    assert!(!mapper.snapshot().typed_lost);
    mapper.typed_lost();
    let reported = mapper.snapshot();
    mapper.typed_lost();
    mapper.acknowledge(reported.sequence);
    assert!(
        mapper.snapshot().typed_lost,
        "the second loss is still to be reported"
    );
}

#[test]
fn resetting_typed_input_discards_entries_and_the_loss_and_sets_the_epoch() {
    let mut mapper = Mapper::new(bindings(&[]));
    mapper.typed(TypedEntry::Char('a'));
    mapper.typed_lost();
    assert_eq!(mapper.snapshot().typed_epoch, 0);
    mapper.reset_typed(7);
    let snapshot = mapper.snapshot();
    assert!(snapshot.typed.is_empty());
    assert!(!snapshot.typed_lost);
    assert_eq!(snapshot.typed_epoch, 7);
    // A focus loss leaves typed entries alone.
    mapper.typed(TypedEntry::Char('b'));
    mapper.focus_lost();
    assert_eq!(mapper.snapshot().typed, [TypedEntry::Char('b')]);
}

#[test]
fn capture_owns_the_key_through_repeats_release_and_resync_without_a_close_press() {
    let mut mapper = Mapper::new(bindings(&[("close", &["Escape"]), ("action", &["KeyQ"])]));
    mapper.arm_capture("slot-1".to_owned());
    mapper.key(Key::Escape, true, false);
    mapper.key(Key::Escape, true, true);
    let mut resync = KeyStates::new();
    resync.set_held(Key::Escape);
    resync.set_pressed(Key::Escape);
    resync.set_released(Key::Escape);
    mapper.resync(&resync);
    mapper.key(Key::Escape, true, true);
    mapper.key(Key::Escape, false, false);
    let result = mapper.snapshot();
    assert_eq!(
        result.capture,
        Some(CaptureResult {
            id: "slot-1".to_owned(),
            outcome: CaptureOutcome::Binding("Escape".to_owned()),
        })
    );
    assert!(
        !result
            .actions
            .iter()
            .find(|action| action.name == "close")
            .unwrap()
            .pressed
    );
    assert_eq!(mapper.take_close_presses(), 0);

    let up = KeyStates::new();
    mapper.resync(&up);
    mapper.key(Key::Escape, true, false);
    assert!(
        mapper
            .snapshot()
            .actions
            .iter()
            .find(|action| action.name == "close")
            .unwrap()
            .pressed
    );
}

#[test]
fn capture_includes_backspace_and_a_missed_down_repeat_but_leaves_preheld_keys_alone() {
    let mut mapper = Mapper::new(bindings(&[
        ("close", &["Escape"]),
        ("held_before_capture", &["KeyA"]),
        ("backspace_action", &["Backspace"]),
    ]));
    mapper.key(Key::KeyA, true, false);
    assert!(
        mapper
            .snapshot()
            .actions
            .iter()
            .find(|action| action.name == "held_before_capture")
            .unwrap()
            .held
    );

    mapper.arm_capture("backspace-slot".to_owned());
    mapper.key(Key::KeyA, true, true);
    mapper.key(Key::KeyA, false, false);
    mapper.key(Key::Backspace, true, true);
    mapper.key(Key::Backspace, true, true);
    mapper.key(Key::Backspace, false, false);
    let captured = mapper.snapshot();
    assert_eq!(
        captured.capture.unwrap().outcome,
        CaptureOutcome::Binding("Backspace".to_owned())
    );
    assert!(
        captured
            .actions
            .iter()
            .find(|action| action.name == "held_before_capture")
            .unwrap()
            .released
    );
    assert!(
        !captured
            .actions
            .iter()
            .find(|action| action.name == "backspace_action")
            .unwrap()
            .pressed
    );
    assert_eq!(mapper.take_close_presses(), 0);

    mapper.key(Key::Backspace, true, false);
    assert!(
        mapper
            .snapshot()
            .actions
            .iter()
            .find(|action| action.name == "backspace_action")
            .unwrap()
            .pressed
    );
}

#[test]
fn capture_keeps_modifier_state_and_reports_modifier_prefixes() {
    let mut mapper = Mapper::new(bindings(&[]));
    mapper.arm_capture("slot-2".to_owned());
    mapper.key(Key::ShiftLeft, true, false);
    assert!(
        mapper.snapshot().capture.is_none(),
        "a modifier by itself does not finish capture"
    );
    mapper.key(Key::KeyQ, true, false);
    assert_eq!(
        mapper.snapshot().capture.unwrap().outcome,
        CaptureOutcome::Binding("Shift+KeyQ".to_owned())
    );
}

#[test]
fn capture_cancellation_and_replacement_return_one_reasoned_result() {
    let mut mapper = Mapper::new(bindings(&[]));
    mapper.arm_capture("old".to_owned());
    mapper.arm_capture("new".to_owned());
    let replaced = mapper.snapshot();
    assert_eq!(
        replaced.capture.unwrap(),
        CaptureResult {
            id: "old".to_owned(),
            outcome: CaptureOutcome::Cancelled(CaptureCancelReason::Replaced),
        }
    );
    mapper.acknowledge(replaced.sequence);
    mapper.focus_lost();
    assert_eq!(
        mapper.snapshot().capture.unwrap(),
        CaptureResult {
            id: "new".to_owned(),
            outcome: CaptureOutcome::Cancelled(CaptureCancelReason::Focus),
        }
    );
}

#[test]
fn cancelling_capture_keeps_its_captured_key_owned_until_release() {
    let mut mapper = Mapper::new(bindings(&[("close", &["KeyQ"])]));
    mapper.arm_capture("slot".to_owned());
    mapper.key(Key::KeyQ, true, false);
    let result = mapper.snapshot();
    assert_eq!(
        result.capture.unwrap().outcome,
        CaptureOutcome::Binding("KeyQ".to_owned())
    );
    mapper.acknowledge(result.sequence);

    mapper.cancel_capture();
    assert!(mapper.capture_active(), "the captured key is still held");
    assert!(
        mapper.snapshot().capture.is_none(),
        "a completed request has no second result"
    );
    mapper.key(Key::KeyQ, true, true);
    let repeated = mapper.snapshot();
    assert!(repeated.transitions.is_empty());
    assert_eq!(mapper.take_close_presses(), 0);
    mapper.key(Key::KeyQ, false, false);
    assert!(!mapper.capture_active(), "release ends key ownership");
    assert!(mapper.snapshot().transitions.is_empty());
}

#[test]
fn cancelling_a_rearmed_capture_reports_cancelled_but_keeps_the_inherited_key_owned() {
    let mut mapper = Mapper::new(bindings(&[("close", &["KeyQ"])]));
    mapper.arm_capture("first".to_owned());
    mapper.key(Key::KeyQ, true, false);
    let result = mapper.snapshot();
    mapper.acknowledge(result.sequence);

    mapper.arm_capture("second".to_owned());
    mapper.cancel_capture();
    assert!(mapper.capture_active());
    let cancelled = mapper.snapshot();
    assert_eq!(
        cancelled.capture.unwrap().outcome,
        CaptureOutcome::Cancelled(CaptureCancelReason::Requested)
    );
    mapper.acknowledge(cancelled.sequence);
    mapper.key(Key::KeyQ, true, true);
    assert!(mapper.snapshot().transitions.is_empty());
    assert_eq!(mapper.take_close_presses(), 0);
    mapper.key(Key::KeyQ, false, false);
    assert!(!mapper.capture_active());
}

#[test]
fn cancelling_an_empty_capture_finishes_it_immediately() {
    let mut mapper = Mapper::new(bindings(&[]));
    mapper.arm_capture("empty".to_owned());
    mapper.cancel_capture();
    assert!(!mapper.capture_active());
    assert_eq!(
        mapper.snapshot().capture.unwrap().outcome,
        CaptureOutcome::Cancelled(CaptureCancelReason::Requested)
    );
}

#[test]
fn resync_lifting_a_cancelled_capture_key_ends_its_ownership() {
    let mut mapper = Mapper::new(bindings(&[("close", &["KeyQ"])]));
    mapper.arm_capture("slot".to_owned());
    mapper.key(Key::KeyQ, true, false);
    let captured = mapper.snapshot();
    mapper.acknowledge(captured.sequence);
    mapper.cancel_capture();
    assert!(mapper.capture_active());

    mapper.resync(&KeyStates::new());
    assert!(!mapper.capture_active(), "resync proves the key was lifted");
    mapper.key(Key::KeyQ, true, false);
    assert!(
        mapper
            .snapshot()
            .transitions
            .iter()
            .any(|edge| edge.edge == Edge::Press)
    );
}

#[test]
fn replacing_bindings_is_whole_and_does_not_make_a_new_held_key_press() {
    let mut mapper = Mapper::new(bindings(&[("first", &["KeyA"]), ("second", &["KeyB"])]));
    mapper.key(Key::KeyA, true, false);
    let before = mapper.snapshot();
    assert!(
        before
            .actions
            .iter()
            .find(|action| action.name == "first")
            .unwrap()
            .held
    );
    mapper.replace_bindings(bindings(&[("first", &["KeyB"]), ("second", &["KeyA"])]));
    let after = mapper.snapshot();
    assert!(
        !after
            .actions
            .iter()
            .find(|action| action.name == "first")
            .unwrap()
            .held
    );
    assert!(
        !after
            .actions
            .iter()
            .find(|action| action.name == "second")
            .unwrap()
            .held
    );
    assert!(
        after
            .actions
            .iter()
            .find(|action| action.name == "first")
            .unwrap()
            .released
    );
    mapper.key(Key::KeyA, false, false);
    mapper.key(Key::KeyA, true, false);
    assert!(
        mapper
            .snapshot()
            .actions
            .iter()
            .find(|action| action.name == "second")
            .unwrap()
            .held
    );
}

#[test]
fn a_focus_loss_releases_a_replacement_key_inhibited_until_its_next_press() {
    let mut mapper = Mapper::new(bindings(&[("old", &["KeyA"]), ("new", &["KeyB"])]));
    mapper.key(Key::KeyA, true, false);
    mapper.replace_bindings(bindings(&[("old", &["KeyB"]), ("new", &["KeyA"])]));

    mapper.focus_lost();
    mapper.key(Key::KeyA, true, false);

    let after = mapper.snapshot();
    assert!(
        after
            .actions
            .iter()
            .find(|action| action.name == "new")
            .unwrap()
            .pressed,
        "focus loss released the formerly held key, so its next press must start the new binding"
    );
}

#[test]
fn a_resync_key_up_releases_a_replacement_key_inhibited_until_its_next_press() {
    let mut mapper = Mapper::new(bindings(&[("old", &["KeyA"]), ("new", &["KeyB"])]));
    mapper.key(Key::KeyA, true, false);
    mapper.replace_bindings(bindings(&[("old", &["KeyB"]), ("new", &["KeyA"])]));

    mapper.resync(&KeyStates::new());
    mapper.key(Key::KeyA, true, false);

    let after = mapper.snapshot();
    assert!(
        after
            .actions
            .iter()
            .find(|action| action.name == "new")
            .unwrap()
            .pressed,
        "a resync reporting the key up released the inhibition before its next press"
    );
}
