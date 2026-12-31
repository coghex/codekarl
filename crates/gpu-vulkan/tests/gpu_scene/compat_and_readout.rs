//! Movement/reload, checker residency, compatibility-quad hold/fallback, and date readout glyph tests.

use super::*;

/// Test 3: stable identity and no movement re-upload. Moving every quad between frames changes the pixels but not the
/// textures created or the upload batches submitted (the store's cumulative figures). A reload shows its new revision only
/// after adoption at a boundary.
///
/// Negative control: the second frame's pixels differ from the first's (the movement is real), so an unchanged count is
/// not an unchanged picture.
#[test]
fn movement_re_uploads_nothing_and_a_reload_shows_only_after_adoption() {
    for mode in MODES {
        movement_re_uploads_nothing_and_a_reload_shows_only_after_adoption_in(mode);
    }
}

fn movement_re_uploads_nothing_and_a_reload_shows_only_after_adoption_in(mode: Mode) {
    let mut rig = Rig::new(mode, 16, 4, 64);
    let red = Arc::new(Bytes([255, 0, 0, 255].repeat(16)));
    let green = Arc::new(Bytes([0, 255, 0, 255].repeat(16)));
    rig.show(1, 4, 4, Arc::clone(&red));
    rig.show(2, 4, 4, Arc::clone(&green));
    let first = vec![
        instance(1, [0, 0, 16, 16], WHOLE),
        instance(2, [16, 0, 32, 16], WHOLE),
    ];
    let (before, _) = rig.draw((64, 32), [0.0; 3], VulkanFilter::Nearest, first.clone());
    let stats = rig.ledger().upload_stats();
    let moved = vec![
        instance(1, [32, 16, 48, 32], WHOLE),
        instance(2, [48, 16, 64, 32], WHOLE),
    ];
    let (after, _) = rig.draw((64, 32), [0.0; 3], VulkanFilter::Nearest, moved);
    assert_ne!(before, after, "the movement changed the pixels");
    let later = rig.ledger().upload_stats();
    assert_eq!(
        (later.textures_created, later.batches_submitted),
        (stats.textures_created, stats.batches_submitted),
        "moving every quad created no texture and submitted no upload"
    );
    // A reload: revision 2 of key 1 is blue. Committed, it waits for the boundary.
    let blue = Arc::new(Bytes([0, 0, 255, 255].repeat(16)));
    rig.prepare(1, 2, 4, 4, &blue);
    let (still, _) = rig.draw((64, 32), [0.0; 3], VulkanFilter::Nearest, first.clone());
    assert_eq!(
        still, before,
        "a committed revision is not shown before the boundary"
    );
    rig.adopt_all();
    let (reloaded, _) = rig.draw((64, 32), [0.0; 3], VulkanFilter::Nearest, first);
    assert_ne!(
        reloaded, before,
        "after adoption the frame shows the new revision"
    );
    assert_eq!(&reloaded[..4], &[0, 0, 255, 255], "key 1 is blue now");
    assert_eq!(
        &reloaded[(16 * 4)..(16 * 4 + 4)],
        &[0, 255, 0, 255],
        "key 2 is untouched"
    );
    rig.finish();
}

/// The checker is a baseline item of the store with its own permanent descriptor set: it takes no ledger charge and no
/// prepared-window slot, is resident after a pump sees its upload complete, and starting it twice is refused. The end
/// releases it with the ledger.
///
/// Negative control: before the first pump it is pending and has no set, so a frame could not be attempted.
#[test]
fn the_checker_is_a_baseline_item_with_its_own_permanent_set() {
    let kit = Kit::new(false);
    let ledger = TextureLedger::<u32>::start_with_test_hooks(
        kit.context.clone(),
        TextureLimits::default(),
        LedgerLimits::default(),
        8,
        TextureWakes::default(),
        TextureTestHooks::default(),
    )
    .expect("the ledger starts");
    assert_eq!(ledger.checker_progress(), CheckerProgress::Pending);
    assert_eq!(
        ledger.checker_set(),
        None,
        "no set before the checker is resident"
    );
    let room = ledger.room();
    ledger
        .start_checker(64, 64, Arc::new(CheckerBytes(checker_pixels())))
        .expect("the checker is offered");
    assert!(
        ledger
            .start_checker(64, 64, Arc::new(CheckerBytes(checker_pixels())))
            .is_err(),
        "a second checker is refused"
    );
    assert_eq!(
        ledger.room(),
        room,
        "it took no slot of the prepared window"
    );
    let mut kit = kit;
    let mut events = Vec::new();
    let started = Instant::now();
    while ledger.checker_progress() == CheckerProgress::Pending {
        ledger.pump(&mut kit.queue, &mut events);
        assert!(
            started.elapsed() < PATIENCE,
            "the checker never became resident"
        );
        std::thread::sleep(PICK);
    }
    assert_eq!(ledger.checker_progress(), CheckerProgress::Resident);
    assert!(ledger.checker_set().is_some());
    assert!(
        ledger.checker_bytes() >= 64 * 64 * 4,
        "{}",
        ledger.checker_bytes()
    );
    assert!(
        events.is_empty(),
        "the checker is no key's: no event: {events:?}"
    );
    assert_eq!(ledger.room(), room);
    assert_eq!(
        ledger.extra_room(),
        LedgerLimits::default().max_extra_revisions
    );
    assert_eq!(ledger.test_live_revisions(), 0, "and no revision");
    assert_eq!(
        ledger.shutdown(Instant::now() + PATIENCE),
        LedgerCleanup::Proven
    );
    drop(ledger);
    kit.finish();
}

/// A checker whose upload fails is reported as such, once, and the ledger still ends proven.
#[test]
fn a_failing_checker_upload_is_reported_and_the_end_is_proven() {
    let mut kit = Kit::new(false);
    let ledger = TextureLedger::<u32>::start_with_test_hooks(
        kit.context.clone(),
        TextureLimits::default(),
        LedgerLimits::default(),
        8,
        TextureWakes::default(),
        TextureTestHooks {
            fail_baseline: true,
            ..TextureTestHooks::default()
        },
    )
    .expect("the ledger starts");
    ledger
        .start_checker(64, 64, Arc::new(CheckerBytes(checker_pixels())))
        .expect("the checker is offered");
    let mut events = Vec::new();
    let started = Instant::now();
    while ledger.checker_progress() == CheckerProgress::Pending {
        ledger.pump(&mut kit.queue, &mut events);
        assert!(started.elapsed() < PATIENCE, "the failure never arrived");
        std::thread::sleep(PICK);
    }
    match ledger.checker_progress() {
        CheckerProgress::Failed(reason) => assert!(reason.contains("checker"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(ledger.checker_set(), None);
    assert_eq!(
        ledger.shutdown(Instant::now() + PATIENCE),
        LedgerCleanup::Proven
    );
    drop(ledger);
    kit.finish();
}

fn pixel_at(pixels: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
    let at = (y * width + x) * 4;
    [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
}

/// Test 8 (off screen): the compatibility quad is drawn only with a resolved texture, never the checker. With nothing to
/// draw and nothing held the frame is held back by the initial gate; with its image shown it is drawn; with the image
/// gone but held (the ledger's hold and the rectangle it was drawn at) the held image is drawn in its place; once the hold
/// is released the held image is no longer used (CK-150) and the frame is gated again.
///
/// Negative control: the same frame without the held image is gated (so the held draw is the difference), and a scene key
/// with nothing shown still draws the checker where the compatibility key may not.
#[test]
fn the_compatibility_quad_is_drawn_with_its_image_or_the_held_one_and_never_the_checker() {
    for mode in MODES {
        the_compatibility_quad_is_drawn_with_its_image_or_the_held_one_and_never_the_checker_in(
            mode,
        );
    }
}

/// A fully transparent tint leaves the fallback checker visible in each binding mode. Each Vulkan rig is shut down before
/// the next mode starts, keeping one validation-enabled instance alive at a time.
#[test]
fn checker_fallback_uses_identity_tint_in_both_modes() {
    let checker = checker_pixels();
    let side = usize::try_from(CHECKER_SIDE).expect("small checker");
    let checker_pixel = |x: usize, y: usize| {
        let offset = (y * side + x) * 4;
        [
            checker[offset],
            checker[offset + 1],
            checker[offset + 2],
            checker[offset + 3],
        ]
    };
    // At 64 x 64, pixel centers map 1:1 to checker texels: (1,1) is in cell (0,0), and (9,1) in (1,0).
    let expected_magenta = checker_pixel(1, 1);
    let expected_black = checker_pixel(9, 1);
    assert_eq!(expected_magenta, [255, 0, 255, 255]);
    assert_eq!(expected_black, [0, 0, 0, 255]);
    for mode in MODES {
        let mut rig = Rig::new(mode, 1, 1, 1);
        let mut missing = instance(9, [0, 0, 64, 64], WHOLE);
        missing.tint = [0; 4];
        let (pixels, counts) = rig.draw((64, 64), [0.0; 3], VulkanFilter::Nearest, vec![missing]);
        assert_eq!(counts.checker, 1, "{mode:?}: one checker fallback");
        assert_eq!(
            pixel_at(&pixels, 64, 1, 1),
            expected_magenta,
            "{mode:?}: visible checker"
        );
        assert_eq!(
            pixel_at(&pixels, 64, 9, 1),
            expected_black,
            "{mode:?}: black checker cell"
        );
        rig.finish();
    }
}

fn the_compatibility_quad_is_drawn_with_its_image_or_the_held_one_and_never_the_checker_in(
    mode: Mode,
) {
    let mut rig = Rig::new(mode, 8, 2, 16);
    let green = Arc::new(Bytes([0, 255, 0, 255].repeat(16)));
    let red = Arc::new(Bytes([255, 0, 0, 255].repeat(16)));
    rig.show(1, 4, 4, red);
    let frame = compat_frame(
        5,
        vec![
            compat_instance(5, [0, 0, 16, 16]),
            instance(1, [16, 0, 32, 16], WHOLE),
        ],
    );
    let refused = rig
        .try_draw((32, 16), &frame, None)
        .expect_err("nothing to draw for the compatibility quad and nothing held");
    assert!(
        refused.message().contains("initial gate"),
        "{}",
        refused.message()
    );
    // The scene key with nothing shown draws the checker (the compatibility key may not).
    let scene_checker = VulkanFrame::new(
        1,
        VulkanFilter::Nearest,
        None,
        Some(Arc::new(Quads(vec![instance(9, [0, 0, 16, 16], WHOLE)]))),
    );
    let (checker_pixels_drawn, counters) =
        rig.try_draw((16, 16), &scene_checker, None).expect("drawn");
    assert_eq!(counters.checker, 1);
    assert_eq!(
        &checker_pixels_drawn[..4],
        &[255, 0, 255, 255],
        "magenta, the checker's first cell"
    );
    // The image is shown: drawn.
    rig.show(5, 4, 4, green);
    let (pixels, counters) = rig
        .try_draw((32, 16), &frame, None)
        .expect("drawn with its image");
    assert_eq!(
        pixel_at(&pixels, 32, 4, 4),
        [0, 255, 0, 255],
        "the compatibility image"
    );
    assert_eq!(
        pixel_at(&pixels, 32, 20, 4),
        [255, 0, 0, 255],
        "and the scene quad beside it"
    );
    assert_eq!((counters.resolved, counters.checker), (2, 0));
    // The presenter keeps this image: the ledger holds the revision. The key then retires, so it resolves to nothing.
    rig.ledger()
        .hold_compat(5, 1)
        .expect("the revision is held");
    assert_eq!(rig.ledger().compat_hold(), Some((5, 1)));
    rig.ledger().retire_key(5);
    let held = HeldCompat {
        key: 5,
        revision: 1,
        destination: DestinationRect {
            left: 0,
            top: 0,
            right: 16,
            bottom: 16,
        },
        source: WHOLE,
    };
    let (kept, _) = rig
        .try_draw((32, 16), &frame, Some(held))
        .expect("the held image is drawn while the current one is pending");
    assert_eq!(
        pixel_at(&kept, 32, 4, 4),
        [0, 255, 0, 255],
        "the held image, at the rectangle it was drawn at"
    );
    assert!(
        rig.try_draw((32, 16), &frame, None).is_err(),
        "negative control: without the held image the same frame is gated"
    );
    // CK-150: once the hold is released the held image is not used.
    rig.ledger().release_compat_hold();
    assert_eq!(rig.ledger().compat_hold(), None);
    assert!(
        rig.try_draw((32, 16), &frame, Some(held)).is_err(),
        "a released hold is not resolvable, so the frame is gated rather than drawn with a stale image"
    );
    rig.finish();
}

/// Test 8, the CK-150 hold rule at the ledger: a held-revision lookup on an open ticket is checked against the **current**
/// hold on every call. Releasing the hold, or holding another revision, makes the old lookup return `None`; it never
/// returns a wrong set.
#[test]
fn a_held_revision_lookup_follows_the_current_hold_and_never_returns_a_wrong_set() {
    for mode in MODES {
        a_held_revision_lookup_follows_the_current_hold_and_never_returns_a_wrong_set_in(mode);
    }
}

fn a_held_revision_lookup_follows_the_current_hold_and_never_returns_a_wrong_set_in(mode: Mode) {
    let mut rig = Rig::new(mode, 8, 4, 16);
    rig.show(5, 4, 4, Arc::new(Bytes([0, 255, 0, 255].repeat(16))));
    rig.ledger().hold_compat(5, 1).expect("held");
    // A second revision of the same key is adopted: revision 1 is retired and stays alive by the hold.
    rig.prepare(5, 2, 4, 4, &Arc::new(Bytes([0, 0, 255, 255].repeat(16))));
    rig.adopt_all();
    let ledger = rig.ledger();
    let ticket = ledger.begin_frame().expect("a ticket");
    let first = ticket
        .resolve_revision(5, 1)
        .expect("the held revision resolves although it was superseded");
    let first_binding = (first.slot(), first.descriptor_set());
    assert!(
        ticket.resolve_revision(5, 2).is_none(),
        "only the exact held revision resolves"
    );
    ledger
        .hold_compat(5, 2)
        .expect("holding another revision releases the first hold");
    assert!(
        ticket.resolve_revision(5, 1).is_none(),
        "the lookup follows the current hold: revision 1 is no longer held"
    );
    let second = ticket
        .resolve_revision(5, 2)
        .expect("the new hold resolves");
    assert_ne!(
        (second.slot(), second.descriptor_set()),
        first_binding,
        "and it is revision 2's own slot or set, not revision 1's"
    );
    ledger.release_compat_hold();
    assert!(
        ticket.resolve_revision(5, 2).is_none(),
        "released: nothing resolves"
    );
    ticket.discarded().expect("ends");
    rig.finish();
}

/// Test 8: the failure of an upload of the marked compatibility key is also the presenter's, once, before the ordinary
/// `UploadFailed` of the same failure; a failure of a key that is not marked produces only the ordinary event.
///
/// Negative control: the unmarked run.
#[test]
fn a_compatibility_upload_failure_is_reported_before_the_ordinary_one_and_only_for_the_marked_key()
{
    for marked in [true, false] {
        // The second image-memory allocation fails (the checker's block is the first): an image of 3200 x 3200 (over half a block)
        // has an allocation of its own whatever the driver prefers (`MoltenVK` stops preferring one for an image of this class once it
        // allocates from Metal heaps, so the case no longer leans on 1100 x 1100, which only the driver's hint made dedicated).
        let mut rig = Rig::with_hooks(
            Mode::PerRevision,
            8,
            16,
            TextureLimits::default(),
            LedgerLimits::default(),
            TextureTestHooks {
                fail_allocation_at: Some(2),
                ..TextureTestHooks::default()
            },
        );
        rig.ledger().set_compat_key(marked.then_some(5));
        rig.ledger()
            .offer(
                5,
                1,
                3200,
                3200,
                Arc::new(Bytes([1, 2, 3, 255].repeat(3200 * 3200))) as Arc<dyn PixelSource>,
            )
            .expect("offered");
        let events = rig.pump_until(|_, events| {
            events
                .iter()
                .any(|event| matches!(event, LedgerEvent::UploadFailed { .. }))
        });
        let kinds: Vec<&str> = events
            .iter()
            .map(|event| match event {
                LedgerEvent::CompatUploadFailed { .. } => "compat",
                LedgerEvent::UploadFailed { .. } => "upload",
                _ => "other",
            })
            .collect();
        // (An injected allocation failure also latches the store, which adds its own `GpuFailure` after them.)
        if marked {
            assert_eq!(kinds[..2], ["compat", "upload"], "{events:?}");
        } else {
            assert_eq!(kinds[..1], ["upload"], "{events:?}");
            assert!(!kinds.contains(&"compat"), "{events:?}");
        }
        rig.finish();
    }
}

/// The date readout of a fixed string, off screen: a panel one font pixel larger than the text on every side with the glyph
/// quads over it, at two points per font pixel, nearest sampled. The frame equals the CPU composite of the font's PNGs pixel for
/// pixel, the text colour is on screen exactly where a set glyph pixel lands (four target pixels each), and the pixels around the
/// panel are the clear colour. Negative control: a panel drawn after the glyphs covers them and changes the frame.
#[test]
fn the_date_readout_draws_its_panel_and_glyphs_exactly() {
    for mode in MODES {
        the_date_readout_draws_its_panel_and_glyphs_exactly_in(mode);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the images, the layout, the draw and its checks read best in one run"
)]
fn the_date_readout_draws_its_panel_and_glyphs_exactly_in(mode: Mode) {
    const SCALE: i32 = 2;
    const TEXT: [u8; 4] = [0xEC, 0xE3, 0xCB, 255];
    const PANEL: [u8; 4] = [0x2A, 0x21, 0x19, 255];
    let size = (110_u32, 30_u32);
    let (origin_x, origin_y) = (4_i32, 2_i32);
    let clear = [0.1, 0.2, 0.3];
    let mut rig = Rig::new(mode, 16, 4, 64);

    // Key 0 is the panel; the glyphs follow, one key per distinct character.
    let (w, h, bytes) = font_png("panel.png");
    assert_eq!((w, h, bytes.as_slice()), (1, 1, PANEL.as_slice()));
    rig.show(0, w, h, Arc::new(Bytes(bytes)));
    let mut keys = HashMap::new();
    let mut glyphs = Vec::new();
    for (character, x, _) in READOUT {
        let key = *keys.entry(character).or_insert_with(|| {
            let key = u32::try_from(rig.shown.len()).expect("a few keys");
            let (w, h, bytes) = font_png(&format!("glyphs/U+{:04X}.png", u32::from(character)));
            assert_eq!(h, 11, "{character}");
            rig.show(key, w, h, Arc::new(Bytes(bytes)));
            key
        });
        let shown = &rig.shown[&key];
        let left = origin_x + SCALE + x * SCALE;
        let top = origin_y + SCALE;
        // The glyph images are white; the text colour is the instance's tint.
        glyphs.push(VulkanInstance {
            tint: TEXT,
            ..instance(
                key,
                [
                    left,
                    top,
                    left + i32::try_from(shown.width).expect("small") * SCALE,
                    top + i32::try_from(shown.height).expect("small") * SCALE,
                ],
                WHOLE,
            )
        });
    }
    let panel = instance(
        0,
        [
            origin_x,
            origin_y,
            origin_x + (49 + 2) * SCALE,
            origin_y + (11 + 2) * SCALE,
        ],
        WHOLE,
    );
    let mut readout = vec![panel];
    readout.extend(glyphs.iter().copied());
    let checker = checker_image();

    let (pixels, counters) = rig.draw(size, clear, VulkanFilter::Nearest, readout.clone());
    let expected = reference(
        size,
        clear,
        VulkanFilter::Nearest,
        &rig.shown,
        &checker,
        &readout,
    );
    assert_eq!(
        differing(&pixels, &expected, 0),
        0,
        "the frame equals the composite of the font's images"
    );
    assert_eq!(counters.instances, 8, "the panel and seven glyphs");
    assert_eq!(counters.skipped, 0);
    assert_eq!(counters.checker, 0);

    let pixel = |frame: &[u8], x: u32, y: u32| -> [u8; 4] {
        let at = (y * size.0 + x) as usize * 4;
        [frame[at], frame[at + 1], frame[at + 2], frame[at + 3]]
    };
    // The text colour is where the glyphs' set pixels are, four target pixels each: nothing was dropped or covered.
    let set: usize = glyphs
        .iter()
        .map(|glyph| {
            rig.shown[&glyph.key]
                .pixels
                .0
                .chunks_exact(4)
                .filter(|texel| texel[3] != 0)
                .count()
        })
        .sum();
    let text = (0..size.1)
        .flat_map(|y| (0..size.0).map(move |x| (x, y)))
        .filter(|&(x, y)| pixel(&pixels, x, y) == TEXT)
        .count();
    assert_eq!(
        text,
        set * 4,
        "the text colour covers exactly the glyphs' set pixels"
    );
    let clear_bytes = clear.map(byte);
    assert_eq!(
        pixel(&pixels, 0, 0)[..3],
        clear_bytes,
        "outside the panel is the clear colour"
    );
    assert_eq!(pixel(&pixels, 4, 2), PANEL, "the panel's corner");

    // Negative control: the panel drawn last covers the text.
    let mut covered = glyphs.clone();
    covered.push(panel);
    let (hidden, _) = rig.draw(size, clear, VulkanFilter::Nearest, covered);
    assert_ne!(hidden, pixels);
    assert_eq!(
        pixel(&hidden, 8, 10),
        PANEL,
        "a panel drawn last hides the glyphs"
    );
    rig.finish();
}
