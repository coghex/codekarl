use std::collections::HashMap;

use crate::frame::{InstanceRole, MetalInstance};
use crate::quad::DestinationRect;

use super::{
    Batch, Built, CompatDecision, Fixed, FrameCounters, INSTANCE_STRIDE, InstanceRecord, batch,
    bits, build_scene, handle, instance, run,
};

/// What building with a compatibility decision gave.
struct Compat {
    built: Built,
    written: Vec<(usize, InstanceRecord)>,
    batches: Vec<Batch>,
    resolutions: Vec<u32>,
    asked: Vec<Option<u32>>,
}

/// Builds `instances` with `decision` answering for the compatibility instance (keys 1 and 2 shown, as in `run`).
fn run_compat(
    instances: Vec<MetalInstance<u32>>,
    expected: bool,
    decision: fn(Option<&MetalInstance<u32>>) -> CompatDecision,
) -> Compat {
    let mut written = Vec::new();
    let mut resolutions = Vec::new();
    let mut asked = Vec::new();
    let mut batches = Vec::new();
    let mut resolved = HashMap::new();
    let built = build_scene(
        &Fixed(instances),
        (100, 100),
        16,
        &mut |index, record| written.push((index, record)),
        &mut |key| {
            resolutions.push(key);
            match key {
                1 => Some(handle(0x10)),
                2 => Some(handle(0x20)),
                _ => None,
            }
        },
        expected,
        &mut |instance| {
            asked.push(instance.map(|instance| instance.key));
            decision(instance)
        },
        &mut resolved,
        &mut batches,
    );
    Compat {
        built,
        written,
        batches,
        resolutions,
        asked,
    }
}

fn compat_instance(key: u32, left: i32) -> MetalInstance<u32> {
    MetalInstance {
        role: InstanceRole::Compat,
        ..instance(key, left)
    }
}

fn drawn_held(_: Option<&MetalInstance<u32>>) -> CompatDecision {
    // The held image is another texture, drawn at its own rectangle and source, not the instance's.
    CompatDecision::Draw {
        texture: handle(0x30),
        destination: DestinationRect {
            left: 50,
            top: 51,
            right: 60,
            bottom: 61,
        },
        source: [0.0, 0.0, 1.0, 1.0],
    }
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

#[test]
fn a_scene_of_nothing_builds_nothing() {
    let got = run(Vec::new(), 4);
    assert_eq!(got.counters, FrameCounters::default());
    assert!(got.batches.is_empty() && got.written.is_empty());
}

#[test]
fn the_record_is_the_stride_the_shader_reads() {
    assert_eq!(INSTANCE_STRIDE, 48);
    assert_eq!(align_of::<InstanceRecord>(), 4);
    assert_eq!(std::mem::offset_of!(InstanceRecord, slot), 32);
    assert_eq!(std::mem::offset_of!(InstanceRecord, tint), 36);
}
