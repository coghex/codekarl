//! Modifier/key resync, steady-key proofs, and lost-tap latching tests.

use super::*;

#[test]
fn resync_does_not_invent_an_activation_from_ambiguous_modifier_order() {
    let ambiguous = bindings(&[("plain", &["F5"]), ("shifted", &["Shift+F5"])]);
    for ordered_history in ["F5 then Shift", "Shift then F5"] {
        // The lost latches are identical for both orders; neither press-time mask is provable.
        let mut mapper = Mapper::new(ambiguous.clone());
        mapper.resync(&states(
            &[Key::F5, Key::ShiftLeft],
            &[Key::F5, Key::ShiftLeft],
            &[],
        ));
        let snapshot = mapper.snapshot();
        assert!(
            !action(&snapshot, "plain").held && !action(&snapshot, "plain").pressed,
            "{ordered_history}: {:?}",
            action(&snapshot, "plain")
        );
        assert!(
            !action(&snapshot, "shifted").held && !action(&snapshot, "shifted").pressed,
            "{ordered_history}: {:?}",
            action(&snapshot, "shifted")
        );
    }

    // Shift was down before the span, then released while F5 was pressed. Plain F5 was never proven.
    let mut released_modifier = Mapper::new(ambiguous.clone());
    released_modifier.key(Key::ShiftLeft, true, false);
    let before = released_modifier.snapshot();
    released_modifier.acknowledge(before.sequence);
    released_modifier.resync(&states(&[Key::F5], &[Key::F5], &[Key::ShiftLeft]));
    let snapshot = released_modifier.snapshot();
    assert!(!action(&snapshot, "plain").held && !action(&snapshot, "plain").pressed);
    assert!(!action(&snapshot, "shifted").held && !action(&snapshot, "shifted").pressed);

    // When the modifier never changed, the press time is known and the matching chord may start.
    let mut stable_shift = Mapper::new(ambiguous);
    stable_shift.key(Key::ShiftRight, true, false);
    let before = stable_shift.snapshot();
    stable_shift.acknowledge(before.sequence);
    stable_shift.resync(&states(&[Key::F5, Key::ShiftRight], &[Key::F5], &[]));
    let snapshot = stable_shift.snapshot();
    assert!(action(&snapshot, "shifted").held && action(&snapshot, "shifted").pressed);
    assert!(!action(&snapshot, "plain").held && !action(&snapshot, "plain").pressed);

    let mut stable_plain = Mapper::new(bindings(&[("plain", &["F5"]), ("shifted", &["Shift+F5"])]));
    stable_plain.resync(&states(&[Key::F5], &[Key::F5], &[]));
    let snapshot = stable_plain.snapshot();
    assert!(action(&snapshot, "plain").held && action(&snapshot, "plain").pressed);
    assert!(!action(&snapshot, "shifted").held && !action(&snapshot, "shifted").pressed);
}

#[test]
fn resync_keeps_only_steady_main_keys_and_one_steady_side_of_each_required_family() {
    let mut plain = Mapper::new(bindings(&[("move", &["ArrowLeft"])]));
    plain.key(Key::ArrowLeft, true, false);
    let before = plain.snapshot();
    plain.acknowledge(before.sequence);
    plain.resync(&states(
        &[Key::ArrowLeft, Key::ShiftLeft],
        &[Key::ShiftLeft],
        &[],
    ));
    let snapshot = plain.snapshot();
    assert!(action(&snapshot, "move").held);
    assert!(!action(&snapshot, "move").pressed && !action(&snapshot, "move").released);

    let mut other_side = Mapper::new(bindings(&[("shifted", &["Shift+F5"])]));
    other_side.key(Key::ShiftRight, true, false);
    other_side.key(Key::F5, true, false);
    let before = other_side.snapshot();
    other_side.acknowledge(before.sequence);
    other_side.resync(&states(
        &[Key::F5, Key::ShiftLeft, Key::ShiftRight],
        &[Key::ShiftLeft],
        &[Key::ShiftLeft],
    ));
    let snapshot = other_side.snapshot();
    assert!(action(&snapshot, "shifted").held);
    assert!(!action(&snapshot, "shifted").pressed && !action(&snapshot, "shifted").released);

    let mut changed_only_side =
        Mapper::new(bindings(&[("plain", &["F5"]), ("shifted", &["Shift+F5"])]));
    changed_only_side.key(Key::ShiftLeft, true, false);
    changed_only_side.key(Key::F5, true, false);
    let before = changed_only_side.snapshot();
    changed_only_side.acknowledge(before.sequence);
    changed_only_side.resync(&states(
        &[Key::F5, Key::ShiftLeft],
        &[Key::ShiftLeft],
        &[Key::ShiftLeft],
    ));
    let snapshot = changed_only_side.snapshot();
    assert!(!action(&snapshot, "shifted").held);
    assert!(action(&snapshot, "shifted").released);
    assert!(!action(&snapshot, "plain").held && !action(&snapshot, "plain").pressed);
}

#[test]
fn resync_restarts_only_proven_presses_and_filters_lost_taps_by_stable_modifiers() {
    let mut plain_restart = Mapper::new(bindings(&[("plain", &["F5"])]));
    plain_restart.key(Key::F5, true, false);
    let before = plain_restart.snapshot();
    plain_restart.acknowledge(before.sequence);
    plain_restart.resync(&states(&[Key::F5], &[Key::F5], &[Key::F5]));
    let snapshot = plain_restart.snapshot();
    assert!(action(&snapshot, "plain").held && action(&snapshot, "plain").pressed);
    assert!(!action(&snapshot, "plain").released);

    let mut changed_modifier =
        Mapper::new(bindings(&[("plain", &["F5"]), ("shifted", &["Shift+F5"])]));
    changed_modifier.key(Key::F5, true, false);
    let before = changed_modifier.snapshot();
    changed_modifier.acknowledge(before.sequence);
    changed_modifier.resync(&states(
        &[Key::F5, Key::ShiftLeft],
        &[Key::F5, Key::ShiftLeft],
        &[],
    ));
    let snapshot = changed_modifier.snapshot();
    assert!(action(&snapshot, "plain").released && !action(&snapshot, "plain").held);
    assert!(!action(&snapshot, "plain").pressed && !action(&snapshot, "shifted").pressed);
    assert!(!action(&snapshot, "shifted").held);

    let mut chord_restart = Mapper::new(bindings(&[("shifted", &["Shift+F5"])]));
    chord_restart.key(Key::ShiftRight, true, false);
    chord_restart.key(Key::F5, true, false);
    let before = chord_restart.snapshot();
    chord_restart.acknowledge(before.sequence);
    chord_restart.resync(&states(&[Key::F5, Key::ShiftRight], &[Key::F5], &[Key::F5]));
    let snapshot = chord_restart.snapshot();
    assert!(action(&snapshot, "shifted").held);
    assert!(!action(&snapshot, "shifted").released);

    let mut plain_tap = Mapper::new(bindings(&[("plain", &["F5"])]));
    plain_tap.resync(&states(&[], &[Key::F5], &[Key::F5]));
    let snapshot = plain_tap.snapshot();
    let tap = action(&snapshot, "plain");
    assert!(tap.pressed && tap.released && !tap.held);

    let mut f5_modified_tap = Mapper::new(bindings(&[("plain", &["F5"])]));
    f5_modified_tap.key(Key::ShiftLeft, true, false);
    f5_modified_tap.resync(&states(&[Key::ShiftLeft], &[Key::F5], &[Key::F5]));
    let snapshot = f5_modified_tap.snapshot();
    let tap = action(&snapshot, "plain");
    assert!(!tap.pressed && !tap.released && !tap.held);

    let mut ambiguous_tap = Mapper::new(bindings(&[("plain", &["F5"])]));
    ambiguous_tap.resync(&states(
        &[Key::ShiftLeft],
        &[Key::F5, Key::ShiftLeft],
        &[Key::F5],
    ));
    let snapshot = ambiguous_tap.snapshot();
    let tap = action(&snapshot, "plain");
    assert!(!tap.pressed && !tap.released && !tap.held);

    let mut escape_after_modifier_change = defaults();
    escape_after_modifier_change.resync(&states(
        &[],
        &[Key::Escape, Key::ShiftLeft],
        &[Key::Escape],
    ));
    assert_eq!(escape_after_modifier_change.take_close_presses(), 0);

    let mut shift_tap = Mapper::new(bindings(&[("shift_tap", &["ShiftLeft"])]));
    shift_tap.resync(&states(&[], &[Key::ShiftLeft], &[Key::ShiftLeft]));
    let snapshot = shift_tap.snapshot();
    let tap = action(&snapshot, "shift_tap");
    assert!(tap.pressed && tap.released && !tap.held);
}

#[test]
fn key_states_keep_three_sets_and_ignore_bits_beyond_the_supported_keys() {
    let mut all = KeyStates::new();
    all.set_held(Key::KeyA);
    all.set_pressed(Key::MetaRight);
    all.set_released(Key::Escape);
    assert!(all.is_held(Key::KeyA) && !all.is_held(Key::KeyB));
    assert!(all.was_pressed(Key::MetaRight) && !all.was_pressed(Key::KeyA));
    assert!(all.was_released(Key::Escape) && !all.was_released(Key::KeyA));
    let words = KeyStates::from_words([u64::MAX; 2], [u64::MAX; 2], [u64::MAX; 2]);
    for key in Key::ALL {
        assert!(words.is_held(key) && words.was_pressed(key) && words.was_released(key));
    }
    // 81 keys: bits 17.. of the second word are not keys.
    assert_eq!(
        words,
        KeyStates::from_words([!0, 0x1_FFFF], [!0, 0x1_FFFF], [!0, 0x1_FFFF])
    );
}

#[test]
fn a_resync_starts_proven_plain_keys_and_releases_missing_actions() {
    // The mapper believed Escape and KeyA held; the final states say KeyD and KeyW are held and nothing else.
    let mut mapper = defaults();
    mapper.key(Key::Escape, true, false);
    mapper.key(Key::KeyA, true, false);
    let _ = mapper.take_close_presses();
    let first = mapper.snapshot();
    mapper.acknowledge(first.sequence);
    mapper.resync(&states(&[Key::KeyD, Key::KeyW], &[], &[]));
    let after = mapper.snapshot();
    assert!(!action(&after, "close").held && action(&after, "close").released);
    assert!(!action(&after, "move_left").held && action(&after, "move_left").released);
    assert!(action(&after, "move_right").held && action(&after, "move_right").pressed);
    assert!(action(&after, "move_up").held && action(&after, "move_up").pressed);
    assert!(after.overflow, "the snapshot reports the loss of detail");
    assert_eq!(after.overflow_count, 1);
    assert_eq!(
        mapper.take_close_presses(),
        0,
        "a release is not a close press"
    );
    // Later events are consistent with the recovered key set.
    mapper.key(Key::KeyD, false, false);
    assert!(!action(&mapper.snapshot(), "move_right").held);
    // A resync with the same states changes no action.
    let mut again = defaults();
    again.resync(&states(&[Key::KeyD], &[], &[]));
    let before = again.snapshot();
    again.acknowledge(before.sequence);
    again.resync(&states(&[Key::KeyD], &[], &[]));
    let same = again.snapshot();
    assert!(action(&same, "move_right").held && !action(&same, "move_right").pressed);
}

#[test]
fn a_tap_lost_on_an_unprefixed_binding_latches_pressed_and_released_and_requests_one_close() {
    // An Escape tap entirely inside the discarded span: up now, press and release latched.
    let mut mapper = defaults();
    mapper.resync(&states(&[], &[Key::Escape], &[Key::Escape]));
    let snapshot = mapper.snapshot();
    let close = action(&snapshot, "close");
    assert!(!close.held && close.pressed && close.released, "{close:?}");
    assert_eq!(
        mapper.take_close_presses(),
        1,
        "a complete Escape tap still requests a close"
    );
    // A non-close tap: only the latches for its action.
    mapper.resync(&states(&[], &[Key::KeyR], &[Key::KeyR]));
    let snapshot = mapper.snapshot();
    let reload = action(&snapshot, "reload_texture");
    assert!(!reload.held && reload.pressed && reload.released);
    assert_eq!(mapper.take_close_presses(), 0);
    // A key still held at the end: pressed, and held, but no release (on a fresh mapper, so no earlier latch is
    // mistaken for it).
    let mut held = defaults();
    held.resync(&states(&[Key::KeyR], &[Key::KeyR], &[]));
    let snapshot = held.snapshot();
    let reload = action(&snapshot, "reload_texture");
    assert!(
        reload.held && reload.pressed && !reload.released,
        "a tap whose key is still down latches no release: {reload:?}"
    );
    // Both rules on one action make one close press, not two: Escape held now and its latch set.
    let mut both = defaults();
    both.resync(&states(&[Key::Escape], &[Key::Escape], &[]));
    assert_eq!(both.take_close_presses(), 1);
}

#[test]
fn a_prefixed_binding_never_gets_a_press_or_a_tap_from_the_latches() {
    let chords = bindings(&[
        ("reload_texture", &["Control+KeyR"]),
        ("close", &["Control+KeyR"]),
    ]);
    // Schedule A (a stale modifier): Control was held and released, R tapped: nothing held, R's latches set.
    let mut mapper = Mapper::new(chords.clone());
    mapper.resync(&states(&[], &[Key::KeyR], &[Key::KeyR]));
    let snapshot = mapper.snapshot();
    for name in ["reload_texture", "close"] {
        let state = action(&snapshot, name);
        assert!(
            !state.held && !state.pressed && !state.released,
            "{name}: {state:?}"
        );
    }
    assert_eq!(
        mapper.take_close_presses(),
        0,
        "no close from a chord that was not proven"
    );
    // Schedule B (order unknown): R tapped, then Control held: Control held now, R up, latches set.
    let mut mapper = Mapper::new(chords.clone());
    mapper.resync(&states(&[Key::ControlLeft], &[Key::KeyR], &[Key::KeyR]));
    let snapshot = mapper.snapshot();
    assert!(!action(&snapshot, "reload_texture").pressed && !action(&snapshot, "close").pressed);
    assert_eq!(mapper.take_close_presses(), 0);
    // Control is steady through the discarded span, so the chord's press-time mask is proven.
    let mut mapper = Mapper::new(chords);
    mapper.key(Key::ControlLeft, true, false);
    mapper.resync(&states(&[Key::ControlLeft, Key::KeyR], &[Key::KeyR], &[]));
    let snapshot = mapper.snapshot();
    assert!(action(&snapshot, "reload_texture").held && action(&snapshot, "close").held);
    assert_eq!(mapper.take_close_presses(), 1);
}

#[test]
fn a_resync_after_the_unprefixed_binding_of_another_action_taps_does_not_touch_unrelated_actions() {
    let mut mapper = Mapper::new(bindings(&[
        ("jump", &["Space"]),
        ("fire", &["Control+Space"]),
    ]));
    mapper.resync(&states(&[], &[Key::Space], &[Key::Space]));
    let snapshot = mapper.snapshot();
    let jump = action(&snapshot, "jump");
    assert!(jump.pressed && jump.released && !jump.held);
    let fire = action(&snapshot, "fire");
    assert!(!fire.pressed && !fire.released);
    assert!(!action(&snapshot, "close").pressed);
}

#[test]
fn a_tap_lost_in_a_resync_survives_the_acknowledgement_of_an_earlier_snapshot() {
    // Ordinary tap -> snapshot -> resync tap -> old acknowledgement: the resync's tap is newer than the snapshot.
    // Negative control: a latch that keeps the older edge's stamp is cleared by that acknowledgement.
    let mut mapper = defaults();
    mapper.key(Key::KeyR, true, false);
    mapper.key(Key::KeyR, false, false);
    let first = mapper.snapshot();
    assert!(action(&first, "reload_texture").pressed && action(&first, "reload_texture").released);
    mapper.resync(&states(&[], &[Key::KeyR], &[Key::KeyR]));
    mapper.acknowledge(first.sequence);
    let after = mapper.snapshot();
    let reload = action(&after, "reload_texture");
    assert!(
        reload.pressed && reload.released,
        "the lost tap is still pending: {reload:?}"
    );
    mapper.acknowledge(after.sequence);
    let clear = mapper.snapshot();
    let reload = action(&clear, "reload_texture");
    assert!(!reload.pressed && !reload.released, "{reload:?}");
}

#[test]
fn two_lost_taps_with_a_snapshot_between_them_are_not_merged_by_the_old_acknowledgement() {
    // Resync tap -> snapshot -> resync tap -> acknowledgement of the first snapshot.
    let mut mapper = defaults();
    mapper.resync(&states(&[], &[Key::KeyR], &[Key::KeyR]));
    let first = mapper.snapshot();
    assert!(action(&first, "reload_texture").pressed && action(&first, "reload_texture").released);
    mapper.resync(&states(&[], &[Key::KeyR], &[Key::KeyR]));
    mapper.acknowledge(first.sequence);
    let after = mapper.snapshot();
    let reload = action(&after, "reload_texture");
    assert!(
        reload.pressed && reload.released,
        "the second lost tap is still pending: {reload:?}"
    );
    mapper.acknowledge(after.sequence);
    let clear = mapper.snapshot();
    let reload = action(&clear, "reload_texture");
    assert!(!reload.pressed && !reload.released, "{reload:?}");
    // A key still down at the second resync: the held tap latches a press but no release, and an old acknowledgement
    // leaves the press.
    let mut held = defaults();
    held.key(Key::KeyR, true, false);
    held.key(Key::KeyR, false, false);
    let old = held.snapshot();
    held.resync(&states(&[Key::KeyR], &[Key::KeyR], &[]));
    held.acknowledge(old.sequence);
    let after = held.snapshot();
    let reload = action(&after, "reload_texture");
    assert!(reload.held && reload.pressed, "{reload:?}");
    // The close rules are unchanged: one close per resync, however many latches.
    let mut close = defaults();
    close.resync(&states(&[Key::Escape], &[Key::Escape], &[]));
    close.resync(&states(&[], &[Key::Escape], &[Key::Escape]));
    assert_eq!(close.take_close_presses(), 2);
}
