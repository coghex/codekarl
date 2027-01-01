mod compat;

use std::collections::HashMap;
use std::ffi::c_void;

use crate::frame::{InstanceRole, MetalInstance, MetalSceneSource};
use crate::quad::DestinationRect;

use super::{
    Batch, Built, CompatDecision, FrameCounters, INSTANCE_STRIDE, InstanceRecord, Layout, Resolved,
    WHOLE, build_scene, build_scene_in, build_scene_layers_in,
};

struct Fixed(Vec<MetalInstance<u32>>);

impl MetalSceneSource<u32> for Fixed {
    fn place(&self, _width: u32, _height: u32, out: &mut dyn FnMut(MetalInstance<u32>)) {
        for instance in &self.0 {
            out(*instance);
        }
    }
}

fn instance(key: u32, left: i32) -> MetalInstance<u32> {
    MetalInstance {
        key,
        destination: DestinationRect {
            left,
            top: 0,
            right: left + 4,
            bottom: 4,
        },
        source: [0.25, 0.25, 0.75, 0.75],
        tint: [255; 4],
        role: InstanceRole::Scene,
    }
}

fn bits(values: [f32; 4]) -> [u32; 4] {
    values.map(f32::to_bits)
}

fn handle(texture: usize) -> *mut c_void {
    texture as *mut c_void
}

struct Run {
    counters: FrameCounters,
    written: Vec<(usize, InstanceRecord)>,
    batches: Vec<Batch>,
    resolutions: Vec<u32>,
}

/// Builds `instances` with keys 1 and 2 shown (handles 0x10 and 0x20) and every other key unresolved.
fn run(instances: Vec<MetalInstance<u32>>, capacity: usize) -> Run {
    run_in(instances, capacity, Layout::Ordinary)
}

fn run_in(instances: Vec<MetalInstance<u32>>, capacity: usize, layout: Layout) -> Run {
    let mut written = Vec::new();
    let mut resolutions = Vec::new();
    let mut batches = Vec::new();
    let mut resolved = HashMap::new();
    let counters = build_scene_in(
        layout,
        &Fixed(instances),
        (100, 100),
        capacity,
        &mut |index, record| written.push((index, record)),
        &mut |key| {
            resolutions.push(key);
            match key {
                1 => Some(Resolved {
                    handle: handle(0x10),
                    slot: match layout {
                        Layout::Ordinary => 0,
                        Layout::Bindless { .. } => 1,
                    },
                }),
                2 => Some(Resolved {
                    handle: handle(0x20),
                    slot: match layout {
                        Layout::Ordinary => 0,
                        Layout::Bindless { .. } => 2,
                    },
                }),
                _ => None,
            }
        },
        false,
        &mut |_| CompatDecision::Gate,
        &mut resolved,
        &mut batches,
    )
    .counters;
    Run {
        counters,
        written,
        batches,
        resolutions,
    }
}

fn batch(texture: usize, first: u32, count: u32) -> Batch {
    Batch {
        texture: handle(texture),
        first,
        count,
    }
}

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
    assert_eq!((got.counters.batches, got.counters.texture_binds), (3, 3));
    assert_eq!((got.counters.resolved, got.counters.checker), (4, 0));
}

#[test]
fn an_independent_top_layer_fits_after_a_full_scene_and_can_draw_without_one() {
    let scene = Fixed(vec![instance(1, 0), instance(2, 4)]);
    let top = Fixed(vec![instance(1, 8)]);
    let mut written = Vec::new();
    let mut resolved = HashMap::new();
    let mut batches = Vec::new();
    let built = build_scene_layers_in(
        Layout::Ordinary,
        Some(&scene),
        Some(&top),
        (100, 100),
        2,
        1,
        3, // two scene slots and one independently budgeted top-layer slot
        &mut |slot, record| written.push((slot, record)),
        &mut |key| {
            Some(Resolved {
                handle: handle(key as usize),
                slot: 0,
            })
        },
        false,
        &mut |_| CompatDecision::Gate,
        &mut resolved,
        &mut batches,
    );
    assert_eq!(built.counters.instances, 3);
    assert_eq!(
        written
            .iter()
            .map(|(_, record)| record.destination[0])
            .collect::<Vec<_>>(),
        [0.0, 4.0, 8.0]
    );

    written.clear();
    let top_only = Fixed(vec![instance(2, 20)]);
    let built = build_scene_layers_in(
        Layout::Ordinary,
        None,
        Some(&top_only),
        (100, 100),
        0,
        1,
        1,
        &mut |slot, record| written.push((slot, record)),
        &mut |key| {
            Some(Resolved {
                handle: handle(key as usize),
                slot: 0,
            })
        },
        false,
        &mut |_| CompatDecision::Gate,
        &mut resolved,
        &mut batches,
    );
    assert_eq!(built.counters.instances, 1);
    assert!((written[0].1.destination[0] - 20.0).abs() < f32::EPSILON);
}

/// Fails with one shared pool: the excess scene quad takes the first top slot and drops the last top quad.
#[test]
fn full_scene_and_compat_leave_every_top_slot_available() {
    let scene_capacity = 2;
    let capacity = scene_capacity
        + crate::frame::TOP_LAYER_MAX_QUADS
        + crate::frame::COMPAT_INSTANCE_ALLOWANCE;
    let mut compat = instance(9, -4);
    compat.role = InstanceRole::Compat;
    let scene = Fixed(vec![compat, instance(1, 0), instance(2, 4), instance(3, 8)]);
    let top = Fixed(
        (0..crate::frame::TOP_LAYER_MAX_QUADS)
            .map(|index| instance(4, 100 + i32::try_from(index).unwrap()))
            .collect(),
    );
    let mut written = Vec::new();
    let mut resolved = HashMap::new();
    let mut batches = Vec::new();
    let built = build_scene_layers_in(
        Layout::Ordinary,
        Some(&scene),
        Some(&top),
        (2000, 100),
        scene_capacity,
        crate::frame::TOP_LAYER_MAX_QUADS,
        capacity,
        &mut |slot, record| written.push((slot, record)),
        &mut |key| {
            Some(Resolved {
                handle: handle(key as usize),
                slot: 0,
            })
        },
        true,
        &mut |entry| match entry {
            Some(instance) => CompatDecision::Draw {
                texture: handle(9),
                destination: instance.destination,
                source: instance.source,
            },
            None => CompatDecision::Skip,
        },
        &mut resolved,
        &mut batches,
    );

    let lefts: Vec<f32> = written
        .iter()
        .map(|(_, record)| record.destination[0])
        .collect();
    assert_eq!(written.len(), capacity);
    assert_eq!(&lefts[..4], &[-4.0, 0.0, 4.0, 100.0]);
    let top_count = u16::try_from(crate::frame::TOP_LAYER_MAX_QUADS).expect("fixed limit fits");
    assert_eq!(lefts.last().copied(), Some(f32::from(100 + top_count - 1)));
    assert!(
        !lefts.contains(&8.0),
        "scene overflow is the one dropped quad"
    );
    assert_eq!(built.counters.dropped, 1);
}

#[test]
fn compatibility_decision_uses_only_the_scene_when_a_top_layer_is_present() {
    let mut entry = instance(9, -4);
    entry.role = InstanceRole::Compat;
    let scene = Fixed(vec![entry, instance(1, 0)]);
    let top = Fixed(vec![instance(2, 4)]);
    let mut decisions = Vec::new();
    let mut resolved = HashMap::new();
    let mut batches = Vec::new();
    let mut written = Vec::new();
    let _built = build_scene_layers_in(
        Layout::Ordinary,
        Some(&scene),
        Some(&top),
        (100, 100),
        1,
        1,
        4,
        &mut |slot, record| written.push((slot, record)),
        &mut |key| {
            Some(Resolved {
                handle: handle(key as usize),
                slot: 0,
            })
        },
        true,
        &mut |compat| {
            decisions.push(compat.map(|instance| instance.key));
            compat.map_or(CompatDecision::Skip, |instance| CompatDecision::Draw {
                texture: handle(instance.key as usize),
                destination: instance.destination,
                source: instance.source,
            })
        },
        &mut resolved,
        &mut batches,
    );
    assert_eq!(decisions, [Some(9)]);
    assert_eq!(written.len(), 3);

    let no_compat_scene = Fixed(Vec::new());
    decisions.clear();
    written.clear();
    let _built = build_scene_layers_in(
        Layout::Ordinary,
        Some(&no_compat_scene),
        Some(&top),
        (100, 100),
        1,
        1,
        3,
        &mut |slot, record| written.push((slot, record)),
        &mut |key| {
            Some(Resolved {
                handle: handle(key as usize),
                slot: 0,
            })
        },
        true,
        &mut |compat| {
            decisions.push(compat.map(|instance| instance.key));
            CompatDecision::Skip
        },
        &mut resolved,
        &mut batches,
    );
    assert_eq!(decisions, [None]);
    assert_eq!(written.len(), 1);
    assert!((written[0].1.destination[0] - 4.0).abs() < f32::EPSILON);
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
    assert_eq!(got.batches[0].texture, std::ptr::null_mut());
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
    for layout in [
        Layout::Ordinary,
        Layout::Bindless {
            texture_slots: 4,
            chunk: u32::MAX,
            force_out_of_range_at: None,
        },
    ] {
        let mut missing = instance(7, 0);
        missing.tint = [0; 4];
        let mut resolved = instance(1, 4);
        resolved.tint = tint;
        let got = run_in(vec![missing, resolved], 2, layout);
        assert_eq!(got.written[0].1.tint, [255; 4], "{layout:?}: checker");
        assert_eq!(got.written[1].1.tint, tint, "{layout:?}: resolved image");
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
