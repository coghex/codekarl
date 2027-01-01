//! The scene bridge. Every race is controlled by a gate or a barrier inside a sink, never by a delay: a sink
//! is called with the bridge lock held, so blocking in it holds the lock at an exact point, and what the other
//! thread then does cannot be reordered.
//!
//! There is one writer per bridge, so a test takes it once and moves it to the thread that writes.

mod concurrency;
mod lifetime;

use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};

use super::support::{Gate, PATIENCE, RecordingSink, desc, image, pixels, quad_at};
use crate::{
    Filter, GroupError, Phase, PointRect, QuadSink, SceneBridge, SceneWriter, TopLayerWriter,
    WriteCounts, WriterTaken,
};

fn bridge() -> Arc<SceneBridge> {
    SceneBridge::new(Filter::Nearest)
}

#[test]
fn hit_regions_publish_with_the_frame_and_do_not_keep_it_alive() {
    let bridge = bridge();
    let mut writer = take_writer(&bridge);
    writer
        .set_hit(
            "panel",
            Some(vec![PointRect::new(1.0, 2.0, 3.0, 4.0)]),
            None,
        )
        .unwrap();
    assert!(writer.publish());
    assert_eq!(bridge.live_frames(), 1);
    let held_regions = bridge.hit_regions().expect("published hit regions");
    assert_eq!(held_regions.regions().len(), 1);
    assert_eq!(held_regions.regions()[0].key(), "panel");

    bridge.detach();
    assert_eq!(bridge.live_frames(), 0, "the retained table owns no frame");
    assert_eq!(
        held_regions.regions().len(),
        1,
        "reader keeps its immutable view"
    );
    assert!(
        bridge.hit_regions().is_none(),
        "detach clears the bridge view"
    );
}

fn take_writer(bridge: &Arc<SceneBridge>) -> SceneWriter {
    bridge.take_writer().unwrap()
}

fn attach(bridge: &SceneBridge, sink: &Arc<RecordingSink>) {
    let sink: Arc<dyn QuadSink> = Arc::clone(sink) as Arc<dyn QuadSink>;
    bridge
        .attach(&desc(100, 100), pixels(100, 100), sink)
        .unwrap();
}

/// Runs `body` with the writer on another thread, and hands the writer back when it is joined.
fn on_thread(
    writer: SceneWriter,
    body: impl FnOnce(&SceneWriter) + Send + 'static,
) -> JoinHandle<SceneWriter> {
    thread::spawn(move || {
        body(&writer);
        writer
    })
}

/// A sink that stops in `publish` for generation `at`: it says it is inside, then waits for the gate.
fn stopping_at(at: u64) -> (Arc<RecordingSink>, mpsc::Receiver<()>, Arc<Gate>) {
    let (inside, entered) = mpsc::channel();
    let gate = Arc::new(Gate::default());
    let waiting = Arc::clone(&gate);
    let sink = RecordingSink::with_hook(move |snapshot| {
        if snapshot.generation == at {
            inside.send(()).unwrap();
            waiting.wait();
        }
    });
    (sink, entered, gate)
}

fn within(entered: &mpsc::Receiver<()>) {
    match entered.recv_timeout(PATIENCE) {
        Ok(()) => {}
        Err(RecvTimeoutError::Timeout) => panic!("the sink was never entered"),
        Err(RecvTimeoutError::Disconnected) => panic!("the sink's thread ended"),
    }
}

fn moves<T: Send>() {}

// A type is `Sync` (or `Clone`) exactly when the second impl applies as well as the first, which makes the call
// to `check` ambiguous and the test fail to build. (The doctests of `SceneWriter` show the same as compile
// failures.)
trait AmbiguousIfSync<A> {
    fn check() {}
}
impl<T> AmbiguousIfSync<()> for T {}
impl<T: Sync> AmbiguousIfSync<u8> for T {}

trait AmbiguousIfClone<A> {
    fn check() {}
}
impl<T> AmbiguousIfClone<()> for T {}
impl<T: Clone> AmbiguousIfClone<u8> for T {}

#[test]
fn there_is_exactly_one_writer_and_it_can_move_between_threads_but_not_be_shared() {
    let bridge = bridge();
    let first = bridge.take_writer().unwrap();
    assert_eq!(bridge.take_writer().unwrap_err(), WriterTaken);
    assert_eq!(
        bridge.take_writer().unwrap_err(),
        WriterTaken,
        "every later take"
    );
    assert!(WriterTaken.to_string().contains("already taken"));
    // Dropping the writer does not return it: the bridge's one producer is gone for good.
    drop(first);
    assert!(bridge.take_writer().is_err());

    // Send: it moves to the writing thread. Neither Sync nor Clone: these do not build otherwise.
    moves::<SceneWriter>();
    <SceneWriter as AmbiguousIfSync<_>>::check();
    <SceneWriter as AmbiguousIfClone<_>>::check();
}

#[test]
fn top_writer_is_independent_and_each_snapshot_carries_both_latest_frames() {
    let bridge = bridge();
    let mut scene = bridge.take_writer().expect("scene writer");
    let mut top = bridge
        .take_top_writer()
        .expect("top writer beside scene writer");
    assert_eq!(bridge.take_top_writer().unwrap_err(), WriterTaken);
    let sink = RecordingSink::new();
    attach(&bridge, &sink);

    assert!(!top.publish(), "an unchanged top layer is not published");
    let scene_group = scene.create_group().expect("scene group");
    let top_group = top.create_group().expect("independent top group");
    assert_eq!(
        top.set_group_visible(scene_group, false),
        Err(GroupError::Foreign(scene_group))
    );
    assert_eq!(
        scene.set_group_visible(top_group, false),
        Err(GroupError::Foreign(top_group))
    );
    assert!(top.publish());
    let top_only = sink.last().expect("top-only snapshot");
    assert!(top_only.scene.is_none());
    assert_eq!(
        top_only.top_layer.as_ref().map(|frame| frame.number()),
        Some(1)
    );

    scene
        .set_hit(
            "scene",
            Some(vec![PointRect::new(1.0, 2.0, 3.0, 4.0)]),
            None,
        )
        .unwrap();
    assert!(scene.publish());
    let both = sink.last().expect("snapshot with both frames");
    assert_eq!(both.scene.as_ref().map(|frame| frame.number()), Some(1));
    assert_eq!(both.top_layer.as_ref().map(|frame| frame.number()), Some(1));
    assert_eq!(
        bridge
            .hit_regions()
            .expect("scene hit region")
            .regions()
            .len(),
        1
    );

    top.create_group().expect("second top publication");
    assert!(top.publish());
    let updated_top = sink.last().expect("latest coherent snapshot");
    assert_eq!(
        updated_top.scene.as_ref().map(|frame| frame.number()),
        Some(1)
    );
    assert_eq!(
        updated_top.top_layer.as_ref().map(|frame| frame.number()),
        Some(2)
    );
    assert_eq!(
        both.top_layer.as_ref().map(|frame| frame.number()),
        Some(1),
        "older snapshots remain immutable"
    );
    assert_eq!(sink.generations(), [1, 2, 3, 4]);

    top.create_group().expect("write queued before detach");
    bridge.detach();
    assert!(!top.publish(), "a queued write after detach is discarded");
    assert_eq!(bridge.counts().publication_discarded, 1);
}

#[test]
fn top_writer_is_send_but_not_sync_or_clone() {
    moves::<TopLayerWriter>();
    <TopLayerWriter as AmbiguousIfSync<_>>::check();
    <TopLayerWriter as AmbiguousIfClone<_>>::check();
}

#[test]
fn a_write_before_attach_is_in_the_first_published_snapshot() {
    let (bridge, picture) = (bridge(), image(20, 20));
    take_writer(&bridge).set_quad(quad_at(&picture, 10.0, 10.0, 20.0, 20.0));
    assert_eq!(bridge.phase(), Phase::Before);
    let sink = RecordingSink::new();
    attach(&bridge, &sink);
    assert_eq!(bridge.phase(), Phase::Attached);
    let first = sink.snapshots();
    assert_eq!(first.len(), 1);
    let placed = first[0].quad.as_ref().unwrap();
    assert!(Arc::ptr_eq(&placed.image, &picture));
    assert_eq!(
        (placed.destination.left, placed.destination.right),
        (10, 30)
    );
    assert_eq!(first[0].filter, Filter::Nearest);
    // Without a quad, the first snapshot is "no quad".
    let (empty, sink) = (self::bridge(), RecordingSink::new());
    attach(&empty, &sink);
    assert!(sink.last().unwrap().quad.is_none());
}

#[test]
fn the_filter_is_carried_in_every_snapshot() {
    let (bridge, sink) = (SceneBridge::new(Filter::Linear), RecordingSink::new());
    attach(&bridge, &sink);
    take_writer(&bridge).set_quad(quad_at(&image(4, 4), 0.0, 0.0, 4.0, 4.0));
    assert!(
        sink.snapshots()
            .iter()
            .all(|snapshot| snapshot.filter == Filter::Linear)
    );
}

#[test]
fn attach_refuses_to_run_twice_or_after_the_end() {
    let (bridge, sink) = (bridge(), RecordingSink::new());
    attach(&bridge, &sink);
    let again: Arc<dyn QuadSink> = RecordingSink::new();
    assert_eq!(
        bridge
            .attach(&desc(10, 10), pixels(10, 10), again)
            .unwrap_err()
            .phase,
        Phase::Attached
    );
    bridge.detach();
    let late: Arc<dyn QuadSink> = RecordingSink::new();
    assert_eq!(
        bridge
            .attach(&desc(10, 10), pixels(10, 10), late)
            .unwrap_err()
            .phase,
        Phase::Ended
    );
}

#[test]
fn every_change_publishes_in_generation_order() {
    let (bridge, sink) = (bridge(), RecordingSink::new());
    let (writer, picture) = (take_writer(&bridge), image(10, 10));
    attach(&bridge, &sink);
    writer.set_quad(quad_at(&picture, 0.0, 0.0, 10.0, 10.0));
    bridge.set_metrics((100, 100), pixels(200, 200));
    writer.set_quad(quad_at(&picture, 5.0, 5.0, 10.0, 10.0));
    writer.clear_quad();
    assert_eq!(sink.generations(), vec![1, 2, 3, 4, 5]);
    assert!(sink.last().unwrap().quad.is_none());
}

#[test]
fn clearing_with_no_quad_changes_nothing_and_is_counted() {
    let (bridge, sink) = (bridge(), RecordingSink::new());
    attach(&bridge, &sink);
    take_writer(&bridge).clear_quad();
    assert_eq!(sink.generations(), vec![1], "nothing published");
    assert_eq!(
        bridge.counts(),
        WriteCounts {
            accepted: 1,
            discarded: 0,
            ..WriteCounts::default()
        }
    );
}
