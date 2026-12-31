//! Key-name round-trips, binding grammar/limits, modifier masks, focus loss, and snapshot tests.

use super::*;

#[test]
fn all_81_key_names_round_trip_exactly_and_reject_character_aliases() {
    // Negative control: an omitted supported code or an extra character alias breaks this exact set.
    const EXPECTED: [&str; KEY_COUNT] = [
        "KeyA",
        "KeyB",
        "KeyC",
        "KeyD",
        "KeyE",
        "KeyF",
        "KeyG",
        "KeyH",
        "KeyI",
        "KeyJ",
        "KeyK",
        "KeyL",
        "KeyM",
        "KeyN",
        "KeyO",
        "KeyP",
        "KeyQ",
        "KeyR",
        "KeyS",
        "KeyT",
        "KeyU",
        "KeyV",
        "KeyW",
        "KeyX",
        "KeyY",
        "KeyZ",
        "Digit0",
        "Digit1",
        "Digit2",
        "Digit3",
        "Digit4",
        "Digit5",
        "Digit6",
        "Digit7",
        "Digit8",
        "Digit9",
        "F1",
        "F2",
        "F3",
        "F4",
        "F5",
        "F6",
        "F7",
        "F8",
        "F9",
        "F10",
        "F11",
        "F12",
        "ArrowUp",
        "ArrowDown",
        "ArrowLeft",
        "ArrowRight",
        "Escape",
        "Space",
        "Enter",
        "Tab",
        "Backspace",
        "Delete",
        "Home",
        "End",
        "PageUp",
        "PageDown",
        "Minus",
        "Equal",
        "BracketLeft",
        "BracketRight",
        "Backslash",
        "Semicolon",
        "Quote",
        "Comma",
        "Period",
        "Slash",
        "Backquote",
        "ShiftLeft",
        "ShiftRight",
        "ControlLeft",
        "ControlRight",
        "AltLeft",
        "AltRight",
        "MetaLeft",
        "MetaRight",
    ];
    assert_eq!(Key::ALL.len(), KEY_COUNT);
    for (index, key) in Key::ALL.into_iter().enumerate() {
        assert_eq!(key as usize, index);
        assert_eq!(Key::from_name(key.name()), Some(key));
        assert_eq!(key.name(), EXPECTED[index]);
    }
    let names: std::collections::HashSet<_> = Key::ALL.into_iter().map(Key::name).collect();
    assert_eq!(names.len(), 81);
    for unsupported in ["keya", "Key A", "A", "Escape ", "KeyAA", "Numpad1"] {
        assert_eq!(Key::from_name(unsupported), None, "{unsupported:?}");
    }
}

#[test]
fn defaults_fill_missing_actions_while_empty_entries_unbind_and_custom_names_sort() {
    // Negative control: treating an explicit empty vector as a missing action reinstates move_left.
    let configured = bindings(&[("move_left", &[]), ("z_custom", &["Alt+Shift+KeyQ"])]);
    assert!(
        configured
            .action("move_left")
            .is_some_and(|item| item.bindings().is_empty())
    );
    assert_eq!(
        configured
            .action("move_right")
            .map(|item| item.bindings().len()),
        Some(2)
    );
    assert_eq!(
        configured.action("close").map(|item| item.bindings().len()),
        Some(1)
    );
    assert!(configured.action("z_custom").is_some());
    let names: Vec<_> = configured
        .actions()
        .iter()
        .map(ActionBindings::name)
        .collect();
    assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(configured.action("move_left").is_some());
}

#[test]
fn binding_grammar_reports_action_and_entry_for_each_rejected_form() {
    // Negative control: accepting any malformed prefix/key/whitespace/length case loses the named reason.
    let too_long = "x".repeat(65);
    for (entry, reason) in [
        ("KeyUnknown", "unknown physical key"),
        ("Command+KeyA", "unknown modifier prefix"),
        ("Control+Control+KeyA", "repeated"),
        ("Shift+Control+KeyA", "out of order"),
        ("Shift+ShiftLeft", "modifier as its main key"),
        ("", "empty"),
        ("Key A", "whitespace"),
        (too_long.as_str(), "64 bytes"),
    ] {
        let error = make_bindings(&[("run", &[entry])])
            .err()
            .unwrap_or_else(|| panic!("invalid entry {entry:?} was accepted"));
        let message = error.to_string();
        assert!(message.contains("action \"run\""), "{message}");
        assert!(message.contains(entry), "{message}");
        assert!(message.contains(reason), "{message}");
    }
    assert!(make_bindings(&[("Run", &[])]).is_err());
    assert!(make_bindings(&[("_run", &[])]).is_err());
    assert!(make_bindings(&[("a".repeat(33).as_str(), &[])]).is_err());
}

#[test]
fn entry_limits_duplicates_and_cross_action_sharing_are_validated() {
    // Negative control: allowing duplicate actions/bindings or an off-by-one action cap fails these boundaries.
    assert!(make_bindings(&[("run", &["KeyA", "KeyA"])]).is_err());
    assert!(make_bindings(&[("run", &[]), ("run", &[])]).is_err());
    assert!(
        make_bindings(&[(
            "run",
            &[
                "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI"
            ]
        )])
        .is_err()
    );

    let mut sixty_four_actions = (0..58)
        .map(|index| (format!("custom_{index:02}"), Vec::new()))
        .collect::<Vec<_>>();
    let exact = Bindings::from_entries(sixty_four_actions.clone());
    assert!(exact.is_ok(), "6 defaults plus 58 custom actions fit");
    sixty_four_actions.push(("custom_58".to_owned(), Vec::new()));
    let error = Bindings::from_entries(sixty_four_actions)
        .err()
        .unwrap_or_else(|| panic!("65 actions were accepted"));
    assert!(error.to_string().contains("custom_58"));
    assert!(error.to_string().contains("64 actions"));

    let shared = bindings(&[("first", &["KeyQ"]), ("second", &["KeyQ"])]);
    let mut mapper = Mapper::new(shared);
    mapper.key(Key::KeyQ, true, false);
    let snapshot = mapper.snapshot();
    assert!(action(&snapshot, "first").pressed);
    assert!(action(&snapshot, "second").pressed);
}

#[test]
fn an_action_is_held_as_the_or_of_its_bindings() {
    // Negative control: releasing one binding must not release an action whose other binding stays held.
    let mut mapper = Mapper::new(bindings(&[("move_left", &["KeyA", "ArrowLeft"])]));
    mapper.key(Key::KeyA, true, false);
    let first = mapper.snapshot();
    assert!(action(&first, "move_left").held);
    assert!(action(&first, "move_left").pressed);

    mapper.key(Key::ArrowLeft, true, false);
    mapper.key(Key::KeyA, false, false);
    let second = mapper.snapshot();
    assert!(action(&second, "move_left").held);
    assert!(!action(&second, "move_left").released);

    mapper.key(Key::ArrowLeft, false, false);
    let third = mapper.snapshot();
    assert!(!action(&third, "move_left").held);
    assert!(action(&third, "move_left").released);
    assert_eq!(
        third
            .transitions
            .iter()
            .filter(|edge| edge.action == "move_left" && edge.edge == Edge::Release)
            .count(),
        1
    );
}

#[test]
fn a_tap_latches_both_edges_and_repeat_rules_do_not_invent_edges() {
    let mut mapper = Mapper::new(bindings(&[("jump", &["KeyQ"])]));
    // Negative control: clearing on snapshot would lose this complete press/release before admission.
    mapper.key(Key::KeyQ, true, false);
    mapper.key(Key::KeyQ, false, false);
    let tap = mapper.snapshot();
    assert!(!action(&tap, "jump").held);
    assert!(action(&tap, "jump").pressed);
    assert!(action(&tap, "jump").released);
    assert_eq!(
        tap.transitions
            .iter()
            .filter(|edge| edge.action == "jump")
            .map(|edge| edge.edge)
            .collect::<Vec<_>>(),
        [Edge::Press, Edge::Release]
    );

    mapper.acknowledge(tap.sequence);
    mapper.key(Key::KeyQ, true, true); // a repeat for an unheld key recovers the missed initial down
    let down = mapper.snapshot();
    assert!(action(&down, "jump").held);
    assert!(action(&down, "jump").pressed);
    mapper.key(Key::KeyQ, true, true); // a repeat while already held is ignored
    let repeated = mapper.snapshot();
    assert_eq!(repeated.transitions.len(), 1);
}

#[test]
fn either_modifier_side_satisfies_prefixes_but_modifier_changes_never_start_a_binding() {
    let mut mapper = Mapper::new(bindings(&[("combo", &["Control+KeyR"])]));
    mapper.key(Key::ControlLeft, true, false);
    mapper.key(Key::KeyR, true, false);
    let left = mapper.snapshot();
    assert!(action(&left, "combo").held);
    assert!(!action(&left, "reload_texture").held);

    mapper.key(Key::ControlLeft, false, false);
    let released = mapper.snapshot();
    assert!(!action(&released, "combo").held);
    assert!(action(&released, "combo").released);
    assert!(!action(&released, "reload_texture").held);
    mapper.acknowledge(released.sequence);

    mapper.key(Key::ControlRight, true, false);
    let right_without_repress = mapper.snapshot();
    assert!(!action(&right_without_repress, "combo").held);
    assert!(!action(&right_without_repress, "combo").pressed);
    assert!(!action(&right_without_repress, "reload_texture").held);

    mapper.key(Key::KeyR, false, false);
    mapper.key(Key::KeyR, true, false);
    let right = mapper.snapshot();
    assert!(action(&right, "combo").held);
    assert!(!action(&right, "reload_texture").held);

    mapper.key(Key::ControlRight, false, false);
    let right_released = mapper.snapshot();
    assert!(action(&right_released, "combo").released);
    assert!(!action(&right_released, "reload_texture").held);
    mapper.key(Key::KeyR, false, false);
    mapper.key(Key::KeyR, true, false);
    let plain = mapper.snapshot();
    assert!(!action(&plain, "combo").held);
    assert!(action(&plain, "reload_texture").held);
}

#[test]
fn bindings_start_only_when_the_main_key_is_pressed_with_the_exact_modifier_mask() {
    let mut mapper = Mapper::new(bindings(&[
        ("plain", &["F5"]),
        ("shifted", &["Shift+F5"]),
        ("control_shifted", &["Control+Shift+F5"]),
        ("shift_key", &["ShiftLeft"]),
    ]));

    mapper.key(Key::ShiftLeft, true, false);
    mapper.key(Key::F5, true, false);
    let shifted = mapper.snapshot();
    assert!(action(&shifted, "shifted").held);
    assert!(!action(&shifted, "plain").held);
    assert!(!action(&shifted, "control_shifted").held);

    mapper.key(Key::ControlLeft, true, false);
    let extra_family = mapper.snapshot();
    assert!(action(&extra_family, "shifted").held);
    assert!(!action(&extra_family, "control_shifted").held);

    let mut control_shift = Mapper::new(bindings(&[
        ("plain", &["F5"]),
        ("shifted", &["Shift+F5"]),
        ("control_shifted", &["Control+Shift+F5"]),
    ]));
    control_shift.key(Key::ControlRight, true, false);
    control_shift.key(Key::ShiftRight, true, false);
    control_shift.key(Key::F5, true, false);
    let exact = control_shift.snapshot();
    assert!(action(&exact, "control_shifted").held);
    assert!(!action(&exact, "plain").held);
    assert!(!action(&exact, "shifted").held);

    let mut shift_key_alone = Mapper::new(bindings(&[("shift_key", &["ShiftLeft"])]));
    shift_key_alone.key(Key::ShiftLeft, true, false);
    assert!(action(&shift_key_alone.snapshot(), "shift_key").held);
    let mut shift_key_with_control = Mapper::new(bindings(&[("shift_key", &["ShiftLeft"])]));
    shift_key_with_control.key(Key::ControlLeft, true, false);
    shift_key_with_control.key(Key::ShiftLeft, true, false);
    assert!(!action(&shift_key_with_control.snapshot(), "shift_key").held);
}

#[test]
fn held_bindings_keep_press_time_identity_across_unrelated_modifiers_and_require_a_new_press_after_release()
 {
    let mut plain = Mapper::new(bindings(&[("move", &["ArrowLeft"])]));
    plain.key(Key::ArrowLeft, true, false);
    let before = plain.snapshot();
    plain.acknowledge(before.sequence);
    plain.key(Key::ShiftLeft, true, false);
    plain.key(Key::ShiftLeft, false, false);
    let unchanged = plain.snapshot();
    assert!(action(&unchanged, "move").held);
    assert!(!action(&unchanged, "move").pressed);
    assert!(!action(&unchanged, "move").released);

    let mut no_late_start = Mapper::new(bindings(&[("move", &["ArrowLeft"])]));
    no_late_start.key(Key::ShiftLeft, true, false);
    no_late_start.key(Key::ArrowLeft, true, false);
    assert!(!action(&no_late_start.snapshot(), "move").held);

    let mut chord = Mapper::new(bindings(&[("plain", &["F5"]), ("shifted", &["Shift+F5"])]));
    chord.key(Key::ShiftLeft, true, false);
    chord.key(Key::F5, true, false);
    let active = chord.snapshot();
    assert!(action(&active, "shifted").held);
    chord.acknowledge(active.sequence);
    chord.key(Key::ShiftLeft, false, false);
    let released = chord.snapshot();
    assert!(action(&released, "shifted").released);
    assert!(!action(&released, "plain").pressed);
    chord.key(Key::F5, false, false);
    chord.key(Key::F5, true, false);
    assert!(action(&chord.snapshot(), "plain").pressed);

    let mut repressed_control = Mapper::new(bindings(&[("combo", &["Control+KeyR"])]));
    repressed_control.key(Key::ControlLeft, true, false);
    repressed_control.key(Key::KeyR, true, false);
    let active = repressed_control.snapshot();
    repressed_control.acknowledge(active.sequence);
    repressed_control.key(Key::ControlLeft, false, false);
    repressed_control.key(Key::ControlLeft, true, false);
    let no_restart = repressed_control.snapshot();
    assert!(!action(&no_restart, "combo").held);
    assert!(action(&no_restart, "combo").released);
    repressed_control.key(Key::ControlLeft, false, false);
    repressed_control.key(Key::ControlLeft, true, false);
    repressed_control.key(Key::KeyR, false, false);
    repressed_control.key(Key::KeyR, true, false);
    assert!(action(&repressed_control.snapshot(), "combo").held);

    let mut recovery = Mapper::new(bindings(&[("plain", &["F5"]), ("shifted", &["Shift+F5"])]));
    recovery.key(Key::ShiftLeft, true, false);
    recovery.key(Key::F5, true, true);
    assert!(action(&recovery.snapshot(), "shifted").held);
    let mut modifier_recovery = Mapper::new(bindings(&[("shift_key", &["ShiftLeft"])]));
    modifier_recovery.key(Key::ShiftLeft, true, true);
    assert!(action(&modifier_recovery.snapshot(), "shift_key").held);
}

#[test]
fn focus_loss_releases_every_action_once_and_latches_reset() {
    // Negative control: preserving the held-key bitset across focus loss leaves movement or a chord stuck.
    let mut mapper = Mapper::new(bindings(&[("combo", &["Control+KeyQ"])]));
    mapper.key(Key::KeyA, true, false);
    mapper.key(Key::ControlLeft, true, false);
    mapper.key(Key::KeyQ, true, false);
    mapper.focus_lost();
    let reset = mapper.snapshot();
    assert!(reset.reset);
    assert!(reset.actions.iter().all(|state| !state.held));
    assert!(action(&reset, "combo").released);
    assert!(action(&reset, "move_left").released);
    let releases = reset
        .transitions
        .iter()
        .filter(|edge| edge.edge == Edge::Release)
        .count();
    assert_eq!(releases, 2);

    mapper.key(Key::KeyA, false, false);
    let after_up = mapper.snapshot();
    assert!(after_up.reset);
    assert_eq!(after_up.transitions.len(), reset.transitions.len());
}

#[test]
fn overflow_keeps_the_newest_256_edges_exact_latches_and_no_stuck_held_action() {
    // Negative control: dropping detailed edges without independent latches loses the tap; retaining all edges exceeds capacity.
    let mut mapper = Mapper::new(bindings(&[]));
    for _ in 0..300 {
        mapper.key(Key::KeyA, true, false);
        mapper.key(Key::KeyA, false, false);
    }
    let snapshot = mapper.snapshot();
    let left = action(&snapshot, "move_left");
    assert!(!left.held);
    assert!(left.pressed && left.released);
    assert_eq!(snapshot.transitions.len(), TRANSITION_CAPACITY);
    assert!(snapshot.overflow);
    // 300 taps emit 600 action edges; 600 - 256 = 344 dropped records.
    assert_eq!(snapshot.overflow_count, 344);
    assert_eq!(mapper.overflow_count(), 344);
    assert_eq!(
        snapshot.transitions.first().map(|edge| edge.edge),
        Some(Edge::Press)
    );
    assert_eq!(
        snapshot.transitions.last().map(|edge| edge.edge),
        Some(Edge::Release)
    );

    mapper.acknowledge(snapshot.sequence);
    let cleared = mapper.snapshot();
    assert!(!cleared.overflow);
    assert!(cleared.transitions.is_empty());
    assert_eq!(
        cleared.overflow_count, 344,
        "the diagnostic counter is cumulative"
    );
}

#[test]
fn close_press_counter_is_lossless_across_transition_overflow_and_snapshots() {
    // Negative control: deriving close presses from the lossy transition ring drops presses after overflow.
    let mut mapper = Mapper::new(bindings(&[]));
    for _ in 0..300 {
        mapper.key(Key::Escape, true, false);
        mapper.key(Key::Escape, false, false);
    }
    let first = mapper.snapshot();
    assert!(first.overflow);
    assert_eq!(mapper.take_close_presses(), 300);
    assert_eq!(mapper.take_close_presses(), 0);
    // Snapshot/acknowledgement state is independent of the dedicated close signal.
    mapper.acknowledge(first.sequence);
    assert_eq!(mapper.take_close_presses(), 0);
}

#[test]
fn snapshots_are_non_consuming_and_acknowledgement_preserves_newer_events() {
    // Negative control: snapshot-time clearing or an ack that clears all current edges loses later input.
    let mut mapper = Mapper::new(bindings(&[("tap", &["KeyQ"])]));
    mapper.key(Key::KeyQ, true, false);
    let first = mapper.snapshot();
    let repeated = mapper.snapshot();
    assert!(action(&repeated, "tap").pressed);
    assert_eq!(repeated.transitions.len(), 1);

    mapper.key(Key::KeyQ, false, false);
    let second = mapper.snapshot();
    assert!(action(&second, "tap").pressed);
    assert!(action(&second, "tap").released);
    assert_eq!(second.transitions.len(), 2);

    mapper.acknowledge(first.sequence);
    let after_first_ack = mapper.snapshot();
    assert!(!action(&after_first_ack, "tap").pressed);
    assert!(action(&after_first_ack, "tap").released);
    assert_eq!(after_first_ack.transitions.len(), 1);
    assert_eq!(after_first_ack.transitions[0].edge, Edge::Release);

    // A stale sequence and a future/unknown sequence cannot clear the still-pending release.
    mapper.acknowledge(first.sequence);
    mapper.acknowledge(u128::MAX);
    let unchanged = mapper.snapshot();
    assert!(action(&unchanged, "tap").released);
    assert_eq!(unchanged.transitions.len(), 1);
    mapper.acknowledge(second.sequence);
    let clear = mapper.snapshot();
    assert!(!action(&clear, "tap").released);
    assert!(clear.transitions.is_empty());
}

#[test]
fn mapper_is_send_for_single_owner_transfer() {
    // Negative control: a non-Send mapper field breaks the compile-time ownership-transfer assertion.
    fn assert_send<T: Send>() {}
    assert_send::<Mapper>();
}
