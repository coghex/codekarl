//! Unit tests for Metal quad validation, placement, scenes, and latest-value slot handoff.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::*;

/// A pixel source of opaque white pixels that calls a function when it is dropped.
struct Source {
    bytes: Vec<u8>,
    on_drop: Option<Box<dyn Fn() + Send + Sync>>,
}

impl PixelSource for Source {
    fn pixels(&self) -> &[u8] {
        &self.bytes
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Some(on_drop) = &self.on_drop {
            on_drop();
        }
    }
}

fn source(width: u32, height: u32) -> Arc<dyn PixelSource> {
    Arc::new(Source {
        bytes: vec![255; (width * height * 4) as usize],
        on_drop: None,
    })
}

const WHOLE: DestinationRect = DestinationRect {
    left: 0,
    top: 0,
    right: 4,
    bottom: 4,
};

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> SourceRect {
    SourceRect {
        left,
        top,
        right,
        bottom,
    }
}

fn quad() -> MetalQuad {
    MetalQuad::new(
        source(2, 2),
        2,
        2,
        WHOLE,
        rect(0.0, 0.0, 2.0, 2.0),
        MetalFilter::Nearest,
    )
    .expect("a valid quad")
}

fn scene(generation: u64) -> MetalScene {
    MetalScene::new(generation, Some(quad()))
}

/// The generation of the scene the slot holds, and whether it has a quad.
fn held(slot: &MetalQuadSlot) -> (u64, bool) {
    let latest = slot.latest();
    (latest.generation(), latest.quad().is_some())
}

#[test]
fn a_valid_quad_keeps_what_it_was_given() {
    let made = quad();
    assert_eq!((made.width(), made.height()), (2, 2));
    assert_eq!(made.destination(), WHOLE);
    assert_eq!(made.source(), rect(0.0, 0.0, 2.0, 2.0));
    assert_eq!(made.filter(), MetalFilter::Nearest);
    assert_eq!(made.pixels().pixels().len(), 16);
    assert!(format!("{made:?}").contains("width: 2"));
}

#[test]
fn a_scene_keeps_its_generation_with_or_without_a_quad() {
    let with = scene(7);
    assert_eq!(with.generation(), 7);
    assert!(with.quad().is_some());
    let without = MetalScene::new(8, None);
    assert_eq!(without.generation(), 8);
    assert!(without.quad().is_none());
    assert!(format!("{without:?}").contains("generation: 8"));
}

#[test]
fn a_quad_refuses_a_bad_image_size() {
    for (width, height) in [
        (0, 2),
        (2, 0),
        (MAX_IMAGE_SIDE + 1, 1),
        (1, MAX_IMAGE_SIDE + 1),
    ] {
        // The source length is irrelevant: the size is checked first.
        let error = MetalQuad::new(
            source(1, 1),
            width,
            height,
            WHOLE,
            rect(0.0, 0.0, 1.0, 1.0),
            MetalFilter::Linear,
        )
        .expect_err("a bad size");
        assert_eq!(error, MetalQuadError::ImageSize { width, height });
    }
}

#[test]
fn the_image_cap_is_64_mib_exactly_and_is_checked_before_the_source_is_looked_at() {
    assert_eq!(MAX_IMAGE_BYTES, 64 * 1024 * 1024);
    // Exactly 64 MiB (4096 x 4096) is accepted, and so is the same bytes in another shape.
    for (width, height) in [(4096, 4096), (16_384, 1024), (1024, 16_384)] {
        let pixels: Arc<dyn PixelSource> = Arc::new(Source {
            bytes: vec![0; usize::try_from(MAX_IMAGE_BYTES).expect("64 MiB fits")],
            on_drop: None,
        });
        let made = MetalQuad::new(
            pixels,
            width,
            height,
            WHOLE,
            rect(0.0, 0.0, 1.0, 1.0),
            MetalFilter::Nearest,
        );
        assert!(made.is_ok(), "{width} x {height}: {made:?}");
    }
    // One row more is refused, naming the size, and before the source is looked at (a tiny source is
    // not a length error here): so nothing of it reaches the GPU.
    for (width, height) in [(4096, 4097), (4097, 4096), (16_384, 1025), (16_384, 16_384)] {
        let error = MetalQuad::new(
            source(1, 1),
            width,
            height,
            WHOLE,
            rect(0.0, 0.0, 1.0, 1.0),
            MetalFilter::Nearest,
        )
        .expect_err("over the cap");
        let bytes = u64::from(width) * u64::from(height) * 4;
        assert_eq!(
            error,
            MetalQuadError::ImageTooLarge { bytes },
            "{width} x {height}"
        );
        assert!(error.to_string().contains(&bytes.to_string()));
    }
    // 16385 wide is refused as a size.
    assert!(matches!(
        MetalQuad::new(
            source(1, 1),
            16_385,
            1,
            WHOLE,
            rect(0.0, 0.0, 1.0, 1.0),
            MetalFilter::Nearest
        ),
        Err(MetalQuadError::ImageSize { width: 16_385, .. })
    ));
}

#[test]
fn a_quad_refuses_a_source_of_the_wrong_length() {
    let error = MetalQuad::new(
        source(2, 2),
        2,
        3,
        WHOLE,
        rect(0.0, 0.0, 2.0, 3.0),
        MetalFilter::Nearest,
    )
    .expect_err("16 bytes are not 24");
    assert_eq!(
        error,
        MetalQuadError::PixelLength {
            expected: 24,
            actual: 16
        }
    );
    assert!(error.to_string().contains("16") && error.to_string().contains("24"));
}

#[test]
fn a_quad_refuses_an_empty_or_inside_out_destination() {
    for (left, top, right, bottom) in [(0, 0, 0, 4), (0, 0, 4, 0), (3, 0, 2, 4), (0, 3, 4, 2)] {
        let error = MetalQuad::new(
            source(2, 2),
            2,
            2,
            DestinationRect {
                left,
                top,
                right,
                bottom,
            },
            rect(0.0, 0.0, 2.0, 2.0),
            MetalFilter::Nearest,
        )
        .expect_err("a bad destination");
        assert_eq!(error, MetalQuadError::Destination);
    }
    // A destination partly or wholly off the drawable is still a valid rectangle.
    let off = DestinationRect {
        left: -10,
        top: -10,
        right: -2,
        bottom: 3,
    };
    assert!(
        MetalQuad::new(
            source(2, 2),
            2,
            2,
            off,
            rect(0.0, 0.0, 2.0, 2.0),
            MetalFilter::Nearest,
        )
        .is_ok()
    );
}

#[test]
fn a_quad_refuses_a_source_rectangle_that_is_not_finite_empty_or_outside_the_image() {
    let bad = [
        rect(f32::NAN, 0.0, 2.0, 2.0),
        rect(0.0, f32::INFINITY, 2.0, 2.0),
        rect(0.0, 0.0, f32::INFINITY, 2.0),
        rect(0.0, 0.0, 2.0, f32::NEG_INFINITY),
        rect(-0.5, 0.0, 2.0, 2.0),
        rect(0.0, -0.5, 2.0, 2.0),
        rect(0.0, 0.0, 2.5, 2.0),
        rect(0.0, 0.0, 2.0, 2.5),
        rect(1.0, 0.0, 1.0, 2.0),
        rect(0.0, 1.0, 2.0, 1.0),
        rect(1.5, 0.0, 1.0, 2.0),
    ];
    for source_rect in bad {
        let error = MetalQuad::new(source(2, 2), 2, 2, WHOLE, source_rect, MetalFilter::Nearest)
            .expect_err("a bad source rectangle");
        assert_eq!(error, MetalQuadError::Source, "{source_rect:?}");
    }
    // A trimmed region inside the image is valid.
    assert!(
        MetalQuad::new(
            source(2, 2),
            2,
            2,
            WHOLE,
            rect(0.5, 0.25, 1.5, 2.0),
            MetalFilter::Linear,
        )
        .is_ok()
    );
}

#[test]
fn a_quad_accepts_the_largest_image_side() {
    let made = MetalQuad::new(
        source(MAX_IMAGE_SIDE, 1),
        MAX_IMAGE_SIDE,
        1,
        WHOLE,
        rect(0.0, 0.0, 16_384.0, 1.0),
        MetalFilter::Nearest,
    );
    assert!(made.is_ok());
}

#[test]
fn the_slot_starts_with_generation_zero_and_no_quad_and_holds_the_latest_scene() {
    let slot = MetalQuadSlot::new();
    assert_eq!(held(&slot), (0, false));
    slot.publish(scene(3));
    assert_eq!(held(&slot), (3, true));
    slot.publish(scene(4));
    assert_eq!(held(&slot), (4, true));
    // A scene without a quad keeps its own generation.
    slot.publish(MetalScene::new(9, None));
    assert_eq!(held(&slot), (9, false));
    slot.publish(MetalScene::new(10, None));
    assert_eq!(held(&slot), (10, false));
}

#[test]
fn a_publish_before_any_wake_is_registered_is_kept_for_the_first_read() {
    let slot = MetalQuadSlot::new();
    slot.publish(scene(11));
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&woken);
    slot.register_wake(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(
        woken.load(Ordering::SeqCst),
        0,
        "registering a wake wakes nothing"
    );
    assert_eq!(held(&slot), (11, true));
}

#[test]
fn every_publish_after_registration_wakes_once_and_a_cleared_wake_is_not_called() {
    let slot = MetalQuadSlot::new();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&woken);
    slot.register_wake(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    slot.publish(scene(1));
    slot.publish(MetalScene::new(2, None));
    slot.publish(MetalScene::new(5, None));
    assert_eq!(woken.load(Ordering::SeqCst), 3);
    slot.clear_wake();
    slot.publish(scene(2));
    assert_eq!(woken.load(Ordering::SeqCst), 3);
}

#[test]
fn the_wake_runs_with_the_slots_lock_released() {
    let slot = MetalQuadSlot::new();
    let seen_held = Arc::new(AtomicBool::new(true));
    let probe = Arc::downgrade(&slot);
    let record = Arc::clone(&seen_held);
    slot.register_wake(Arc::new(move || {
        let held = probe.upgrade().is_some_and(|slot| slot.lock_is_held());
        record.store(held, Ordering::SeqCst);
    }));
    slot.publish(scene(1));
    assert!(!seen_held.load(Ordering::SeqCst));
}

#[test]
fn a_replaced_scene_is_dropped_after_the_lock_is_released() {
    let slot = MetalQuadSlot::new();
    let probe = Arc::downgrade(&slot);
    let drops = Arc::new(Mutex::new(Vec::new()));
    let make = |generation| {
        let (probe, drops) = (probe.clone(), Arc::clone(&drops));
        let pixels: Arc<dyn PixelSource> = Arc::new(Source {
            bytes: vec![0; 16],
            on_drop: Some(Box::new(move || {
                let held = probe.upgrade().is_some_and(|slot| slot.lock_is_held());
                drops
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(held);
            })),
        });
        let quad = MetalQuad::new(
            pixels,
            2,
            2,
            WHOLE,
            rect(0.0, 0.0, 2.0, 2.0),
            MetalFilter::Nearest,
        )
        .expect("a valid quad");
        MetalScene::new(generation, Some(quad))
    };
    slot.publish(make(1));
    slot.publish(make(2));
    slot.publish(MetalScene::new(3, None));
    slot.publish(MetalScene::new(4, None));
    let seen = drops.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(
        seen,
        vec![false, false],
        "both were dropped, outside the lock"
    );
}

#[test]
fn the_probe_sees_a_drop_made_while_the_lock_is_held() {
    // The control for the test above.
    let slot = MetalQuadSlot::new();
    let probe = Arc::downgrade(&slot);
    let held = Arc::new(AtomicBool::new(false));
    let record = Arc::clone(&held);
    let guard = slot.lock();
    let pixels = Source {
        bytes: Vec::new(),
        on_drop: Some(Box::new(move || {
            record.store(
                probe.upgrade().is_some_and(|slot| slot.lock_is_held()),
                Ordering::SeqCst,
            );
        })),
    };
    drop(pixels);
    drop(guard);
    assert!(held.load(Ordering::SeqCst));
}

#[test]
fn publishing_never_waits_for_a_consumer_that_never_reads() {
    // Nothing reads the slot: every publish must still return. A hang is a failure, found by the
    // timeout and not by an assertion about time.
    let slot = MetalQuadSlot::new();
    let (done, finished) = mpsc::channel();
    let publisher = {
        let slot = Arc::clone(&slot);
        thread::spawn(move || {
            for generation in 0..20_000 {
                slot.publish(scene(generation));
            }
            done.send(()).expect("the test is listening");
        })
    };
    finished
        .recv_timeout(Duration::from_secs(60))
        .expect("a publish waited for a consumer");
    publisher.join().expect("the publisher finishes");
    assert_eq!(held(&slot), (19_999, true));
}

#[test]
fn a_slot_can_be_published_to_from_many_threads_while_it_is_read() {
    let slot = MetalQuadSlot::new();
    let publishers: Vec<_> = (0..4_u64)
        .map(|index| {
            let slot = Arc::clone(&slot);
            thread::spawn(move || {
                for step in 0..2_000 {
                    slot.publish(scene(index * 10_000 + step));
                }
            })
        })
        .collect();
    let reader = {
        let slot = Arc::clone(&slot);
        thread::spawn(move || {
            let mut last = 0;
            for _ in 0..2_000 {
                last = slot.latest().generation();
            }
            last
        })
    };
    for publisher in publishers {
        publisher.join().expect("a publisher finishes");
    }
    reader.join().expect("the reader finishes");
    assert!(slot.latest().quad().is_some());
}
