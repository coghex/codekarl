//! Quad tokens, tinting, slot reuse, refusals, edit coalescing, painter order, and pinning tests.

use super::*;

#[test]
fn quad_tokens_round_trip_and_reject_texture_tokens() {
    let service = service();
    let (texture_key, retained) = texture(&service);
    let bridge = SceneBridge::new(Filter::Nearest);
    let mut writer = bridge.take_writer().unwrap();
    let key = writer.create_quad(retained, 1.0, 2.0, 3.0, 4.0).unwrap();
    assert_eq!(QuadKey::from_token(&key.to_string()).unwrap(), key);
    assert_eq!(key.token().kind, TokenKind::Quad);
    assert_eq!(
        QuadKey::from_token(&texture_key.to_string()),
        Err(HandleError::WrongKind {
            expected: TokenKind::Quad,
            found: TokenKind::Texture,
        })
    );
}

#[test]
fn tint_rounds_straight_channels_and_publishes_only_as_a_scene_edit() {
    use crate::Tint;

    assert_eq!(
        Tint::from_straight(255, 255, 255, 128).rgba(),
        [128, 128, 128, 128]
    );
    assert_eq!(Tint::from_straight(10, 20, 30, 0).rgba(), [0, 0, 0, 0]);
    assert_eq!(Tint::default(), Tint::WHITE);

    let service = service();
    let bridge = SceneBridge::new(Filter::Nearest);
    let sink = RecordingSink::new();
    attach(&bridge, &sink);
    let mut writer = bridge.take_writer().unwrap();
    let key = writer
        .create_quad(texture(&service).1, 1.0, 2.0, 3.0, 4.0)
        .unwrap();
    assert!(writer.publish());
    let original = latest_snapshot(&sink).scene.unwrap().quads()[0].clone();
    assert_eq!(original.tint, Tint::WHITE);

    let tint = Tint::from_straight(0x6e, 0x13, 0x0f, 0x80);
    writer.set_tint(key, tint).unwrap();
    assert_eq!(sink.count(), 2, "tint edits wait for publication");
    assert!(writer.publish());
    let changed = latest_snapshot(&sink).scene.unwrap().quads()[0].clone();
    assert_eq!(changed.tint, tint);
    assert_eq!(
        (changed.x, changed.y, changed.width, changed.height),
        (original.x, original.y, original.width, original.height)
    );
    assert_eq!(changed.texture.key(), original.texture.key());
    assert!(!writer.publish());
}

#[test]
fn set_tint_refuses_foreign_and_stale_quad_keys() {
    let service = service();
    let bridge = SceneBridge::new(Filter::Nearest);
    let other = SceneBridge::new(Filter::Nearest);
    let mut writer = bridge.take_writer().unwrap();
    let foreign = other
        .take_writer()
        .unwrap()
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    let stale = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    writer.destroy_quad(stale).unwrap();
    assert!(matches!(
        writer.set_tint(foreign, crate::Tint::WHITE),
        Err(QuadError::Foreign(_))
    ));
    assert!(matches!(
        writer.set_tint(stale, crate::Tint::WHITE),
        Err(QuadError::Stale(_))
    ));
}

#[test]
fn slots_reuse_oldest_first_and_stale_or_foreign_keys_are_refused() {
    let service = service();
    let bridge = SceneBridge::with_limits(
        Filter::Nearest,
        SceneLimits {
            max_quads: 4,
            ..SceneLimits::DEFAULT
        },
    )
    .unwrap();
    let other = SceneBridge::new(Filter::Nearest);
    let mut writer = bridge.take_writer().unwrap();
    let foreign = other
        .take_writer()
        .unwrap()
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    let a = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    let b = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    writer.destroy_quad(b).unwrap();
    writer.destroy_quad(a).unwrap();
    assert!(matches!(
        writer.set_position(foreign, 1.0, 1.0),
        Err(QuadError::Foreign(_))
    ));
    assert!(matches!(
        writer.set_position(b, 1.0, 1.0),
        Err(QuadError::Stale(_))
    ));
    let first = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    let second = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    assert_eq!(
        (first.slot(), first.generation()),
        (b.slot(), b.generation() + 1)
    );
    assert_eq!(
        (second.slot(), second.generation()),
        (a.slot(), a.generation() + 1)
    );
}

#[test]
fn exhausted_generation_slots_are_never_reused() {
    let service = service();
    let bridge = SceneBridge::with_limits(
        Filter::Nearest,
        SceneLimits {
            max_quads: 1,
            ..SceneLimits::DEFAULT
        },
    )
    .unwrap();
    let mut writer = bridge.take_writer().unwrap();
    let first = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    let exhausted = writer.force_generation(first, u64::MAX);
    writer.destroy_quad(exhausted).unwrap();
    let next = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    assert_ne!(next.slot(), exhausted.slot());
    assert_eq!(next.generation(), 1);
}

#[test]
fn capacity_and_geometry_refusals_leave_scene_unchanged() {
    assert_eq!(SceneLimits::default().max_quads, 131_072);
    assert!(
        SceneLimits {
            max_quads: 1,
            ..SceneLimits::DEFAULT
        }
        .validate()
        .is_ok()
    );
    assert!(
        SceneLimits {
            max_quads: 1_048_576,
            ..SceneLimits::DEFAULT
        }
        .validate()
        .is_ok()
    );
    let invalid = SceneLimits {
        max_quads: 0,
        ..SceneLimits::DEFAULT
    }
    .validate()
    .unwrap_err();
    assert_eq!((invalid.field, invalid.value), ("max_quads", 0));
    assert!(matches!(
        SceneBridge::with_limits(
            Filter::Nearest,
            SceneLimits {
                max_quads: 1_048_577,
                ..SceneLimits::DEFAULT
            }
        ),
        Err(SceneLimitsError {
            field: "max_quads",
            ..
        })
    ));

    let service = service();
    let bridge = SceneBridge::with_limits(
        Filter::Nearest,
        SceneLimits {
            max_quads: 1,
            ..SceneLimits::DEFAULT
        },
    )
    .unwrap();
    let sink = RecordingSink::new();
    attach(&bridge, &sink);
    let mut writer = bridge.take_writer().unwrap();
    let key = writer
        .create_quad(texture(&service).1, 3.0, 4.0, 5.0, 6.0)
        .unwrap();
    assert!(matches!(
        writer.create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0),
        Err(QuadError::Full { capacity: 1 })
    ));
    assert!(matches!(
        writer.set_position(key, f64::NAN, 2.0),
        Err(QuadError::NotFinite { field: "x" })
    ));
    assert!(matches!(
        writer.set_rect(key, 8.0, 9.0, 0.0, 10.0),
        Err(QuadError::BadSize { field: "width", .. })
    ));
    assert_eq!(writer.quad_count(), 1);
    assert!(writer.publish());
    let frame = latest_snapshot(&sink).scene.unwrap();
    assert!((frame.quads()[0].x - 3.0).abs() < f64::EPSILON);
    assert_eq!(
        (frame.quads()[0].width, frame.quads()[0].height),
        (5.0, 6.0)
    );
}

#[test]
fn edits_coalesce_until_publish_and_noop_publish_keeps_generation() {
    let service = service();
    let bridge = SceneBridge::new(Filter::Nearest);
    let sink = RecordingSink::new();
    attach(&bridge, &sink);
    let mut writer = bridge.take_writer().unwrap();
    let key = writer
        .create_quad(texture(&service).1, 1.0, 2.0, 3.0, 4.0)
        .unwrap();
    writer.set_position(key, 5.0, 6.0).unwrap();
    writer.set_rect(key, 7.0, 8.0, 9.0, 10.0).unwrap();
    assert_eq!(sink.count(), 1, "edits do not publish");
    assert!(writer.publish());
    let first = latest_snapshot(&sink);
    assert_eq!(first.generation, 2);
    assert_eq!(first.scene.as_ref().unwrap().number(), 1);
    assert!((first.scene.as_ref().unwrap().quads()[0].x - 7.0).abs() < f64::EPSILON);
    assert!(!writer.publish());
    assert_eq!(sink.count(), 2, "unchanged publication is skipped");
    assert_eq!(bridge.counts().published, 1);

    let transient = writer
        .create_quad(texture(&service).1, 0.0, 0.0, 1.0, 1.0)
        .unwrap();
    writer.destroy_quad(transient).unwrap();
    assert!(
        writer.publish(),
        "create then destroy remains a scene change"
    );
    assert!(latest_snapshot(&sink).scene.unwrap().quads().len() == 1);
}

#[test]
fn painter_order_survives_destroy_edits_and_legacy_writes() {
    let service = service();
    let bridge = SceneBridge::new(Filter::Linear);
    let sink = RecordingSink::new();
    attach(&bridge, &sink);
    let mut writer = bridge.take_writer().unwrap();
    let (a_texture, a_ref) = texture(&service);
    let (b_texture, b_ref) = texture(&service);
    let (c_texture, c_ref) = texture(&service);
    let a = writer.create_quad(a_ref, 0.0, 0.0, 2.0, 2.0).unwrap();
    let b = writer.create_quad(b_ref, 1.0, 1.0, 2.0, 2.0).unwrap();
    let _c = writer.create_quad(c_ref, 2.0, 2.0, 2.0, 2.0).unwrap();
    writer.destroy_quad(b).unwrap();
    let (d_texture, d_ref) = texture(&service);
    let _d = writer.create_quad(d_ref, 3.0, 3.0, 2.0, 2.0).unwrap();
    writer.set_position(a, 9.0, 9.0).unwrap();
    assert!(writer.publish());
    let frame = latest_snapshot(&sink).scene.unwrap();
    assert_eq!(
        frame
            .quads()
            .iter()
            .map(|quad| quad.texture.key())
            .collect::<Vec<_>>(),
        vec![a_texture, c_texture, d_texture],
    );
    assert!(
        !frame
            .quads()
            .iter()
            .any(|quad| quad.texture.key() == b_texture)
    );
    assert_eq!(
        frame.quads().iter().map(|quad| quad.x).collect::<Vec<_>>(),
        vec![9.0, 2.0, 3.0]
    );
    writer.set_quad(Quad::new(image(4, 4), 0.0, 0.0, Some(4.0), Some(4.0)).unwrap());
    let with_legacy = latest_snapshot(&sink);
    assert!(with_legacy.quad.is_some());
    assert!(Arc::ptr_eq(with_legacy.scene.as_ref().unwrap(), &frame));
    writer.clear_quad();
    let without_legacy = latest_snapshot(&sink);
    assert!(without_legacy.quad.is_none());
    assert!(Arc::ptr_eq(without_legacy.scene.as_ref().unwrap(), &frame));
}

#[test]
fn latest_and_consumer_frames_pin_texture_until_the_last_snapshot_is_dropped() {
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
    let consumer = sink.latest().unwrap();
    service.release(key).unwrap();
    writer.destroy_quad(quad).unwrap();
    assert!(writer.publish());
    assert_eq!(
        service.stats().registry.retiring,
        0,
        "consumer snapshot still pins the texture"
    );
    assert_eq!(consumer.scene.as_ref().unwrap().quads().len(), 1);
    drop(consumer);
    assert_eq!(service.stats().registry.retiring, 1);
    assert_eq!(
        *observed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        vec![false],
        "dropping the last frame pin wakes retirement after the bridge lock is released"
    );
    bridge.detach();
    assert_eq!(service.maintain(8).finished, 1);
}
