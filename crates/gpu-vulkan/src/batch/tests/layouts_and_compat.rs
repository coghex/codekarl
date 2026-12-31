//! Compat decisions, padded stride calculations, bindless vs revision layouts, and counters tests.

use super::*;

#[test]
fn a_frame_without_a_compat_instance_never_asks_for_a_decision() {
    let got = run_compat(vec![instance(1, 0), instance(7, 4)], false, |_| {
        CompatDecision::Gate
    });
    assert!(got.asked.is_empty() && !got.built.gated);
    assert_eq!(got.batches.len(), 2);
}

#[test]
fn a_compat_entry_that_placed_to_nothing_is_asked_once_before_the_first_scene_quad() {
    // The held image is drawn first, below the scene quads, at the rectangle the decision names. Negative control: asking
    // only for emitted compat instances draws nothing for a clipped pending replacement.
    let got = run_compat(vec![instance(1, 4), instance(7, 8)], true, drawn_held);
    assert_eq!(got.asked, [None], "asked once, without an instance");
    assert_eq!(
        got.batches,
        vec![batch(0x30, 0, 1), batch(0x10, 1, 1), batch(0, 2, 1)]
    );
    assert_eq!(
        bits(got.written[0].1.destination),
        bits([50.0, 51.0, 60.0, 61.0])
    );
    assert_eq!(
        (got.built.counters.resolved, got.built.counters.pinned),
        (2, 2)
    );
    assert!(!got.built.gated);
}

#[test]
fn a_compat_entry_with_nothing_placed_at_all_is_still_asked() {
    let got = run_compat(Vec::new(), true, drawn_held);
    assert_eq!(got.asked, [None]);
    assert_eq!(got.batches, vec![batch(0x30, 0, 1)]);
    assert_eq!(got.built.counters.instances, 1);
}

#[test]
fn a_skipped_compat_entry_draws_nothing_and_a_gated_one_gates() {
    let skipped = run_compat(vec![instance(1, 4)], true, |_| CompatDecision::Skip);
    assert_eq!(skipped.asked, [None]);
    assert_eq!(skipped.batches, vec![batch(0x10, 0, 1)]);
    assert!(!skipped.built.gated);
    let gated = run_compat(vec![instance(1, 4)], true, |_| CompatDecision::Gate);
    assert!(gated.built.gated && gated.resolutions.is_empty());
    // A frame that expects no compatibility entry never asks.
    let none = run_compat(vec![instance(1, 4)], false, |_| CompatDecision::Gate);
    assert!(none.asked.is_empty() && !none.built.gated);
}

/// The bindless table has `slots` entries: a slot beyond it (never produced by the ledger) is skipped and counted, never written
/// or batched, so an out-of-range index does not reach the GPU. Adjacent equal slots share a batch, as equal sets do.
#[test]
fn a_slot_outside_the_table_is_skipped_counted_and_never_emitted() {
    let mut written = Vec::new();
    let mut batches = Vec::new();
    let mut resolved = HashMap::new();
    let built = build_scene(
        &Fixed(vec![
            instance(1, 0),
            instance(1, 4),
            instance(2, 8),
            instance(3, 12),
            instance(1, 16),
        ]),
        (100, 100),
        16,
        8,
        &mut |index, record| written.push((index, record)),
        &mut |key| match key {
            1 => Some(Binding::Slot(7)),
            2 => Some(Binding::Slot(8)),
            _ => Some(Binding::Slot(u32::MAX)),
        },
        false,
        &mut |_| CompatDecision::Gate,
        &mut resolved,
        &mut batches,
    );
    // Slot 7 is the last entry of a table of 8; slots 8 and beyond are outside it.
    assert_eq!(built.counters.skipped, 2);
    assert_eq!(built.counters.instances, 3);
    assert_eq!(written.len(), 3, "nothing outside the table is written");
    assert_eq!(
        batches,
        vec![Batch {
            binding: Binding::Table,
            first: 0,
            count: 3
        }],
        "a skipped instance takes no slot of the instance buffer and does not break adjacency"
    );
}

/// The bindless mode draws a scene whose textures alternate in **one** batch, each instance carrying its own slot, and pins no
/// revision (the frame's table version is its pin). The per-revision mode batches by run of equal textures (the test above).
/// Negative control: splitting on slot again gives 1,000 batches.
#[test]
fn alternating_slots_are_one_batch_and_each_instance_names_its_slot() {
    let mut written = Vec::new();
    let mut batches = Vec::new();
    let mut resolved = HashMap::new();
    let instances: Vec<_> = (0..1000_u32)
        .map(|i| instance(1 + i % 3, i32::try_from(i).expect("small")))
        .collect();
    let built = build_scene(
        &Fixed(instances),
        (2000, 100),
        4096,
        64,
        &mut |index, record| written.push((index, record)),
        &mut |key| Some(Binding::Slot(10 + key)),
        false,
        &mut |_| CompatDecision::Gate,
        &mut resolved,
        &mut batches,
    );
    assert_eq!(
        batches,
        vec![Batch {
            binding: Binding::Table,
            first: 0,
            count: 1000
        }]
    );
    assert_eq!(
        (built.counters.batches, built.counters.instances),
        (1, 1000)
    );
    assert_eq!(
        built.counters.pinned, 0,
        "the epoch pin alone: no revision is pinned"
    );
    assert_eq!(built.counters.resolved, 1000);
    let slots: Vec<u32> = written.iter().map(|(_, record)| record.slot).collect();
    let expected: Vec<u32> = (0..1000_u32).map(|i| 11 + i % 3).collect();
    assert_eq!(slots, expected, "painter order, one slot per instance");
}

/// The checker is slot 0 inside the same draw, and the compatibility instance joins it.
#[test]
fn the_checker_and_the_compat_image_share_the_bindless_draw() {
    let mut written = Vec::new();
    let mut batches = Vec::new();
    let mut resolved = HashMap::new();
    let built = build_scene(
        &Fixed(vec![instance(1, 0), instance(7, 4), instance(1, 8)]),
        (100, 100),
        16,
        64,
        &mut |index, record| written.push((index, record)),
        &mut |key| (key == 1).then_some(Binding::Slot(5)),
        true,
        &mut |_| CompatDecision::Draw {
            binding: Binding::Slot(9),
            destination: DestinationRect {
                left: 50,
                top: 51,
                right: 60,
                bottom: 61,
            },
            source: [0.0, 0.0, 1.0, 1.0],
        },
        &mut resolved,
        &mut batches,
    );
    let slots: Vec<u32> = written.iter().map(|(_, record)| record.slot).collect();
    assert_eq!(
        slots,
        [9, 5, 0, 5],
        "compat first, then the scene; the checker is slot 0"
    );
    assert_eq!(batches.len(), 1, "{batches:?}");
    assert_eq!((built.counters.checker, built.counters.pinned), (1, 0));
}

#[test]
fn a_scene_of_nothing_builds_nothing() {
    let got = run(Vec::new(), 4);
    assert_eq!(got.counters, FrameCounters::default());
    assert!(got.batches.is_empty() && got.written.is_empty());
}

#[test]
fn the_records_are_the_layouts_the_shaders_read() {
    assert_eq!(InstanceLayout::PER_REVISION.stride, 36);
    assert_eq!(align_of::<InstanceRecord>(), 4);
    assert_eq!(std::mem::offset_of!(InstanceRecord, tint), 32);
    assert_eq!(std::mem::offset_of!(InstanceRecord, slot), 36);
    // 40 bytes of bindless data; the stride is padded to the queried alignment, and the padding is zero.
    for (alignment, stride) in [(0, 40), (1, 40), (4, 40), (8, 40), (16, 48), (64, 64)] {
        let layout = InstanceLayout::bindless(alignment).expect("fits");
        assert_eq!(
            (layout.data, layout.stride),
            (40, stride),
            "alignment {alignment}"
        );
        let mut bytes = vec![0xAA_u8; layout.stride];
        InstanceRecord {
            destination: [1.0, 2.0, 3.0, 4.0],
            source: [0.25, 0.5, 0.75, 1.0],
            tint: [17, 34, 51, 68],
            slot: 0xDEAD_BEEF,
        }
        .write_to(layout, &mut bytes);
        assert_eq!(bytes[32..36], [17, 34, 51, 68], "tint follows the source");
        assert_eq!(bytes[36..40], 0xDEAD_BEEF_u32.to_ne_bytes());
        assert!(
            bytes[40..].iter().all(|byte| *byte == 0),
            "padding is zero (alignment {alignment})"
        );
        assert_eq!(bytes[..4], 1.0_f32.to_ne_bytes());
        assert_eq!(bytes[28..32], 1.0_f32.to_ne_bytes());
    }
    // The per-revision record has tint but no slot.
    let mut bytes = [0xAA_u8; 36];
    InstanceRecord {
        destination: [1.0, 2.0, 3.0, 4.0],
        source: [0.25, 0.5, 0.75, 1.0],
        tint: [255; 4],
        slot: 9,
    }
    .write_to(InstanceLayout::PER_REVISION, &mut bytes);
    assert_eq!(bytes[16..20], 0.25_f32.to_ne_bytes());
    assert_eq!(bytes[32..36], [255; 4]);
    assert_eq!(padded_stride(usize::MAX, 8), None, "checked arithmetic");
}
