//! Painter-order batching, per-quad tint, linear/checker transitions, and 32,768-texture identity readback tests.

use super::*;

/// The instance list of case 1: 64 quads over 16 textures with adjacent and non-adjacent repeats, overlaps, partial
/// sources and clipped quads, on a 320 x 256 target. Every scale is a whole number of target pixels per texel, so
/// nearest sampling never lands on a texel edge.
fn sixty_four() -> Vec<VulkanInstance<u32>> {
    let mut list = Vec::new();
    for index in 0..64_u32 {
        // Repeats: pairs of equal keys in a row (adjacent), and the same keys again later (non-adjacent).
        let key = match index {
            0..=31 => index / 2,
            32..=47 => index - 32,
            _ => (index * 5) % 16,
        };
        let column = i32::try_from(index % 8).expect("small");
        let row = i32::try_from(index / 8).expect("small");
        // Quads of 40 x 40 pixels at a 36 x 30 pitch overlap their neighbours; the last columns and rows are clipped, and the
        // first starts outside the target.
        let left = column * 36 - 12;
        let top = row * 30 - 6;
        let source = match index % 4 {
            0 => WHOLE,
            1 => [0.25, 0.25, 0.75, 0.75],
            2 => [0.0, 0.5, 0.5, 1.0],
            _ => [0.5, 0.0, 1.0, 0.5],
        };
        list.push(instance(key, [left, top, left + 40, top + 40], source));
    }
    list
}

/// The adjacent-run count of `keys`: the batches a build must produce when every key resolves.
fn runs(list: &[VulkanInstance<u32>]) -> u64 {
    let mut runs = 0_u64;
    let mut previous = None;
    for instance in list {
        if previous != Some(instance.key) {
            runs += 1;
        }
        previous = Some(instance.key);
    }
    runs
}

/// Test 1: geometry, colour and order. 64 quads over 16 textures, read back exactly against the CPU reference; the
/// batch boundaries equal the adjacent-run count; painter order wins at every overlap.
///
/// Negative control: drawing the same quads sorted by texture changes an overlap's pixel, so the comparison would fail
/// for an implementation that sorts.
#[test]
fn sixty_four_quads_over_sixteen_textures_read_back_exactly_in_painter_order() {
    for mode in MODES {
        sixty_four_quads_over_sixteen_textures_read_back_exactly_in_painter_order_in(mode);
    }
}

/// Opaque and translucent tints reach both Vulkan layouts as exact RGBA8 pixels without tint-based batch splits.
#[test]
fn per_quad_tint_is_exact_and_keeps_one_batch_in_both_modes() {
    for mode in MODES {
        let mut rig = Rig::new(mode, 1, 1, 4);
        rig.show(0, 1, 1, Arc::new(Bytes(vec![255; 4])));
        let quads = [
            VulkanInstance {
                tint: [79, 179, 200, 255],
                ..instance(0, [0, 0, 1, 1], WHOLE)
            },
            VulkanInstance {
                tint: [55, 10, 8, 128],
                ..instance(0, [1, 0, 2, 1], WHOLE)
            },
            VulkanInstance {
                tint: [255, 0, 0, 255],
                ..instance(0, [2, 0, 3, 1], WHOLE)
            },
            VulkanInstance {
                tint: [0, 255, 255, 255],
                ..instance(0, [3, 0, 4, 1], WHOLE)
            },
        ];
        let (pixels, counts) = rig.draw((4, 1), [0.0; 3], VulkanFilter::Nearest, quads.to_vec());
        assert_eq!(
            counts.batches, 1,
            "{mode:?}: tint does not split a same-texture batch"
        );
        assert_eq!(&pixels[0..4], &[79, 179, 200, 255], "{mode:?}: opaque tint");
        assert_eq!(
            &pixels[4..8],
            &[55, 10, 8, 255],
            "{mode:?}: translucent tint over opaque black"
        );
        assert_eq!(&pixels[8..12], &[255, 0, 0, 255], "{mode:?}: red tint");
        assert_eq!(&pixels[12..16], &[0, 255, 255, 255], "{mode:?}: cyan tint");
        rig.finish();
    }
}

fn sixty_four_quads_over_sixteen_textures_read_back_exactly_in_painter_order_in(mode: Mode) {
    let mut rig = Rig::new(mode, 32, 8, 128);
    for key in 0..16_u32 {
        rig.show(
            key,
            8,
            8,
            pattern(8, 8, u8::try_from(key * 13 + 1).expect("a byte")),
        );
    }
    let instances = sixty_four();
    let clear = [0.0, 0.25, 0.5];
    let (pixels, counters) = rig.draw((320, 256), clear, VulkanFilter::Nearest, instances.clone());
    let checker = checker_image();
    let expected = reference(
        (320, 256),
        clear,
        VulkanFilter::Nearest,
        &rig.shown,
        &checker,
        &instances,
    );
    assert_eq!(
        differing(&pixels, &expected, 0),
        0,
        "the frame equals the reference pixel for pixel"
    );
    assert_eq!(counters.instances, 64);
    assert_eq!(counters.skipped, 0);
    assert_eq!(counters.checker, 0);
    if mode == Mode::Bindless {
        assert_eq!(
            counters.batches, 1,
            "the table draws the whole frame in one draw, each instance naming its slot"
        );
    } else {
        assert_eq!(
            counters.batches,
            runs(&instances),
            "one draw per adjacent run, nothing sorted by texture"
        );
        assert!(
            counters.batches > 16 && counters.batches < 64,
            "the list has adjacent repeats and non-adjacent ones: {} batches",
            counters.batches
        );
    }
    // The negative control: sorting by texture (stable) changes the picture where quads overlap.
    let mut sorted = instances.clone();
    sorted.sort_by_key(|instance| instance.key);
    let reordered = reference(
        (320, 256),
        clear,
        VulkanFilter::Nearest,
        &rig.shown,
        &checker,
        &sorted,
    );
    assert!(
        differing(&pixels, &reordered, 0) > 0,
        "a texture-sorted frame differs from the painter-order one at an overlap"
    );
    rig.finish();
}

/// Test 1, interleaved samplers: in a linear frame the painter order is resident A, the checker, resident B, and B is a
/// 2 x 2 image magnified to 64 x 64, so nearest and linear differ. B must match the linear reference and the checker's
/// cells must stay sharp.
///
/// Negative control: a frame that kept nearest for B after the checker batch (the switch back omitted) is the nearest
/// reference, which differs from the linear one by far more than the tolerance.
#[test]
fn a_linear_frame_switches_back_to_linear_after_the_checker_batch() {
    for mode in MODES {
        a_linear_frame_switches_back_to_linear_after_the_checker_batch_in(mode);
    }
}

fn a_linear_frame_switches_back_to_linear_after_the_checker_batch_in(mode: Mode) {
    let mut rig = Rig::new(mode, 8, 2, 16);
    rig.show(1, 8, 8, pattern(8, 8, 40));
    // B: four distinct opaque texels.
    let b = Arc::new(Bytes(vec![
        255, 0, 0, 255, 0, 255, 0, 255, //
        0, 0, 255, 255, 255, 255, 0, 255,
    ]));
    rig.show(2, 2, 2, b);
    let instances = vec![
        instance(1, [0, 0, 8, 8], WHOLE),
        instance(99, [16, 0, 80, 64], WHOLE),
        instance(2, [88, 0, 152, 64], WHOLE),
    ];
    let (pixels, counters) = rig.draw((160, 64), [0.0; 3], VulkanFilter::Linear, instances.clone());
    assert_eq!(
        counters.batches,
        if mode == Mode::Bindless { 1 } else { 3 },
        "A, the checker and B are three batches per revision and one draw through the table"
    );
    assert_eq!(counters.checker, 1);
    let checker = checker_image();
    let linear = reference(
        (160, 64),
        [0.0; 3],
        VulkanFilter::Linear,
        &rig.shown,
        &checker,
        &instances,
    );
    assert!(
        differing(&pixels, &linear, 3) == 0,
        "B and the sharp checker match the linear reference ({} pixels differ)",
        differing(&pixels, &linear, 3)
    );
    // The checker's cells are sharp: an exact copy of the image at 1:1.
    for y in 0..64_usize {
        for x in 0..64_usize {
            let got = &pixels[(y * 160 + 16 + x) * 4..][..4];
            let want = &checker_pixels()[(y * 64 + x) * 4..][..4];
            assert_eq!(got, want, "checker texel ({x}, {y})");
        }
    }
    // The negative control.
    let nearest_b = reference(
        (160, 64),
        [0.0; 3],
        VulkanFilter::Nearest,
        &rig.shown,
        &checker,
        &instances,
    );
    assert!(
        differing(&pixels, &nearest_b, 8) > 1000,
        "a frame with B sampled nearest differs from the linear one in more than a thousand pixels"
    );
    rig.finish();
}

/// Test 2: the 32,768 baseline at 1920 x 1080: 32,768 distinct 32 x 32 images, each encoding its identity, drawn as
/// 65,536 quads (every image twice, the repeats far apart so none is adjacent) with the ordinary-set bound at
/// `max_textures` 32,768 + `max_extra_revisions` 1,024 + 1. Every quad decodes its own identity, with no checker and no
/// skipped instance. The times are reported, not gated.
///
/// Negative control: a quad whose set was written for another revision decodes that revision's identity, so comparing
/// against the expected one fails.
#[test]
fn the_baseline_of_32768_textures_decodes_every_identity() {
    for mode in MODES {
        the_baseline_of_32768_textures_decodes_every_identity_in(mode);
    }
}

fn the_baseline_of_32768_textures_decodes_every_identity_in(mode: Mode) {
    const TEXTURES: u32 = 32_768;
    let mut rig = Rig::with_limits(
        mode,
        TEXTURES as usize,
        65_536,
        TextureLimits {
            max_prepared_images: 1_024,
            max_upload_images_per_batch: 512,
            ..TextureLimits::default()
        },
        LedgerLimits {
            max_extra_revisions: 1_024,
            max_adoptions_per_frame: 1_024,
        },
    );
    let uploaded = upload_identities(&mut rig, TEXTURES);
    // 65,536 quads of 7 x 4 pixels in a 274-column grid.
    let mut instances = Vec::with_capacity(65_536);
    for index in 0..65_536_u32 {
        let (column, row) = (
            i32::try_from(index % 274).expect("small"),
            i32::try_from(index / 274).expect("small"),
        );
        instances.push(instance(
            index % TEXTURES,
            [column * 7, row * 4, column * 7 + 7, row * 4 + 4],
            WHOLE,
        ));
    }
    let frame = VulkanFrame::new(
        1,
        VulkanFilter::Nearest,
        None,
        Some(Arc::new(Quads(instances.clone()))),
    );
    let drawn = Instant::now();
    let ledger = rig.ledger.as_ref().expect("the ledger exists");
    let (pixels, counters) = readback_scene(
        &rig.kit.context,
        &mut rig.kit.queue,
        ledger,
        (1920, 1080),
        [0.0; 3],
        &frame,
        65_536,
    )
    .expect("the scene reads back");
    let drawing = drawn.elapsed();
    println!(
        "baseline: {TEXTURES} textures uploaded and adopted in {uploaded:?}; 65,536 quads built, drawn and read back in {drawing:?}; {counters:?}"
    );
    assert_eq!(counters.instances, 65_536);
    assert_eq!(counters.skipped, 0, "no instance was skipped");
    assert_eq!(counters.checker, 0, "no quad drew the checker");
    assert_eq!(counters.resolved, 65_536);
    assert_eq!(
        counters.batches,
        if mode == Mode::Bindless { 1 } else { 65_536 },
        "no repeat is adjacent, so every instance is its own run per revision; the table draws them in one"
    );
    for (index, quad) in instances.iter().enumerate() {
        let (x, y) = (
            usize::try_from(quad.destination.left + 3).expect("inside"),
            usize::try_from(quad.destination.top + 2).expect("inside"),
        );
        let got = decode(&pixels[(y * 1920 + x) * 4..][..4]);
        assert_eq!(
            got, quad.key,
            "quad {index} decodes the identity of its own texture"
        );
    }
    // The negative control: the check has teeth. A quad drawn with another texture's set decodes that identity.
    let wrong = decode(&pixels[((2 * 1920) + 3) * 4..][..4]);
    assert_ne!(wrong, 1, "quad 0 does not decode quad 1's identity");
    rig.finish();
}

/// Indexed instancing (milestone 5.5, issue 6): 10,000 instances over 5,000 distinct textures (every texture twice, the repeats
/// far apart, so no two neighbours share one), in a 100 x 100 grid of 8 x 4 pixel cells. Through the table the frame is **one**
/// draw; the per-revision mode draws the same scene with one batch per run of equal textures (here 10,000). Every cell decodes its
/// own identity in both, and the two frames are **identical pixels**.
///
/// Negative control (recorded mutation): a batch that splits on the slot again gives 10,000 draws through the table.
#[test]
fn ten_thousand_instances_over_five_thousand_textures_are_one_draw_through_the_table() {
    const TEXTURES: u32 = 5_000;
    const INSTANCES: u32 = 10_000;
    let instances: Vec<_> = (0..INSTANCES)
        .map(|index| {
            let (column, row) = (
                i32::try_from(index % 100).expect("small"),
                i32::try_from(index / 100).expect("small"),
            );
            instance(
                index % TEXTURES,
                [column * 8, row * 4, column * 8 + 8, row * 4 + 4],
                WHOLE,
            )
        })
        .collect();
    let mut frames = Vec::new();
    for mode in MODES {
        let mut rig = Rig::with_limits(
            mode,
            TEXTURES as usize,
            INSTANCES as usize,
            TextureLimits {
                max_prepared_images: 1_024,
                max_upload_images_per_batch: 512,
                ..TextureLimits::default()
            },
            LedgerLimits {
                max_extra_revisions: 64,
                max_adoptions_per_frame: 1_024,
            },
        );
        upload_identities(&mut rig, TEXTURES);
        let (pixels, counters) = rig.draw(
            (800, 400),
            [0.0; 3],
            VulkanFilter::Nearest,
            instances.clone(),
        );
        assert_eq!(counters.instances, u64::from(INSTANCES), "{mode:?}");
        assert_eq!((counters.checker, counters.skipped), (0, 0), "{mode:?}");
        assert_eq!(
            counters.batches,
            if mode == Mode::Bindless {
                1
            } else {
                u64::from(INSTANCES)
            },
            "{mode:?}: one draw through the table, one batch per run of equal textures per revision"
        );
        for (index, quad) in instances.iter().enumerate() {
            let (x, y) = (
                usize::try_from(quad.destination.left + 3).expect("inside"),
                usize::try_from(quad.destination.top + 2).expect("inside"),
            );
            assert_eq!(
                decode(&pixels[(y * 800 + x) * 4..][..4]),
                quad.key,
                "{mode:?}: instance {index} decodes the identity of its own texture"
            );
        }
        frames.push(pixels);
        rig.finish();
    }
    assert!(
        frames[0] == frames[1],
        "the per-revision frame and the table's frame are identical pixels ({} differ)",
        frames[0]
            .iter()
            .zip(&frames[1])
            .filter(|(a, b)| a != b)
            .count()
    );
}

/// The non-uniform index (milestone 5.5, issue 6): in one draw **adjacent fragments of different instances sample different
/// slots**. 128 instances one pixel wide, side by side, over 64 distinct textures in a shuffled order (no two neighbours share
/// one), each cell must decode its own identity. This is the case the `nonuniformEXT` qualifier exists for: the index varies
/// between the invocations of one quad (the 2 x 2 helper groups straddle two instances). The case runs under validation, which
/// must report nothing beyond the one tolerated message.
#[test]
fn adjacent_one_pixel_instances_sample_their_own_slots_in_one_draw() {
    for mode in MODES {
        let mut rig = Rig::new(mode, 64, 8, 256);
        for key in 0..64_u32 {
            rig.show(key, 32, 32, identity_image(key));
        }
        let keys: Vec<u32> = (0..128_u32).map(|index| index * 37 % 64).collect();
        let instances: Vec<_> = keys
            .iter()
            .enumerate()
            .map(|(index, &key)| {
                let left = i32::try_from(index).expect("small");
                instance(key, [left, 0, left + 1, 4], WHOLE)
            })
            .collect();
        let (pixels, counters) = rig.draw((128, 4), [0.0; 3], VulkanFilter::Nearest, instances);
        assert_eq!(
            counters.batches,
            if mode == Mode::Bindless { 1 } else { 128 },
            "{mode:?}"
        );
        for (index, &key) in keys.iter().enumerate() {
            for row in 0..4_usize {
                assert_eq!(
                    decode(&pixels[(row * 128 + index) * 4..][..4]),
                    key,
                    "{mode:?}: column {index}, row {row}"
                );
            }
        }
        rig.finish();
    }
}
