use super::*;

// ---------------------------------------------------------------------------------------------
// A panic in the sink: the writer's cleanup counts everything it had taken, exactly once.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_sink_panic_counts_the_record_the_sink_held_and_the_queue_exactly_once() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 4);
    let _release = Release(sink.clone());
    // r0 is in the sink's hands; r1 and r2 wait in the queue.
    logger.log(Level::Info, "test", "r0");
    sink.wait_started(1);
    logger.log(Level::Info, "test", "r1");
    logger.log(Level::Info, "test", "r2");
    sink.panic_writes();
    assert_eq!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete {
            queued: 0,
            in_flight: false,
            dropped: 3,
            sink_error: Some(io::ErrorKind::Other),
        }
    );
    assert!(sink.output().is_empty(), "nothing was ever written");
    assert_eq!(logger.dropped_total(), 3);
}

#[test]
fn a_sink_panic_in_a_multi_record_batch_counts_the_rest_of_the_batch() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 4);
    let _release = Release(sink.clone());
    // r0 goes out as a batch of one; r1 and r2 are then taken together as the next batch.
    logger.log(Level::Info, "test", "r0");
    sink.wait_started(1);
    logger.log(Level::Info, "test", "r1");
    logger.log(Level::Info, "test", "r2");
    sink.allow(1);
    sink.wait_started(2);
    // The writer holds [r1, r2] and is inside r1's write; r3 is queued behind them.
    logger.log(Level::Info, "test", "r3");
    sink.panic_writes();
    assert_eq!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete {
            queued: 0,
            in_flight: false,
            dropped: 3,
            sink_error: Some(io::ErrorKind::Other),
        }
    );
    // Only r0, which the sink wrote before the panic, was delivered.
    assert_eq!(sink.output(), "INFO  test: r0\n");
    assert_eq!(logger.dropped_total(), 3);
}

#[test]
fn a_sink_panic_wakes_every_space_waiter_and_counts_each_record_once() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 2);
    let probes = logger.probes();
    let (done, finished) = mpsc::channel();
    thread::scope(|scope| {
        let _wake = WakeWaiters(&logger);
        let _release = Release(sink.clone());
        logger.log(Level::Info, "test", "r0");
        sink.wait_started(1);
        logger.log(Level::Info, "test", "r1");
        logger.log(Level::Info, "test", "r2");
        for number in 0..3 {
            scope.spawn({
                let logger = &logger;
                let done = done.clone();
                move || {
                    logger.log(Level::Info, "test", format_args!("w{number}"));
                    done.send(()).expect("the test is listening");
                }
            });
        }
        wait_for_space_waiters(&probes, 3);
        sink.panic_writes();
        for _ in 0..3 {
            finished
                .recv_timeout(BOUND)
                .expect("a waiter returns after the panic");
        }
        // r0 (in the sink's hands), r1 and r2 (queued) and the three waiters, each once.
        assert_eq!(
            logger.flush(BOUND),
            FlushOutcome::Incomplete {
                queued: 0,
                in_flight: false,
                dropped: 6,
                sink_error: Some(io::ErrorKind::Other),
            }
        );
        let begun = Instant::now();
        logger.log(Level::Info, "test", "late");
        assert!(begun.elapsed() < Duration::from_millis(500));
        assert_eq!(logger.dropped_total(), 7);
        assert!(sink.output().is_empty());
    });
}

// ---------------------------------------------------------------------------------------------
// CK-104: a sink panic's payload is disposed of on the writer thread.
// ---------------------------------------------------------------------------------------------

/// Whether the writer thread itself has ended (not merely closed the logger: `Exit` publishes that
/// before the stack, the sink and the payload are destroyed).
fn writer_has_ended(logger: &Logger) -> bool {
    logger.handle.as_ref().is_some_and(JoinHandle::is_finished)
}

/// A logger whose sink holds r0 (and panics, with a payload whose drop panics, when released) with r1
/// and r2 queued, as in `a_sink_panic_counts_the_record_the_sink_held_and_the_queue_exactly_once`.
/// Returns the counts for the payload.
fn after_a_bomb_panic(sink: &TestSink, logger: &Logger) -> BombCounts {
    logger.log(Level::Info, "test", "r0");
    sink.wait_started(1);
    logger.log(Level::Info, "test", "r1");
    logger.log(Level::Info, "test", "r2");
    sink.panic_writes_with_a_bomb()
}

#[test]
fn a_sink_panic_with_a_payload_whose_drop_panics_counts_each_record_once_and_closes() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 4);
    let _release = Release(sink.clone());
    let (drops, _threads) = after_a_bomb_panic(&sink, &logger);
    assert_eq!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete {
            queued: 0,
            in_flight: false,
            dropped: 3,
            sink_error: Some(io::ErrorKind::Other),
        }
    );
    assert!(sink.output().is_empty(), "nothing was ever written");
    assert_eq!(logger.dropped_total(), 3);
    assert!(logger.is_closed());
    wait_until("the writer to end", || writer_has_ended(&logger));
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "the payload is dropped once"
    );
}

#[test]
fn a_sink_panic_with_a_payload_whose_drop_panics_wakes_every_space_waiter() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 2);
    let probes = logger.probes();
    let (done, finished) = mpsc::channel();
    thread::scope(|scope| {
        let _wake = WakeWaiters(&logger);
        let _release = Release(sink.clone());
        logger.log(Level::Info, "test", "r0");
        sink.wait_started(1);
        logger.log(Level::Info, "test", "r1");
        logger.log(Level::Info, "test", "r2");
        for number in 0..3 {
            scope.spawn({
                let logger = &logger;
                let done = done.clone();
                move || {
                    logger.log(Level::Info, "test", format_args!("w{number}"));
                    done.send(()).expect("the test is listening");
                }
            });
        }
        wait_for_space_waiters(&probes, 3);
        let (drops, _threads) = sink.panic_writes_with_a_bomb();
        for _ in 0..3 {
            finished
                .recv_timeout(BOUND)
                .expect("a waiter returns after the panic");
        }
        assert_eq!(
            logger.flush(BOUND),
            FlushOutcome::Incomplete {
                queued: 0,
                in_flight: false,
                dropped: 6,
                sink_error: Some(io::ErrorKind::Other),
            }
        );
        wait_until("the writer to end", || writer_has_ended(&logger));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn the_writer_ends_normally_and_disposes_of_a_sink_panics_payload_on_itself() {
    let sink = TestSink::new();
    sink.allow(0);
    let mut logger = logger(&sink, 4);
    let _release = Release(sink.clone());
    let (drops, threads) = after_a_bomb_panic(&sink, &logger);
    let handle = logger.handle.take().expect("the logger owns its writer");
    wait_until("the writer to end", || handle.is_finished());
    let writer = handle.thread().id();
    // The writer's real result: normal, so a detached writer has no payload for the standard library to
    // drop (and abort on), and a join has none to hand to its caller.
    handle.join().expect("the writer ends without a payload");
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "the payload is dropped once"
    );
    assert_eq!(
        *threads.lock().expect("must be Ok or Some"),
        [writer],
        "it was dropped on the writer thread"
    );
}

#[test]
fn dropping_a_logger_whose_writer_ended_by_such_a_panic_returns_normally() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 4);
    let _release = Release(sink.clone());
    let (drops, _threads) = after_a_bomb_panic(&sink, &logger);
    // The handle stays attached: `Logger::drop` finds a finished writer and joins it.
    wait_until("the writer to end", || writer_has_ended(&logger));
    let dropped = catch_unwind(AssertUnwindSafe(move || drop(logger)));
    assert!(dropped.is_ok(), "dropping the logger unwound");
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

/// The control for the three tests above: the writer as it was before this change, `run_writer` as the
/// thread's whole body, ends with the sink's payload. Joining it hands the payload over, and dropping
/// that payload panics: exactly what `Logger::drop` would have done, and what the standard library
/// would have aborted on for a detached writer. So the assertions above can fail.
#[test]
fn control_a_writer_without_the_catch_ends_with_a_payload_whose_drop_panics() {
    let sink = TestSink::new();
    sink.allow(0);
    let mut logger =
        Logger::start(sink.boxed(), settings(), 4, run_writer).expect("must be Ok or Some");
    let _release = Release(sink.clone());
    let (drops, _threads) = after_a_bomb_panic(&sink, &logger);
    let handle = logger.handle.take().expect("the logger owns its writer");
    wait_until("the unguarded writer to end", || handle.is_finished());
    let payload = handle
        .join()
        .expect_err("the unguarded writer ends with the sink's payload");
    let dropped = catch_unwind(AssertUnwindSafe(move || drop(payload)));
    assert!(dropped.is_err(), "dropping the payload panics");
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}
