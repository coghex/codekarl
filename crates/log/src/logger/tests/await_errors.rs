use super::*;

#[test]
fn flush_is_never_complete_while_a_reserved_record_is_unwritten() {
    let (sink, logger, _release) = stalled_in_r0(1);
    logger.log(Level::Info, "test", "fill");
    assert_eq!(error(&logger, "E", expired()), Admission::Queued);
    assert_eq!(
        logger.flush(Duration::from_millis(100)),
        FlushOutcome::Incomplete {
            queued: 2,
            in_flight: true,
            dropped: 0,
            sink_error: None,
        }
    );
    sink.allow(usize::MAX);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(
        lines(&sink),
        ["INFO  test: r0", "ERROR test: E", "INFO  test: fill"]
    );
}

#[test]
fn await_errors_is_true_once_a_reserved_error_is_written_ahead_of_a_full_backlog() {
    let (sink, logger, _release) = stalled_in_r0(4);
    for number in 1..=4 {
        logger.log(Level::Info, "test", format_args!("r{number}"));
    }
    assert_eq!(error(&logger, "E", expired()), Admission::Queued);
    assert_eq!(logger.reserved(), 1);
    // r0 and E may complete; the backlog stays held behind them.
    sink.allow(2);
    assert!(logger.await_errors(BOUND));
    assert_eq!(lines(&sink), ["INFO  test: r0", "ERROR test: E"]);
    assert!(sink.flushes() >= 1, "its sink flush succeeded");
    assert_eq!(logger.delivery().0, 1);
}

#[test]
fn await_errors_covers_an_ordinary_queue_error_admitted_at_an_expired_deadline() {
    let (sink, logger, _release) = stalled_in_r0(8);
    // Space and the lock are free, so the expired deadline's one attempt admits it normally.
    assert_eq!(error(&logger, "ordinary", expired()), Admission::Queued);
    assert_eq!(
        logger.reserved(),
        0,
        "it is in the ordinary queue, not the reserve"
    );
    assert!(matches!(
        logger.flush(Duration::ZERO),
        FlushOutcome::Incomplete {
            queued: 1,
            in_flight: true,
            ..
        }
    ));
    let probes = logger.probes();
    let waiting = {
        let logger = Arc::clone(&logger);
        thread::spawn(move || logger.await_errors(BOUND))
    };
    next_probe(&probes, |probe| probe == Probe::AwaitWait);
    assert!(
        !waiting.is_finished(),
        "nothing is delivered while the writer is held"
    );
    assert!(!sink.output().contains("ordinary"));
    sink.allow(usize::MAX);
    assert!(waiting.join().expect("the waiter ends"));
    assert!(sink.output().contains("ERROR test: ordinary\n"));
    assert_eq!(logger.delivery().0, 1);
}

#[test]
fn an_error_inside_a_sink_write_is_not_delivered_until_the_write_and_flush_return() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = Arc::new(logger(&sink, 4));
    let _release = Release(sink.clone());
    assert_eq!(
        error(&logger, "in flight", ahead(Duration::from_secs(1))),
        Admission::Queued
    );
    sink.wait_started(1);
    // Stalled sink: false at its deadline, within a small bound.
    let begun = Instant::now();
    assert!(!logger.await_errors(Duration::from_millis(80)));
    assert!(begun.elapsed() >= Duration::from_millis(80));
    assert!(
        begun.elapsed() < Duration::from_secs(1),
        "{:?}",
        begun.elapsed()
    );
    // A held flush after the write is still not delivery.
    sink.set_flush_mode(FlushMode::Hold);
    sink.allow(usize::MAX);
    wait_until("the flush to begin", || sink.flushes() == 1);
    assert!(!logger.await_errors(Duration::from_millis(50)));
    sink.set_flush_mode(FlushMode::Succeed);
    assert!(logger.await_errors(BOUND));
}

#[test]
fn a_sink_failure_with_an_error_in_flight_makes_await_errors_false_promptly() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = Arc::new(logger(&sink, 4));
    let _release = Release(sink.clone());
    assert_eq!(
        error(&logger, "doomed", ahead(Duration::from_secs(1))),
        Admission::Queued
    );
    sink.wait_started(1);
    let probes = logger.probes();
    let waiting = {
        let logger = Arc::clone(&logger);
        thread::spawn(move || {
            let begun = Instant::now();
            (
                logger.await_errors(Duration::from_secs(30)),
                begun.elapsed(),
            )
        })
    };
    next_probe(&probes, |probe| probe == Probe::AwaitWait);
    sink.fail_writes();
    let (delivered, took) = waiting.join().expect("the waiter ends");
    assert!(!delivered);
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn await_errors_does_not_wait_when_only_progress_records_are_pending() {
    let (_sink, logger, _release) = stalled_in_r0(4);
    logger.log(Level::Info, "test", "pending");
    let begun = Instant::now();
    assert!(logger.await_errors(Duration::from_secs(30)));
    assert!(
        begun.elapsed() < Duration::from_millis(500),
        "{:?}",
        begun.elapsed()
    );
    let fresh = Logger::new(Box::new(io::sink()), settings()).expect("must be Ok or Some");
    assert!(
        fresh.await_errors(Duration::ZERO),
        "nothing was ever emitted"
    );
}

/// E1 is admitted to the ordinary queue before the await, E2 to the reserve after it, and E2 is
/// written and flushed first. Returns the logger with the pieces for the two endings.
fn overtaking() -> (TestSink, Arc<Logger>, Release, JoinHandle<bool>) {
    let (sink, logger, release) = stalled_in_r0(8);
    assert_eq!(error(&logger, "E1", expired()), Admission::Queued);
    assert_eq!(logger.reserved(), 0, "E1 is in the ordinary queue");
    let probes = logger.probes();
    let waiting = {
        let logger = Arc::clone(&logger);
        thread::spawn(move || logger.await_errors(Duration::from_millis(600)))
    };
    next_probe(&probes, |probe| probe == Probe::AwaitWait);
    assert_eq!(reserve_error(&logger, "E2"), Admission::Queued);
    // r0 and E2 are written and flushed; E1 (still in the queue) is held behind them.
    sink.allow(2);
    wait_until("E2 to be written and flushed", || {
        logger.delivery().1 == [2]
    });
    (sink, logger, release, waiting)
}

#[test]
fn a_reserved_error_that_overtakes_an_earlier_one_does_not_satisfy_await_errors() {
    let (sink, logger, _release, waiting) = overtaking();
    assert_eq!(lines(&sink), ["INFO  test: r0", "ERROR test: E2"]);
    assert_eq!(logger.delivery().0, 0, "the watermark waits for E1");
    assert!(!waiting.is_finished());
    sink.allow(usize::MAX);
    assert!(
        waiting.join().expect("the waiter ends"),
        "true only after E1 was written and flushed"
    );
    assert_eq!(
        lines(&sink),
        ["INFO  test: r0", "ERROR test: E2", "ERROR test: E1"]
    );
    assert_eq!(logger.delivery(), (2, Vec::new(), 1));
}

#[test]
fn await_errors_returns_false_within_its_deadline_if_the_earlier_error_never_is_written() {
    let (_sink, logger, _release, waiting) = overtaking();
    let begun = Instant::now();
    assert!(!waiting.join().expect("the waiter ends"));
    assert!(
        begun.elapsed() < Duration::from_secs(3),
        "{:?}",
        begun.elapsed()
    );
    assert_eq!(logger.delivery().0, 0);
}

#[test]
fn the_out_of_order_set_is_bounded_and_empties_as_the_watermark_passes() {
    // E1 waits in a full ordinary queue while 200 later errors are delivered from the reserve.
    let (sink, logger, _release) = stalled_in_r0(4);
    assert_eq!(error(&logger, "E1", expired()), Admission::Queued);
    for number in 0..3 {
        logger.log(Level::Info, "test", format_args!("fill{number}"));
    }
    for number in 0..200 {
        assert_eq!(
            error(&logger, &format!("late{number}"), expired()),
            Admission::Queued
        );
    }
    assert_eq!(logger.reserved(), 200);
    sink.allow(usize::MAX);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    let (watermark, ahead, peak) = logger.delivery();
    assert_eq!(
        (watermark, ahead.len()),
        (201, 0),
        "E1 delivered: everything is contiguous"
    );
    assert_eq!(
        peak, 200,
        "the set held exactly the later errors while E1 was pending"
    );
    assert!(
        peak < RESERVE_SLOTS + 4,
        "never more than RESERVE_SLOTS - 1 + capacity"
    );
    assert_eq!(logger.highest_sequence(), 201);
}

/// Pauses the writer's first reserve scan right after it has looked at slot 0. Returns the channel
/// that says it has stopped there and the one that lets it go on.
fn pause_scan_after_slot_zero(logger: &Logger) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (arrived_tx, arrived) = mpsc::channel();
    let (resume, resume_rx) = mpsc::channel();
    let arrived_tx = Mutex::new(arrived_tx);
    let resume_rx = Mutex::new(resume_rx);
    let fired = AtomicBool::new(false);
    logger.set_pause(move |at| {
        if at == ReservePoint::Scanned(0) && !fired.swap(true, Ordering::SeqCst) {
            let _ = arrived_tx.lock().expect("must be Ok or Some").send(());
            let _ = resume_rx
                .lock()
                .expect("must be Ok or Some")
                .recv_timeout(SINK_PATIENCE);
        }
    });
    (arrived, resume)
}

#[test]
fn a_reserve_scan_that_misses_a_slot_still_leaves_at_most_the_documented_bound_ahead() {
    // The reviewer's interleaving, on the real writer: a missed slot, the rest of the reserve and a
    // full ordinary batch all overtake the missing error. Queue capacity 4.
    let capacity = 4;
    let sink = TestSink::new();
    sink.allow(0);
    let logger = Arc::new(logger(&sink, capacity));
    let _release = Release(sink.clone());
    logger.log(Level::Info, "test", "r0");
    sink.wait_started(1);
    // Number 1 sits in the last slot; the first scan will look at slot 0 and stop there.
    logger.set_reserve_cursor(RESERVE_SLOTS - 1);
    assert_eq!(reserve_error(&logger, "seed"), Admission::Queued);
    let (stopped, resume) = pause_scan_after_slot_zero(&logger);
    sink.allow(1);
    stopped
        .recv_timeout(BOUND)
        .expect("the scan stops after slot 0");
    // E1 (number 2) lands in the slot the scan has gone by; 1022 later errors fill slots 1..=1022.
    logger.set_reserve_cursor(0);
    assert_eq!(reserve_error(&logger, "E1"), Admission::Queued);
    for number in 0..RESERVE_SLOTS - 2 {
        assert_eq!(
            reserve_error(&logger, &format!("later{number}")),
            Admission::Queued
        );
    }
    // A full ordinary batch of still later errors (the queue is empty: r0 was taken).
    for number in 0..capacity {
        assert_eq!(
            error(&logger, &format!("queue{number}"), expired()),
            Admission::Queued
        );
    }
    assert_eq!(logger.reserved(), RESERVE_SLOTS);
    // The scan goes on and takes the seed and the 1022 later errors, then the four queued errors are
    // delivered; E1's write is the next one and stays held.
    let writes_before_e1 = 1 + (RESERVE_SLOTS - 1) + capacity;
    sink.allow(writes_before_e1);
    resume.send(()).expect("the scan is waiting");
    sink.wait_started(writes_before_e1 + 1);
    wait_until("the batch to be delivered", || {
        logger.delivery().1.len() == RESERVE_SLOTS - 2 + capacity
    });
    let (watermark, ahead, peak) = logger.delivery();
    assert_eq!(
        watermark, 1,
        "only the seed is contiguous: E1 (2) is missing"
    );
    assert_eq!(ahead.len(), 1026);
    assert_eq!(peak, 1026);
    assert!(
        peak <= RESERVE_SLOTS - 1 + capacity,
        "the documented bound is RESERVE_SLOTS - 1 + capacity"
    );
    // E1 goes out: the watermark passes everything and the set empties.
    sink.allow(usize::MAX);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(logger.delivery(), (1028, Vec::new(), 1026));
    assert!(logger.await_errors(Duration::ZERO));
}
