use std::sync::{Arc, Barrier};
use std::thread;

use super::super::support::{RecordingSink, image, pixels, quad_at};
use super::{attach, bridge, on_thread, stopping_at, take_writer, within};
use crate::{Phase, WriteCounts};

#[test]
fn attach_racing_a_write_strands_nothing_when_the_attach_is_in_progress() {
    // Forced order: the attach is inside its publication, holding the lock, when the write starts.
    let (bridge, picture) = (bridge(), image(20, 20));
    let (sink, entered, gate) = stopping_at(1);
    // Taken first: taking the writer needs the lock the attach is about to hold.
    let writer = take_writer(&bridge);
    let attacher = {
        let (bridge, sink) = (Arc::clone(&bridge), Arc::clone(&sink));
        thread::spawn(move || attach(&bridge, &sink))
    };
    within(&entered);
    let writing = on_thread(writer, move |writer| {
        writer.set_quad(quad_at(&picture, 0.0, 0.0, 20.0, 20.0));
    });
    gate.open();
    attacher.join().unwrap();
    writing.join().unwrap();
    assert_eq!(sink.generations(), vec![1, 2]);
    assert!(
        sink.snapshots()[0].quad.is_none(),
        "the attach published the scene it found"
    );
    assert!(
        sink.last().unwrap().quad.is_some(),
        "the write followed and was not stranded"
    );
}

#[test]
fn attach_racing_a_write_strands_nothing_in_either_order() {
    // Free race, started together by a barrier. Whichever wins, the last snapshot has the write.
    for _ in 0..300 {
        let (bridge, picture, sink) = (bridge(), image(20, 20), RecordingSink::new());
        let start = Arc::new(Barrier::new(3));
        let attacher = {
            let (bridge, sink, start) =
                (Arc::clone(&bridge), Arc::clone(&sink), Arc::clone(&start));
            thread::spawn(move || {
                start.wait();
                attach(&bridge, &sink);
            })
        };
        let writing = {
            let start = Arc::clone(&start);
            on_thread(take_writer(&bridge), move |writer| {
                start.wait();
                writer.set_quad(quad_at(&picture, 0.0, 0.0, 20.0, 20.0));
            })
        };
        start.wait();
        attacher.join().unwrap();
        writing.join().unwrap();
        let generations = sink.generations();
        assert!(
            generations.windows(2).all(|pair| pair[0] < pair[1]),
            "{generations:?}"
        );
        assert!(sink.last().unwrap().quad.is_some(), "{generations:?}");
    }
}

#[test]
fn a_metrics_change_racing_a_write_publishes_last_with_the_current_metrics() {
    // The write is inside its publication when the metrics change starts: the change follows, converting with
    // the new pixel size, and is the last thing published.
    let (bridge, picture) = (bridge(), image(10, 10));
    let (sink, entered, gate) = stopping_at(2);
    attach(&bridge, &sink);
    let writing = on_thread(take_writer(&bridge), move |writer| {
        writer.set_quad(quad_at(&picture, 10.0, 10.0, 10.0, 10.0));
    });
    within(&entered);
    let resizer = {
        let bridge = Arc::clone(&bridge);
        thread::spawn(move || bridge.set_metrics((100, 100), pixels(200, 200)))
    };
    gate.open();
    writing.join().unwrap();
    resizer.join().unwrap();
    let snapshots = sink.snapshots();
    assert_eq!(sink.generations(), vec![1, 2, 3]);
    assert_eq!(
        snapshots[1].quad.as_ref().unwrap().destination.left,
        10,
        "the write, at the old size"
    );
    let last = snapshots[2].quad.as_ref().unwrap();
    assert_eq!(
        (last.destination.left, last.destination.right),
        (20, 40),
        "the change, at the new size"
    );
}

#[test]
fn a_write_racing_a_metrics_change_converts_with_the_new_metrics() {
    // The other order: the metrics change is inside its publication when the write starts.
    let (bridge, picture) = (bridge(), image(10, 10));
    let (sink, entered, gate) = stopping_at(2);
    let writer = take_writer(&bridge);
    attach(&bridge, &sink);
    let resizer = {
        let bridge = Arc::clone(&bridge);
        thread::spawn(move || bridge.set_metrics((100, 100), pixels(200, 200)))
    };
    within(&entered);
    let writing = on_thread(writer, move |writer| {
        writer.set_quad(quad_at(&picture, 10.0, 10.0, 10.0, 10.0));
    });
    gate.open();
    resizer.join().unwrap();
    writing.join().unwrap();
    assert_eq!(sink.generations(), vec![1, 2, 3]);
    let last = sink.last().unwrap().quad.unwrap();
    assert_eq!(
        (last.destination.left, last.destination.right),
        (20, 40),
        "the write, at the new size"
    );
}

#[test]
fn a_metrics_change_and_a_write_started_together_end_with_the_current_metrics() {
    for _ in 0..300 {
        let (bridge, picture, sink) = (bridge(), image(10, 10), RecordingSink::new());
        attach(&bridge, &sink);
        let start = Arc::new(Barrier::new(3));
        let writing = {
            let start = Arc::clone(&start);
            on_thread(take_writer(&bridge), move |writer| {
                start.wait();
                writer.set_quad(quad_at(&picture, 10.0, 10.0, 10.0, 10.0));
            })
        };
        let resizer = {
            let (bridge, start) = (Arc::clone(&bridge), Arc::clone(&start));
            thread::spawn(move || {
                start.wait();
                bridge.set_metrics((100, 100), pixels(200, 200));
            })
        };
        start.wait();
        writing.join().unwrap();
        resizer.join().unwrap();
        let last = sink.last().unwrap().quad.unwrap();
        assert_eq!(
            (last.destination.left, last.destination.right),
            (20, 40),
            "{:?}",
            sink.generations()
        );
        let generations = sink.generations();
        assert!(
            generations.windows(2).all(|pair| pair[0] < pair[1]),
            "{generations:?}"
        );
    }
}

#[test]
fn detach_racing_a_write_publishes_nothing_after_detach_and_the_write_is_counted() {
    // The write is inside its publication when the detach starts: it completes, the detach follows, and
    // everything after is discarded.
    let (bridge, picture) = (bridge(), image(10, 10));
    let (sink, entered, gate) = stopping_at(2);
    attach(&bridge, &sink);
    let again = Arc::clone(&picture);
    let writing = on_thread(take_writer(&bridge), move |writer| {
        writer.set_quad(quad_at(&picture, 0.0, 0.0, 10.0, 10.0));
    });
    within(&entered);
    let detacher = {
        let bridge = Arc::clone(&bridge);
        thread::spawn(move || bridge.detach())
    };
    gate.open();
    let writer = writing.join().unwrap();
    detacher.join().unwrap();
    assert_eq!(sink.generations(), vec![1, 2]);
    assert_eq!(bridge.phase(), Phase::Ended);
    let published = sink.count();
    writer.set_quad(quad_at(&again, 1.0, 1.0, 10.0, 10.0));
    writer.clear_quad();
    bridge.set_metrics((100, 100), pixels(300, 300));
    assert_eq!(
        sink.count(),
        published,
        "nothing is published after the detach"
    );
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
fn detach_and_a_stream_of_writes_started_together_publish_nothing_after_detach_returns() {
    for _ in 0..200 {
        let (bridge, picture, sink) = (bridge(), image(10, 10), RecordingSink::new());
        attach(&bridge, &sink);
        let start = Arc::new(Barrier::new(2));
        let writing = {
            let start = Arc::clone(&start);
            on_thread(take_writer(&bridge), move |writer| {
                start.wait();
                for step in 0..200 {
                    writer.set_quad(quad_at(&picture, f64::from(step), 0.0, 10.0, 10.0));
                }
            })
        };
        start.wait();
        bridge.detach();
        let at_detach = sink.count();
        writing.join().unwrap();
        assert_eq!(
            sink.count(),
            at_detach,
            "a snapshot was published after detach returned"
        );
        let counts = bridge.counts();
        assert_eq!(counts.accepted, 200);
        assert_eq!(
            counts.discarded,
            200 - (at_detach as u64 - 1),
            "every write is either published or discarded"
        );
    }
}
