//! Unit tests for GLFW key mapping, pending input/event queuing, and wait timeouts.

use std::time::{Duration, Instant};

use ck_input::Key;

use super::*;

#[test]
fn every_supported_input_key_has_one_glfw_token_and_unknowns_are_dropped() {
    assert_eq!(KEY_MAP.len(), Key::ALL.len());
    for (index, (token, key)) in KEY_MAP.iter().enumerate() {
        assert_eq!(key_from_glfw(*token), Some(*key));
        assert!(
            KEY_MAP[..index]
                .iter()
                .all(|(prior, prior_key)| { prior != token && prior_key != key })
        );
    }
    for token in [crate::ffi::KEY_UNKNOWN, 0, 400] {
        assert_eq!(key_from_glfw(token), None);
    }
}

#[test]
fn records_only_key_state_changes_and_repeats_while_held() {
    let pending = Pending::default();
    pending.record_key(Key::KeyA, false, false);
    pending.record_key(Key::KeyA, true, false);
    pending.record_key(Key::KeyA, true, false);
    pending.record_key(Key::KeyA, true, true);
    pending.record_key(Key::KeyA, false, true);
    pending.record_key(Key::KeyA, false, false);
    assert_eq!(
        pending.take().input,
        [
            NativeEvent::Key {
                key: Key::KeyA,
                down: true,
                repeat: false
            },
            NativeEvent::Key {
                key: Key::KeyA,
                down: true,
                repeat: true
            },
            NativeEvent::Key {
                key: Key::KeyA,
                down: false,
                repeat: false
            },
        ]
    );
}

#[test]
fn pointer_callback_records_order_fractional_lines_and_exact_overflow_state() {
    let pending = Pending::default();
    let start = PointerPosition { x: 10, y: 20 };
    let end = PointerPosition { x: 30, y: 40 };
    pending.record_pointer(PointerEvent::Down(start));
    pending.record_pointer(PointerEvent::Move(end));
    pending.record_pointer(PointerEvent::Scroll {
        position: end,
        amount: 128,
        unit: ck_input::ScrollUnit::Lines,
    });
    pending.record_pointer(PointerEvent::Up(end));
    assert_eq!(
        pending.take().input,
        [
            NativeEvent::Pointer(PointerEvent::Down(start)),
            NativeEvent::Pointer(PointerEvent::Move(end)),
            NativeEvent::Pointer(PointerEvent::Scroll {
                position: end,
                amount: 128,
                unit: ck_input::ScrollUnit::Lines,
            }),
            NativeEvent::Pointer(PointerEvent::Up(end)),
        ]
    );

    pending.record_pointer(PointerEvent::Down(start));
    for index in 0..=64 {
        let position = PointerPosition { x: index, y: 0 };
        pending.record_pointer(PointerEvent::Move(position));
    }
    assert!(matches!(
        pending.take().input.last(),
        Some(NativeEvent::PointerOverflow {
            position: PointerPosition { x: 64, y: 0 },
            held: true
        })
    ));
}

#[test]
fn overflow_hands_over_one_resync_with_final_state_and_discarded_latches() {
    let pending = Pending::default();
    for _ in 0..150 {
        pending.record_key(Key::KeyA, true, false);
        pending.record_key(Key::KeyA, false, false);
    }
    let taken = pending.take();
    assert_eq!(taken.input.len(), 1);
    let [NativeEvent::KeyResync(states)] = taken.input.as_slice() else {
        panic!("overflow is a single resync: {:?}", taken.input);
    };
    assert!(!states.is_held(Key::KeyA));
    assert!(states.was_pressed(Key::KeyA));
    assert!(states.was_released(Key::KeyA));
    assert!(!pending.is_pending());
    assert!(pending.take().input.is_empty());
}

#[test]
fn repeats_discarded_by_overflow_do_not_become_pressed_latches() {
    let pending = Pending::default();
    pending.record_key(Key::KeyA, true, false);
    assert_eq!(
        pending.take().input,
        [NativeEvent::Key {
            key: Key::KeyA,
            down: true,
            repeat: false
        }]
    );

    for _ in 0..=TRANSITION_CAPACITY {
        pending.record_key(Key::KeyA, true, true);
    }
    let taken = pending.take();
    let [NativeEvent::KeyResync(states)] = taken.input.as_slice() else {
        panic!("discarded repeats produce one resync: {:?}", taken.input);
    };
    assert!(states.is_held(Key::KeyA));
    assert!(!states.was_pressed(Key::KeyA));
    assert!(!states.was_released(Key::KeyA));
    assert!(!pending.is_pending());
    assert!(pending.take().input.is_empty());
}

#[test]
fn escape_tap_entirely_in_discarded_span_is_latched_once() {
    let pending = Pending::default();
    for _ in 0..150 {
        pending.record_key(Key::Escape, true, false);
        pending.record_key(Key::Escape, false, false);
    }
    let taken = pending.take();
    let [NativeEvent::KeyResync(states)] = taken.input.as_slice() else {
        panic!("the discarded span is one resync: {:?}", taken.input);
    };
    assert!(!states.is_held(Key::Escape));
    assert!(states.was_pressed(Key::Escape));
    assert!(states.was_released(Key::Escape));
    assert!(pending.take().input.is_empty());
}

#[test]
fn focus_loss_cancels_older_detail_and_gain_but_keeps_later_keys_after_loss() {
    let pending = Pending::default();
    pending.record_key(Key::KeyA, true, false);
    pending.record_focus_gained();
    pending.record_focus_lost();
    pending.record_key(Key::KeyB, true, false);
    assert_eq!(
        pending.take().input,
        [
            NativeEvent::FocusLost,
            NativeEvent::Key {
                key: Key::KeyB,
                down: true,
                repeat: false
            },
        ]
    );
}

fn fold_focus(initial: bool, events: &[NativeEvent]) -> bool {
    events.iter().fold(initial, |focused, event| match event {
        NativeEvent::FocusLost => false,
        NativeEvent::FocusGained => true,
        _ => focused,
    })
}

#[test]
fn focus_sequences_fold_to_the_final_window_focus_and_do_not_replay() {
    let gain_then_loss = Pending::default();
    gain_then_loss.record_focus_gained();
    gain_then_loss.record_focus_lost();
    let events = gain_then_loss.take().input;
    assert_eq!(events, [NativeEvent::FocusLost]);
    assert!(!fold_focus(true, &events));
    assert!(gain_then_loss.take().input.is_empty());

    let loss_then_gain = Pending::default();
    loss_then_gain.record_focus_lost();
    loss_then_gain.record_focus_gained();
    let events = loss_then_gain.take().input;
    assert_eq!(events, [NativeEvent::FocusLost, NativeEvent::FocusGained]);
    assert!(fold_focus(true, &events));
    assert!(loss_then_gain.take().input.is_empty());

    let loss_gain_loss = Pending::default();
    loss_gain_loss.record_focus_lost();
    loss_gain_loss.record_focus_gained();
    loss_gain_loss.record_focus_lost();
    let events = loss_gain_loss.take().input;
    assert_eq!(events, [NativeEvent::FocusLost]);
    assert!(!fold_focus(true, &events));
    assert!(loss_gain_loss.take().input.is_empty());
}

#[test]
fn focus_loss_discards_pending_overflow_and_glfw_synthetic_release() {
    let pending = Pending::default();
    for _ in 0..150 {
        pending.record_key(Key::KeyA, true, false);
        pending.record_key(Key::KeyA, false, false);
    }
    pending.record_focus_gained();
    pending.record_focus_lost();
    pending.record_key(Key::KeyA, false, false);
    let taken = pending.take();
    assert_eq!(taken.input, [NativeEvent::FocusLost]);
    let states = pending.input.borrow().states();
    assert!(!states.is_held(Key::KeyA));
    assert!(!states.was_pressed(Key::KeyA));
    assert!(!states.was_released(Key::KeyA));
    assert!(pending.take().input.is_empty());
}

#[test]
fn focus_gain_and_loss_are_ordered_around_keys_and_loss_cancels_its_gain() {
    let pending = Pending::default();
    pending.record_key(Key::KeyA, true, false);
    pending.record_focus_gained();
    pending.record_key(Key::KeyB, true, false);
    assert_eq!(
        pending.take().input,
        [
            NativeEvent::Key {
                key: Key::KeyA,
                down: true,
                repeat: false
            },
            NativeEvent::FocusGained,
            NativeEvent::Key {
                key: Key::KeyB,
                down: true,
                repeat: false
            },
        ]
    );
    assert!(pending.take().input.is_empty());
}

#[test]
fn a_delivered_tap_is_not_latched_again_by_a_later_overflow() {
    let pending = Pending::default();
    pending.record_key(Key::KeyA, true, false);
    pending.record_key(Key::KeyA, false, false);
    assert_eq!(
        pending.take().input,
        [
            NativeEvent::Key {
                key: Key::KeyA,
                down: true,
                repeat: false
            },
            NativeEvent::Key {
                key: Key::KeyA,
                down: false,
                repeat: false
            },
        ]
    );

    for _ in 0..130 {
        pending.record_key(Key::KeyB, true, false);
        pending.record_key(Key::KeyB, false, false);
    }
    let taken = pending.take();
    let [NativeEvent::KeyResync(states)] = taken.input.as_slice() else {
        panic!("the later discarded span is one resync");
    };
    assert!(!states.was_pressed(Key::KeyA));
    assert!(!states.was_released(Key::KeyA));
    assert!(pending.take().input.is_empty());
}

#[test]
fn focus_gain_keeps_its_position_and_overflow_resync_order() {
    let between = Pending::default();
    between.record_key(Key::KeyA, true, false);
    between.record_focus_gained();
    between.record_key(Key::KeyB, true, false);
    let events = between.take().input;
    assert_eq!(
        events,
        [
            NativeEvent::Key {
                key: Key::KeyA,
                down: true,
                repeat: false
            },
            NativeEvent::FocusGained,
            NativeEvent::Key {
                key: Key::KeyB,
                down: true,
                repeat: false
            },
        ]
    );
    assert!(fold_focus(true, &events));
    assert!(between.take().input.is_empty());

    let before_lost = Pending::default();
    before_lost.record_focus_gained();
    for _ in 0..150 {
        before_lost.record_key(Key::KeyA, true, false);
        before_lost.record_key(Key::KeyA, false, false);
    }
    let first = before_lost.take().input;
    assert!(matches!(
        first.as_slice(),
        [NativeEvent::FocusGained, NativeEvent::KeyResync(_)]
    ));
    assert!(fold_focus(true, &first));
    assert!(before_lost.take().input.is_empty());

    let after_lost = Pending::default();
    for _ in 0..150 {
        after_lost.record_key(Key::KeyA, true, false);
        after_lost.record_key(Key::KeyA, false, false);
    }
    after_lost.record_focus_gained();
    let second = after_lost.take().input;
    assert!(matches!(
        second.as_slice(),
        [NativeEvent::KeyResync(_), NativeEvent::FocusGained]
    ));
    assert!(fold_focus(true, &second));
    assert!(after_lost.take().input.is_empty());
}

#[test]
fn pending_window_state_coalesces_and_close_absorption_saturates() {
    let pending = Pending::default();
    pending.record_close();
    pending.record_close();
    pending.record_close();
    pending.record_size(320, 200);
    pending.record_size(800, 500);
    pending.record_scale_changed();
    pending.record_scale_changed();
    pending.record_minimized(true);
    pending.record_minimized(false);
    pending.record_display();
    let taken = pending.take();
    assert_eq!(taken.close, Some(CloseSource::Button));
    assert_eq!(taken.absorbed, 2);
    assert_eq!(taken.size, Some((800, 500)));
    assert!(taken.query_size);
    assert_eq!(taken.minimized, Some(false));
    assert!(taken.display);
    assert!(!pending.is_pending());

    let saturating = Pending::default();
    saturating.record_close();
    saturating.absorbed.set(u32::MAX - 1);
    saturating.record_close();
    saturating.record_close();
    assert_eq!(saturating.take().absorbed, u32::MAX);
}

#[test]
fn any_pending_input_or_window_state_turns_a_blocking_wait_into_a_poll() {
    let empty = Pending::default();
    assert_eq!(
        effective_wait(Wait::UntilEvent, empty.is_pending()),
        Wait::UntilEvent
    );

    let mut pending_states = Vec::new();
    let close = Pending::default();
    close.record_close();
    pending_states.push(close);
    let size = Pending::default();
    size.record_size(1, 2);
    pending_states.push(size);
    let scale = Pending::default();
    scale.record_scale_changed();
    pending_states.push(scale);
    let display = Pending::default();
    display.record_display();
    pending_states.push(display);
    let minimized = Pending::default();
    minimized.record_minimized(true);
    pending_states.push(minimized);
    let key = Pending::default();
    key.record_key(Key::KeyA, true, false);
    pending_states.push(key);
    let lost = Pending::default();
    lost.record_focus_lost();
    pending_states.push(lost);
    let gained = Pending::default();
    gained.record_focus_gained();
    pending_states.push(gained);

    for pending in pending_states {
        assert!(pending.is_pending());
        assert_eq!(
            effective_wait(Wait::UntilEvent, pending.is_pending()),
            Wait::Poll
        );
    }
}

#[test]
fn timed_wait_uses_positive_finite_remaining_time_and_clamps_to_one_day() {
    let now = Instant::now();
    assert_eq!(timeout_seconds(now, now), None);
    assert_eq!(
        timeout_seconds(now.checked_sub(Duration::from_nanos(1)).unwrap(), now),
        None
    );
    assert_eq!(
        timeout_seconds(now + Duration::from_nanos(1), now),
        Some(1e-9)
    );
    assert_eq!(
        timeout_seconds(now + Duration::from_secs(172_800), now),
        Some(86_400.0)
    );
    assert_eq!(
        timeout_seconds(now + Duration::from_secs(86_400), now),
        Some(86_400.0)
    );
}
