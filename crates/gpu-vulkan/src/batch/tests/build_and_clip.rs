//! Painter ordering, texture batching, clipping, tinting, and compat-gating tests.

use super::*;

#[test]
fn instances_are_written_in_painter_order_and_adjacent_equal_textures_share_a_batch() {
    // Negative control: sorting by texture, or batching any repeat rather than an adjacent one, gives
    // `[A A A, B]` for the four instances A A B A.
    let got = run(
        vec![
            instance(1, 0),
            instance(1, 4),
            instance(2, 8),
            instance(1, 12),
        ],
        16,
    );
    assert_eq!(
        got.batches,
        vec![batch(0x10, 0, 2), batch(0x20, 2, 1), batch(0x10, 3, 1)]
    );
    let lefts: Vec<f32> = got.written.iter().map(|(_, r)| r.destination[0]).collect();
    assert_eq!(lefts, [0.0, 4.0, 8.0, 12.0], "painter order");
    let slots: Vec<usize> = got.written.iter().map(|(slot, _)| *slot).collect();
    assert_eq!(slots, [0, 1, 2, 3]);
    assert_eq!(got.counters.instances, 4);
    assert_eq!(got.counters.batches, 3);
    assert_eq!((got.counters.resolved, got.counters.checker), (4, 0));
}

#[test]
fn a_thousand_instances_of_one_texture_are_one_draw_and_alternating_ones_are_one_each() {
    let same: Vec<_> = (0..1000).map(|i| instance(1, i)).collect();
    assert_eq!(run(same, 4096).batches, vec![batch(0x10, 0, 1000)]);
    let alternating: Vec<_> = (0..1000)
        .map(|i| instance(if i % 2 == 0 { 1 } else { 2 }, i))
        .collect();
    let got = run(alternating, 4096);
    assert_eq!(got.batches.len(), 1000);
    assert_eq!(got.counters.batches, 1000);
    assert!(got.batches.iter().all(|b| b.count == 1));
}

#[test]
fn a_key_is_resolved_once_per_frame_however_often_it_is_drawn() {
    let got = run(
        vec![
            instance(1, 0),
            instance(2, 4),
            instance(1, 8),
            instance(1, 12),
            instance(7, 16),
            instance(7, 20),
        ],
        16,
    );
    assert_eq!(
        got.resolutions,
        vec![1, 2, 7],
        "one resolution per distinct key, in first-use order"
    );
    assert_eq!(got.counters.pinned, 2, "the unresolved key pins nothing");
}

#[test]
fn an_unresolved_key_draws_the_checker_over_its_whole_destination() {
    let got = run(vec![instance(7, 0), instance(7, 4), instance(1, 8)], 16);
    assert_eq!(got.batches[0].binding, Binding::Checker);
    assert_eq!((got.batches[0].first, got.batches[0].count), (0, 2));
    assert_eq!(
        bits(got.written[0].1.source),
        bits(WHOLE),
        "the checker ignores the instance's source"
    );
    assert_eq!(
        bits(got.written[2].1.source),
        bits([0.25, 0.25, 0.75, 0.75])
    );
    assert_eq!((got.counters.checker, got.counters.resolved), (2, 1));
}

#[test]
fn checker_fallback_uses_identity_tint_in_both_layouts_and_resolved_images_keep_their_tint() {
    let tint = [32, 64, 128, 160];
    for slots in [0, 4] {
        let mut missing = instance(7, 0);
        missing.tint = [0; 4];
        let mut resolved = instance(1, 4);
        resolved.tint = tint;
        let got = run_with_slots(vec![missing, resolved], 2, slots);
        assert_eq!(got.written[0].1.tint, [255; 4], "slots={slots}: checker");
        assert_eq!(got.written[1].1.tint, tint, "slots={slots}: resolved image");
    }
}

#[test]
fn a_rejected_instance_takes_no_slot_and_does_not_break_adjacency() {
    let mut bad = instance(1, 4);
    bad.source = [0.0, 0.0, f32::NAN, 1.0];
    let mut empty = instance(1, 6);
    empty.destination.right = empty.destination.left;
    let got = run(vec![instance(1, 0), bad, empty, instance(1, 8)], 2);
    assert_eq!(got.counters.skipped, 2);
    assert_eq!(
        got.counters.instances, 2,
        "the two valid ones fit a capacity of two"
    );
    assert_eq!(
        got.counters.dropped, 0,
        "rejected instances consumed no capacity"
    );
    assert_eq!(got.batches, vec![batch(0x10, 0, 2)]);
    assert_eq!(got.written.len(), 2);
}

#[test]
fn instances_beyond_the_capacity_are_dropped_counted_and_never_written_or_resolved() {
    let many: Vec<_> = (0..10_u32)
        .map(|i| instance(3 + i, i32::try_from(i).expect("small")))
        .collect();
    let got = run(many, 4);
    assert_eq!(got.counters.instances, 4);
    assert_eq!(got.counters.dropped, 6);
    assert_eq!(got.written.len(), 4);
    assert!(
        got.written.iter().all(|(slot, _)| *slot < 4),
        "nothing past the buffer"
    );
    assert_eq!(
        got.resolutions,
        vec![3, 4, 5, 6],
        "a dropped instance is not resolved"
    );
}

#[test]
fn a_compat_instance_is_drawn_as_the_decision_says_and_never_resolved_or_checkered() {
    // Negative control: resolving the compat key like a scene key would call `resolve(9)` and draw the checker.
    let got = run_compat(
        vec![compat_instance(9, 0), instance(1, 4), instance(7, 8)],
        true,
        drawn_held,
    );
    assert!(!got.built.gated);
    assert_eq!(
        got.asked,
        [Some(9)],
        "asked once, for the compat instance only"
    );
    assert_eq!(
        got.resolutions,
        vec![1, 7],
        "the compat key is never resolved as a scene key"
    );
    assert_eq!(
        got.batches,
        vec![batch(0x30, 0, 1), batch(0x10, 1, 1), batch(0, 2, 1)],
        "the compat image first, below the scene quads"
    );
    assert_eq!(
        bits(got.written[0].1.destination),
        bits([50.0, 51.0, 60.0, 61.0]),
        "the decision's own rectangle"
    );
    assert_eq!(bits(got.written[0].1.source), bits([0.0, 0.0, 1.0, 1.0]));
    assert_eq!(
        (got.built.counters.resolved, got.built.counters.checker),
        (2, 1),
        "the compat draw counts as resolved; only the unresolved scene key is the checker"
    );
    assert_eq!(got.built.counters.pinned, 2, "the compat pin and key 1's");
}

#[test]
fn a_gated_compat_instance_stops_the_frame_before_anything_after_it_is_written_or_resolved() {
    // Negative control: continuing past the gate writes the scene quads of a frame that will be discarded.
    let got = run_compat(
        vec![compat_instance(9, 0), instance(1, 4), instance(2, 8)],
        true,
        |_| CompatDecision::Gate,
    );
    assert!(got.built.gated);
    assert!(got.written.is_empty() && got.batches.is_empty());
    assert!(got.resolutions.is_empty(), "no later key is resolved");
}
