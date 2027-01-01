use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use super::super::support::{
    EagerSink, LatestSink, LiveImages, PATIENCE, RecordingSink, desc, image, lock_held_by, pixels,
    quad_at,
};
use super::{attach, bridge, on_thread, take_writer};
use crate::budget::MAX_RENDERER_IMAGES;
use crate::{Phase, QuadSink, WriteCounts};

#[test]
fn a_write_after_the_end_is_discarded_counted_and_changes_nothing() {
    let (bridge, sink, picture) = (bridge(), RecordingSink::new(), image(10, 10));
    let writer = take_writer(&bridge);
    attach(&bridge, &sink);
    writer.set_quad(quad_at(&picture, 0.0, 0.0, 10.0, 10.0));
    bridge.detach();
    bridge.detach();
    assert_eq!(bridge.phase(), Phase::Ended, "detach is idempotent");
    let published = sink.count();
    writer.set_quad(quad_at(&picture, 50.0, 50.0, 10.0, 10.0));
    writer.clear_quad();
    assert_eq!(sink.count(), published);
    assert_eq!(
        bridge.counts(),
        WriteCounts {
            accepted: 3,
            discarded: 2,
            ..WriteCounts::default()
        }
    );
}

#[test]
fn with_a_stalled_consumer_the_producer_keeps_making_progress() {
    // The sink's consumer never takes a value. Each write must still return: a hang is a failure, found by the
    // timeout and not by an assertion about time.
    let (bridge, sink, picture) = (bridge(), LatestSink::new(), image(10, 10));
    bridge
        .attach(
            &desc(100, 100),
            pixels(100, 100),
            Arc::clone(&sink) as Arc<dyn QuadSink>,
        )
        .unwrap();
    let (done, finished) = mpsc::channel();
    let producer = on_thread(take_writer(&bridge), move |writer| {
        for step in 0..5000 {
            writer.set_quad(quad_at(&picture, f64::from(step % 90), 0.0, 10.0, 10.0));
        }
        done.send(()).unwrap();
    });
    finished
        .recv_timeout(PATIENCE)
        .expect("the producer waited for the consumer");
    producer.join().unwrap();
    assert_eq!(
        sink.latest().unwrap().generation,
        5001,
        "the sink holds the latest of 5000 writes and the attach"
    );
    assert_eq!(sink.history().len(), 5001);
}

#[test]
fn an_image_is_never_dropped_while_the_bridge_lock_is_held() {
    // Single threaded, so a lock found held by a drop can only be held by this thread.
    let (bridge, live, sink) = (bridge(), LiveImages::default(), LatestSink::new());
    bridge
        .attach(
            &desc(100, 100),
            pixels(100, 100),
            Arc::clone(&sink) as Arc<dyn QuadSink>,
        )
        .unwrap();
    let (writer, held) = (take_writer(&bridge), lock_held_by(&bridge));
    // A scene replaced twice, then cleared: every displaced quad and snapshot is dropped after the lock.
    for _ in 0..3 {
        let picture = live.make(10, 10, held.clone());
        writer.set_quad(quad_at(&picture, 0.0, 0.0, 10.0, 10.0));
    }
    writer.clear_quad();
    // A write after the end: the quad it brings is dropped after the lock too.
    bridge.detach();
    let late = live.make(10, 10, held.clone());
    writer.set_quad(quad_at(&late, 0.0, 0.0, 10.0, 10.0));
    drop(late);
    // A sink that detach removes, still holding a snapshot of the last image (a recording sink keeps every
    // snapshot): the sink goes after the lock does, taking the image with it.
    let (second, second_sink) = (self::bridge(), RecordingSink::new());
    attach(&second, &second_sink);
    let second_writer = take_writer(&second);
    let image_in_sink = live.make(10, 10, lock_held_by(&second));
    second_writer.set_quad(quad_at(&image_in_sink, 0.0, 0.0, 10.0, 10.0));
    drop(image_in_sink);
    second_writer.clear_quad();
    assert_eq!(live.live(), 1, "only the recording sink still has it");
    drop(second_sink);
    second.detach();
    let probes = live.probes();
    assert_eq!(probes.len(), 5, "every image was dropped: {probes:?}");
    assert!(
        probes.iter().all(|held| !held),
        "an image was dropped under the lock: {probes:?}"
    );
    assert_eq!(live.live(), 0);
}

#[test]
fn the_bridges_own_references_are_dropped_after_the_lock_even_when_the_sink_keeps_none() {
    // The eager sink drops the snapshot it replaces inside `publish`, so the bridge's quad is the last
    // reference to each image: when the bridge drops it, it is the bridge that frees the image.
    let (bridge, live) = (bridge(), LiveImages::default());
    bridge
        .attach(
            &desc(100, 100),
            pixels(100, 100),
            EagerSink::new() as Arc<dyn QuadSink>,
        )
        .unwrap();
    let (writer, held) = (take_writer(&bridge), lock_held_by(&bridge));
    for _ in 0..3 {
        let picture = live.make(10, 10, held.clone());
        writer.set_quad(quad_at(&picture, 0.0, 0.0, 10.0, 10.0));
    }
    writer.clear_quad();
    assert_eq!(live.probes(), vec![false; 3], "all three, outside the lock");
    assert_eq!(live.live(), 0, "and before the write returned");
}

#[test]
fn the_probe_sees_a_drop_made_while_the_lock_is_held() {
    // The control: the same probe, with an image dropped inside the lock on purpose.
    let (bridge, live) = (bridge(), LiveImages::default());
    let picture = live.make(10, 10, lock_held_by(&bridge));
    bridge.with_lock_held(|| drop(picture));
    assert_eq!(live.probes(), vec![true]);
}

#[test]
fn what_a_write_displaces_is_dropped_before_the_write_returns() {
    // One image in the scene and the sink's slot; the render thread holds none. A replacing write leaves
    // exactly the new image alive when it returns: the old quad and the snapshot the sink handed back are gone.
    let (bridge, live, sink) = (bridge(), LiveImages::default(), LatestSink::new());
    bridge
        .attach(
            &desc(100, 100),
            pixels(100, 100),
            Arc::clone(&sink) as Arc<dyn QuadSink>,
        )
        .unwrap();
    let (writer, held) = (take_writer(&bridge), lock_held_by(&bridge));
    for step in 0..10 {
        let picture = live.make(10, 10, held.clone());
        writer.set_quad(quad_at(&picture, f64::from(step), 0.0, 10.0, 10.0));
        drop(picture);
        assert_eq!(live.live(), 1, "write {step}");
    }
    bridge.set_metrics((100, 100), pixels(200, 200));
    assert_eq!(live.live(), 1, "a metrics update displaces a snapshot too");
}

#[test]
fn replacing_the_scene_while_the_sink_holds_and_a_frame_is_mid_upload_keeps_at_most_four_images() {
    let (bridge, live, sink) = (bridge(), LiveImages::default(), LatestSink::new());
    bridge
        .attach(
            &desc(100, 100),
            pixels(100, 100),
            Arc::clone(&sink) as Arc<dyn QuadSink>,
        )
        .unwrap();
    let (writer, held) = (take_writer(&bridge), lock_held_by(&bridge));
    let mut most = 0;
    let mut uploading = None;
    for step in 0..200 {
        // The writer's own image, in hand while it is "decoded" and before it is written.
        let picture = live.make(10, 10, held.clone());
        most = most.max(live.live());
        writer.set_quad(quad_at(&picture, f64::from(step % 80), 0.0, 10.0, 10.0));
        most = most.max(live.live());
        drop(picture);
        if step % 50 == 0 {
            // The render thread takes the latest snapshot and holds it while it uploads: stalled.
            uploading = sink.take();
        }
        most = most.max(live.live());
    }
    assert!(
        most <= MAX_RENDERER_IMAGES + 1,
        "{most} decoded images alive at once"
    );
    assert!(uploading.is_some());
    drop(uploading);
    writer.clear_quad();
    sink.take();
    assert_eq!(live.live(), 0);
}

#[test]
fn a_displaced_image_is_dropped_outside_the_lock_when_the_sink_returns_and_when_it_panics() {
    // The consumer has already uploaded and released its snapshot of the old image, so the bridge's own quad is
    // the last reference to it. Replacing (or clearing) the scene displaces it: with a sink that returns, and
    // with one that panics mid-publication, it must be freed after the lock is released, not while the guard is
    // still alive during the unwind.
    for panics in [false, true] {
        for clearing in [false, true] {
            let (bridge, live, fault) = (
                bridge(),
                LiveImages::default(),
                Arc::new(AtomicBool::new(false)),
            );
            let sink = LatestSink::failing(&fault);
            bridge
                .attach(
                    &desc(100, 100),
                    pixels(100, 100),
                    Arc::clone(&sink) as Arc<dyn QuadSink>,
                )
                .unwrap();
            let (writer, held) = (take_writer(&bridge), lock_held_by(&bridge));
            let old = live.make(10, 10, held.clone());
            writer.set_quad(quad_at(&old, 0.0, 0.0, 10.0, 10.0));
            drop(old);
            drop(sink.take()); // the render thread drew it and released its reference
            fault.store(panics, Ordering::SeqCst);
            let new = live.make(10, 10, held.clone());
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                if clearing {
                    writer.clear_quad();
                } else {
                    writer.set_quad(quad_at(&new, 0.0, 0.0, 10.0, 10.0));
                }
            }));
            let case = format!("panics {panics}, clearing {clearing}");
            assert_eq!(outcome.is_err(), panics, "{case}");
            assert_eq!(bridge.is_poisoned(), panics, "{case}");
            // The old image is gone, and went outside the lock.
            assert_eq!(live.probes(), vec![false], "{case}");
            assert_eq!(
                live.live(),
                1,
                "{case}: only the new image remains (in hand, or the scene's)"
            );
            drop(new);
        }
    }
}

#[test]
fn a_poisoned_lock_does_not_stop_the_bridge() {
    let bridge = bridge();
    let armed = Arc::new(AtomicBool::new(false));
    let panics = {
        let armed = Arc::clone(&armed);
        RecordingSink::with_hook(move |_| {
            assert!(!armed.load(Ordering::SeqCst), "a sink that panics");
        })
    };
    bridge
        .attach(
            &desc(100, 100),
            pixels(100, 100),
            panics as Arc<dyn QuadSink>,
        )
        .unwrap();
    armed.store(true, Ordering::SeqCst);
    let picture = image(10, 10);
    let writing = on_thread(take_writer(&bridge), move |writer| {
        writer.set_quad(quad_at(&picture, 0.0, 0.0, 10.0, 10.0));
    });
    assert!(writing.join().is_err());
    assert!(bridge.is_poisoned());
    armed.store(false, Ordering::SeqCst);
    // The bridge still answers, and ends. (The writer died with its thread; the bridge does not need it.)
    bridge.set_metrics((100, 100), pixels(200, 200));
    bridge.detach();
    assert_eq!(bridge.phase(), Phase::Ended);
}
