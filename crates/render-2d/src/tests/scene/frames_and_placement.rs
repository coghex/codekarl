//! Lock-free displacement drops, frame recycling, churn bounds, attach/detach races, and placement.

use super::*;

#[test]
fn frame_texture_drops_on_displacement_and_detach_are_outside_the_lock() {
    let bridge = SceneBridge::new(Filter::Nearest);
    let observed = Arc::new(std::sync::Mutex::new(Vec::new()));
    let observed_wake = Arc::clone(&observed);
    let bridge_weak = Arc::downgrade(&bridge);
    let wakes = ServiceWakes {
        retirements: Some(Arc::new(move || {
            let held = bridge_weak
                .upgrade()
                .is_some_and(|bridge| bridge.lock_is_held());
            observed_wake
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(held);
        })),
        ..ServiceWakes::default()
    };
    let service = ResourceService::with_wakes(ResourceLimits::DEFAULT, Mode::Headless, wakes)
        .expect("headless resources with retirement observation");
    let sink = LatestSink::new();
    let sink_trait: Arc<dyn QuadSink> = Arc::clone(&sink) as Arc<dyn QuadSink>;
    bridge
        .attach(&desc(20, 20), pixels(20, 20), sink_trait)
        .unwrap();
    let mut writer = bridge.take_writer().unwrap();

    let (key, retained) = texture(&service);
    let quad = writer.create_quad(retained, 0.0, 0.0, 1.0, 1.0).unwrap();
    assert!(writer.publish());
    service.release(key).unwrap();
    writer.destroy_quad(quad).unwrap();
    assert!(
        writer.publish(),
        "replacing the last frame drops its texture pin"
    );
    assert_eq!(service.stats().registry.retiring, 1);
    assert_eq!(
        *observed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        vec![false],
        "displaced frame reclamation wakes only after the bridge lock is released"
    );
    assert_eq!(service.maintain(8).finished, 1);

    let (key, retained) = texture(&service);
    let quad = writer.create_quad(retained, 0.0, 0.0, 1.0, 1.0).unwrap();
    assert!(writer.publish());
    service.release(key).unwrap();
    writer.destroy_quad(quad).unwrap();
    bridge.detach();
    assert_eq!(service.stats().registry.retiring, 1);
    assert_eq!(
        *observed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        vec![false, false],
        "detach releases the latest frame after the bridge lock is released"
    );
}

#[test]
fn a_key_without_a_retained_texture_reference_does_not_pin_the_resource() {
    let service = service();
    let (key, retained) = texture(&service);
    drop(retained);
    service.release(key).unwrap();
    assert_eq!(
        service.stats().registry.retiring,
        1,
        "negative control: a key is not a TextureRef"
    );
    assert_eq!(service.maintain(8).finished, 1);
}

#[test]
fn a_unique_displaced_frame_recycles_its_cleared_vector() {
    let service = service();
    let bridge = SceneBridge::new(Filter::Nearest);
    let sink = LatestSink::new();
    let sink_trait: Arc<dyn QuadSink> = Arc::clone(&sink) as Arc<dyn QuadSink>;
    bridge
        .attach(&desc(10, 10), pixels(10, 10), sink_trait)
        .unwrap();
    let mut writer = bridge.take_writer().unwrap();
    let key = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    assert!(writer.publish());
    writer.set_position(key, 1.0, 1.0).unwrap();
    assert!(writer.publish());
    let capacity = writer.spare_capacity();
    assert!(capacity >= 1);
    writer.set_position(key, 2.0, 2.0).unwrap();
    assert!(writer.publish());
    assert_eq!(
        writer.spare_capacity(),
        capacity,
        "the spare allocation is reused"
    );
}

#[test]
fn frame_churn_stays_within_live_frame_bounds_while_consumer_holds_a_snapshot() {
    let service = service();
    let bridge = SceneBridge::new(Filter::Nearest);
    let sink = LatestSink::new();
    let sink_trait: Arc<dyn QuadSink> = Arc::clone(&sink) as Arc<dyn QuadSink>;
    bridge
        .attach(&desc(10, 10), pixels(10, 10), sink_trait)
        .unwrap();
    let observed_max = Arc::new(AtomicUsize::new(0));
    let max_probe = Arc::clone(&observed_max);
    let bridge_probe = Arc::clone(&bridge);
    let mut writer = bridge.take_writer().unwrap();
    let key = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    writer.set_build_probe(move || {
        max_probe.fetch_max(bridge_probe.live_frames(), Ordering::SeqCst);
    });
    assert!(writer.publish());
    let mut consumer = Some(sink.latest().unwrap());

    for update in 0..256 {
        writer
            .set_position(key, f64::from(update), f64::from(update))
            .unwrap();
        assert!(writer.publish());
        assert!(
            bridge.live_frames() <= 3,
            "at rest the bridge, consumer and spare must stay within three frames"
        );
        if update % 7 == 0 {
            drop(consumer.take());
        } else if update % 7 == 1 {
            consumer = Some(sink.latest().unwrap());
        }
    }
    assert!(
        observed_max.load(Ordering::SeqCst) <= 4,
        "publication may temporarily keep at most four live frames"
    );
    drop(consumer);
    bridge.detach();
    assert_eq!(bridge.live_frames(), 0);
}

#[test]
fn build_runs_outside_the_lock_and_a_metrics_race_keeps_snapshot_coherent() {
    let service = service();
    let bridge = SceneBridge::new(Filter::Nearest);
    let sink = RecordingSink::new();
    attach(&bridge, &sink);
    let (entered_tx, entered_rx) = mpsc::channel();
    let gate = Arc::new(Barrier::new(2));
    let bridge_for_probe = Arc::clone(&bridge);
    let gate_for_probe = Arc::clone(&gate);
    let mut writer = bridge.take_writer().unwrap();
    let _key = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 2.0, 2.0)
        .unwrap();
    writer.set_build_probe(move || {
        entered_tx.send(bridge_for_probe.lock_is_held()).unwrap();
        gate_for_probe.wait();
    });
    let publishing = thread::spawn(move || {
        let published = writer.publish();
        (writer, published)
    });
    assert!(!entered_rx.recv_timeout(Duration::from_secs(2)).unwrap());
    bridge.set_metrics((100, 80), pixels(300, 240));
    gate.wait();
    let (_writer, published) = publishing.join().unwrap();
    assert!(published);
    let snapshots = sink.snapshots();
    assert_eq!(snapshots.last().unwrap().metrics.pixels, pixels(300, 240));
    assert_eq!(
        snapshots
            .last()
            .unwrap()
            .scene
            .as_ref()
            .unwrap()
            .quads()
            .len(),
        1
    );
    assert!(
        snapshots
            .windows(2)
            .all(|pair| pair[0].generation < pair[1].generation)
    );
}

#[test]
fn publication_before_attach_is_in_the_first_snapshot_and_detach_discards_without_building() {
    let service = service();
    let bridge = SceneBridge::new(Filter::Nearest);
    let mut writer = bridge.take_writer().unwrap();
    let key = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 2.0, 2.0)
        .unwrap();
    assert!(writer.publish());
    let sink = RecordingSink::new();
    attach(&bridge, &sink);
    let first = latest_snapshot(&sink);
    assert_eq!(first.scene.unwrap().quads().len(), 1);
    bridge.detach();
    let builds = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&builds);
    writer.set_build_probe(move || {
        calls.fetch_add(1, Ordering::SeqCst);
    });
    writer.set_position(key, 1.0, 1.0).unwrap();
    let before = sink.count();
    assert!(!writer.publish());
    assert_eq!(
        builds.load(Ordering::SeqCst),
        0,
        "ended phase is checked before O(quads) build"
    );
    assert_eq!(
        sink.count(),
        before,
        "nothing is published after detach returns"
    );
    assert_eq!(bridge.phase(), Phase::Ended);
    assert_eq!(bridge.counts().publication_discarded, 1);
}

#[test]
fn detach_during_build_discards_the_frame_after_the_end() {
    let service = service();
    let bridge = SceneBridge::new(Filter::Nearest);
    let sink = RecordingSink::new();
    attach(&bridge, &sink);
    let (entered_tx, entered_rx) = mpsc::channel();
    let gate = Arc::new(Barrier::new(2));
    let gate_probe = Arc::clone(&gate);
    let mut writer = bridge.take_writer().unwrap();
    writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    writer.set_build_probe(move || {
        entered_tx.send(()).unwrap();
        gate_probe.wait();
    });
    let publishing = thread::spawn(move || writer.publish());
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    bridge.detach();
    let after_detach = sink.count();
    gate.wait();
    assert!(!publishing.join().unwrap());
    assert_eq!(sink.count(), after_detach);
    assert_eq!(bridge.counts().publication_discarded, 1);
}

#[test]
fn frame_placement_matches_legacy_destination_and_normalized_source() {
    let service = service();
    let (_, texture) = texture(&service);
    let cases = [
        (
            0.5,
            1.25,
            8.0,
            4.0,
            Metrics {
                points_width: 10,
                points_height: 8,
                pixels: pixels(20, 12),

                ui_scale_k: None,
            },
        ),
        (
            -2.0,
            1.0,
            6.0,
            4.0,
            Metrics {
                points_width: 10,
                points_height: 8,
                pixels: pixels(20, 12),

                ui_scale_k: None,
            },
        ),
        (
            3.0,
            -1.0,
            4.0,
            5.0,
            Metrics {
                points_width: 10,
                points_height: 8,
                pixels: pixels(20, 12),

                ui_scale_k: None,
            },
        ),
        (
            50.0,
            50.0,
            3.0,
            3.0,
            Metrics {
                points_width: 10,
                points_height: 8,
                pixels: pixels(20, 12),

                ui_scale_k: None,
            },
        ),
    ];
    for (x, y, width, height, metrics) in cases {
        let legacy = Quad::new(image(8, 4), x, y, Some(width), Some(height)).unwrap();
        let frame = crate::FrameQuad {
            texture: texture.clone(),
            x,
            y,
            width,
            height,
            clip: None,
            tint: crate::Tint::WHITE,
        };
        let old_place = legacy.place(&metrics);
        let frame_place = frame.place(&metrics);
        assert_eq!(old_place.is_some(), frame_place.is_some());
        if let (Some(old), Some(new)) = (old_place, frame_place) {
            assert_eq!(old.destination, new.destination);
            let expected = SourceRect {
                left: old.source.left / 8.0,
                top: old.source.top / 4.0,
                right: old.source.right / 8.0,
                bottom: old.source.bottom / 4.0,
            };
            assert_eq!(new.source, expected);
        }
    }
}

#[test]
fn place_is_placement_plus_the_texture_for_every_geometry_case() {
    let service = service();
    let (_key, texture) = texture(&service);
    let scale_one = Metrics {
        points_width: 10,
        points_height: 8,
        pixels: pixels(10, 8),

        ui_scale_k: None,
    };
    let scale_two = Metrics {
        points_width: 10,
        points_height: 8,
        pixels: pixels(20, 16),

        ui_scale_k: None,
    };
    // (x, y, width, height): on screen; clipped at the left, the top, the right and the bottom (the source trimmed); wholly off
    // screen; and without extent in pixels.
    let rects = [
        (2.0, 2.0, 4.0, 3.0),
        (-2.0, 1.0, 6.0, 4.0),
        (3.0, -1.0, 4.0, 5.0),
        (8.0, 1.0, 6.0, 4.0),
        (3.0, 6.0, 4.0, 5.0),
        (50.0, 50.0, 3.0, 3.0),
        (4.0, 4.0, 0.0, 3.0),
        (4.0, 4.0, 3.0, 0.0),
        (0.5, 1.25, 8.0, 4.0),
    ];
    let mut placed_cases = 0;
    for metrics in [scale_one, scale_two] {
        for (x, y, width, height) in rects {
            let frame = crate::FrameQuad {
                texture: texture.clone(),
                x,
                y,
                width,
                height,
                clip: None,
                tint: crate::Tint::WHITE,
            };
            let placement = frame.placement(&metrics);
            let placed = frame.place(&metrics);
            assert_eq!(
                placement.is_some(),
                placed.is_some(),
                "both place or neither, at {x} {y} {width} {height}"
            );
            if let (Some(placement), Some(placed)) = (placement, placed) {
                assert_eq!(placement.destination, placed.destination);
                assert_eq!(placement.source, placed.source);
                assert_eq!(placed.texture.key(), texture.key());
                placed_cases += 1;
            }
        }
    }
    assert!(placed_cases >= 10, "the cases include placed quads");
}
